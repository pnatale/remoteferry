//! Screen capture -> H.264 -> WebRTC video track.

use crate::monitors::{self, MonitorInfo};
use bytes::Bytes;
use openh264::{
    encoder::{BitRate, Encoder, EncoderConfig, FrameRate, Profile, RateControlMode, UsageType},
    formats::{RgbaSliceU8, YUVBuffer},
    OpenH264API,
};
use openh264_sys2::{
    SBitrateInfo, ENCODER_OPTION_BITRATE, ENCODER_OPTION_FRAME_RATE, ENCODER_OPTION_MAX_BITRATE, SPATIAL_LAYER_ALL,
};
use std::{
    sync::{
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
        mpsc::RecvTimeoutError,
        Arc,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
use tracing::{info, warn};
use webrtc::{media::Sample, track::track_local::track_local_static_sample::TrackLocalStaticSample};

/// Frame rate used before the controller has measured anything, and by the
/// test pattern.
pub const FPS: u32 = 30;
/// Highest frame rate the screen is captured at.
pub const MAX_FPS: u32 = 60;
/// Re-send the last frame at least this often, so a static screen stays fresh
/// and a viewer that lost a packet recovers.
const IDLE_REFRESH: Duration = Duration::from_secs(1);
/// Frames wider than this are downscaled (4K and above).
const MAX_WIDTH: u32 = 2560;

/// Shared between the capture thread and the rate controller
/// (see [`crate::rate`]): the controller writes the targets, the capture
/// thread applies them and reports what it measured.
pub struct Quality {
    /// Target bitrate (bit/s).
    pub bitrate: AtomicU32,
    /// Target frame rate.
    pub fps: AtomicU32,
    /// Average time to prepare and encode one frame (µs).
    pub encode_us: AtomicU32,
    /// Pixels in the frames being sent.
    pub pixels: AtomicU32,
    /// Bytes and frames sent so far.
    pub sent_bytes: AtomicU64,
    pub sent_frames: AtomicU64,
}

impl Quality {
    pub fn new(bitrate: u32, fps: u32) -> Self {
        Self {
            bitrate: bitrate.into(),
            fps: fps.into(),
            encode_us: 0.into(),
            pixels: 0.into(),
            sent_bytes: 0.into(),
            sent_frames: 0.into(),
        }
    }

    fn record(&self, bytes: usize, pixels: u32, encode: Duration) {
        self.sent_bytes.fetch_add(bytes as u64, Ordering::Relaxed);
        self.sent_frames.fetch_add(1, Ordering::Relaxed);
        self.pixels.store(pixels, Ordering::Relaxed);
        // Exponential moving average, 1/8 weight for the new sample.
        let us = encode.as_micros().min(u32::MAX as u128) as u32;
        let old = self.encode_us.load(Ordering::Relaxed);
        let avg = if old == 0 { us } else { old - old / 8 + us / 8 };
        self.encode_us.store(avg, Ordering::Relaxed);
    }
}

pub struct Pipeline {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Pipeline {
    /// Start capturing `monitor`. `force_keyframe` is polled every frame.
    /// `on_error` is called once if capture cannot start.
    pub fn start(
        monitor: MonitorInfo,
        track: Arc<TrackLocalStaticSample>,
        rt: tokio::runtime::Handle,
        force_keyframe: Arc<AtomicBool>,
        quality: Arc<Quality>,
        on_error: impl FnOnce(String) + Send + 'static,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = stop.clone();
        let thread = std::thread::Builder::new()
            .name("rf-capture".into())
            .spawn(move || {
                if let Err(e) = run(monitor, track, rt, force_keyframe, quality, stop2) {
                    warn!("capture: {e}");
                    on_error(e);
                }
            })
            .expect("spawn capture thread");
        Self { stop, thread: Some(thread) }
    }
}

impl Drop for Pipeline {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

struct Prepared {
    width: u32,
    height: u32,
    yuv: YUVBuffer,
}

/// Downscale (box filter, integer factor) and crop to even dimensions.
fn prepare(width: u32, height: u32, rgba: &[u8]) -> Option<Prepared> {
    if width < 2 || height < 2 || rgba.len() < (width * height * 4) as usize {
        return None;
    }
    let factor = width.div_ceil(MAX_WIDTH).max(1);
    let (ow, oh) = ((width / factor) & !1, (height / factor) & !1);
    let mut out = vec![0u8; (ow * oh * 4) as usize];
    if factor == 1 {
        for y in 0..oh as usize {
            let src = y * width as usize * 4;
            let dst = y * ow as usize * 4;
            out[dst..dst + ow as usize * 4].copy_from_slice(&rgba[src..src + ow as usize * 4]);
        }
    } else {
        let f = factor as usize;
        let n = (f * f) as u32;
        for oy in 0..oh as usize {
            for ox in 0..ow as usize {
                let mut acc = [0u32; 4];
                for dy in 0..f {
                    let row = (oy * f + dy) * width as usize * 4;
                    for dx in 0..f {
                        let p = row + (ox * f + dx) * 4;
                        for c in 0..4 {
                            acc[c] += rgba[p + c] as u32;
                        }
                    }
                }
                let d = (oy * ow as usize + ox) * 4;
                for c in 0..4 {
                    out[d + c] = (acc[c] / n) as u8;
                }
            }
        }
    }
    let yuv = YUVBuffer::from_rgb_source(RgbaSliceU8::new(&out, (ow as usize, oh as usize)));
    Some(Prepared { width: ow, height: oh, yuv })
}

fn make_encoder(bps: u32, fps: u32) -> Result<Encoder, String> {
    // Bitrate mode without frame skipping: a big frame (a keyframe, a scroll
    // through a page) costs picture quality for a moment, not frames. With
    // skipping on, openh264 dropped up to 57 of the next 60 frames after
    // each big one to pay it back (2-3 fps while scrolling). The overshoot
    // is small and the rate controller in rate.rs handles a full link.
    let config = EncoderConfig::new()
        .bitrate(BitRate::from_bps(bps))
        .max_frame_rate(FrameRate::from_hz(fps as f32))
        .rate_control_mode(RateControlMode::Bitrate)
        .usage_type(UsageType::ScreenContentRealTime)
        .profile(Profile::Baseline)
        .skip_frames(false);
    Encoder::with_api_config(OpenH264API::from_source(), config).map_err(|e| e.to_string())
}

/// Change bitrate and frame rate without restarting the encoder (a restart
/// would cost a keyframe).
fn apply_rate(enc: &mut Encoder, bps: u32, fps: u32) {
    let bps = bps.min(i32::MAX as u32 / 2) as i32;
    let mut fr = fps as f32;
    let mut target = SBitrateInfo { iLayer: SPATIAL_LAYER_ALL, iBitrate: bps };
    let mut max = SBitrateInfo { iLayer: SPATIAL_LAYER_ALL, iBitrate: bps + bps / 4 };
    // SAFETY: documented openh264 options with the matching argument types;
    // the pointers are valid for the duration of each call.
    unsafe {
        let api = enc.raw_api();
        api.set_option(ENCODER_OPTION_FRAME_RATE, (&mut fr as *mut f32).cast());
        // The target must stay under the maximum: set the maximum around it.
        api.set_option(ENCODER_OPTION_MAX_BITRATE, (&mut max as *mut SBitrateInfo).cast());
        api.set_option(ENCODER_OPTION_BITRATE, (&mut target as *mut SBitrateInfo).cast());
        api.set_option(ENCODER_OPTION_MAX_BITRATE, (&mut max as *mut SBitrateInfo).cast());
    }
}

fn run(
    monitor: MonitorInfo,
    track: Arc<TrackLocalStaticSample>,
    rt: tokio::runtime::Handle,
    force_keyframe: Arc<AtomicBool>,
    quality: Arc<Quality>,
    stop: Arc<AtomicBool>,
) -> Result<(), String> {
    // Development aid: RF_TEST_PATTERN=1 streams a synthetic moving image
    // instead of the screen (no OS permission needed).
    if std::env::var("RF_TEST_PATTERN").is_ok() {
        return run_pattern(track, rt, force_keyframe, quality, stop);
    }
    let xmon = monitors::find(&monitor).ok_or("monitor not found")?;
    #[allow(unused_mut)]
    let mut opts = xcap::VideoRecorderOptions::default()
        .fps(MAX_FPS)
        .captures_cursor(false)
        .excludes_own_windows(true);
    #[cfg(target_os = "macos")]
    {
        // Retina: let ScreenCaptureKit downscale to points in the compositor.
        opts = opts.output_size(xcap::OutputSize::Logical);
    }
    let (recorder, frames) = xmon.video_recorder_with_options(opts).map_err(|e| e.to_string())?;
    recorder.start().map_err(|e| e.to_string())?;
    info!("capturing monitor '{}' {}x{}", monitor.name, monitor.width, monitor.height);

    // (encoder, width, height, applied bitrate, applied fps)
    let mut encoder: Option<(Encoder, u32, u32, u32, u32)> = None;
    let mut last: Option<Prepared> = None;
    let mut pending = None;
    let mut last_sent = Instant::now() - IDLE_REFRESH;

    while !stop.load(Ordering::Relaxed) {
        let fps = quality.fps.load(Ordering::Relaxed).clamp(1, MAX_FPS);
        let interval = Duration::from_micros(1_000_000 / fps as u64);
        // With a frame waiting, sleep only until it is due.
        let wait = if pending.is_some() {
            interval.saturating_sub(last_sent.elapsed())
        } else {
            Duration::from_millis(100)
        };
        match frames.recv_timeout(wait) {
            Ok(f) => pending = Some(f),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        // Always encode the newest frame: drop any backlog to keep latency low.
        while let Ok(f) = frames.try_recv() {
            pending = Some(f);
        }
        let keyframe = force_keyframe.load(Ordering::Relaxed);
        let due = last_sent.elapsed() >= interval;
        if pending.is_some() {
            if !due && !keyframe {
                continue;
            }
        } else if !(keyframe || last_sent.elapsed() >= IDLE_REFRESH) {
            continue;
        }

        let started = Instant::now();
        if let Some(f) = pending.take() {
            if let Some(p) = prepare(f.width, f.height, &f.raw) {
                last = Some(p);
            }
        }
        let Some(frame) = last.as_ref() else { continue };

        let bps = quality.bitrate.load(Ordering::Relaxed).max(100_000);
        let size_changed = !matches!(&encoder, Some((_, w, h, _, _)) if *w == frame.width && *h == frame.height);
        if size_changed {
            encoder = Some((make_encoder(bps, fps)?, frame.width, frame.height, bps, fps));
        }
        let (enc, _, _, applied_bps, applied_fps) = encoder.as_mut().unwrap();
        if *applied_bps != bps || *applied_fps != fps {
            apply_rate(enc, bps, fps);
            (*applied_bps, *applied_fps) = (bps, fps);
        }
        if force_keyframe.swap(false, Ordering::Relaxed) {
            enc.force_intra_frame();
        }
        let data = match enc.encode(&frame.yuv) {
            Ok(bs) => bs.to_vec(),
            Err(e) => {
                warn!("encode: {e}");
                continue;
            }
        };
        if data.is_empty() {
            // Nothing to send for this frame.
            continue;
        }
        quality.record(data.len(), frame.width * frame.height, started.elapsed());
        let duration = last_sent.elapsed().clamp(interval, IDLE_REFRESH);
        last_sent = Instant::now();
        let sample = Sample { data: Bytes::from(data), duration, ..Default::default() };
        if rt.block_on(track.write_sample(&sample)).is_err() {
            break;
        }
    }
    let _ = recorder.stop();
    Ok(())
}

fn run_pattern(
    track: Arc<TrackLocalStaticSample>,
    rt: tokio::runtime::Handle,
    force_keyframe: Arc<AtomicBool>,
    quality: Arc<Quality>,
    stop: Arc<AtomicBool>,
) -> Result<(), String> {
    let (w, h) = (1280u32, 720u32);
    let mut applied = (quality.bitrate.load(Ordering::Relaxed), quality.fps.load(Ordering::Relaxed).clamp(1, MAX_FPS));
    let mut enc = make_encoder(applied.0, applied.1)?;
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    let mut n = 0u32;
    while !stop.load(Ordering::Relaxed) {
        let frame_start = Instant::now();
        let target = (quality.bitrate.load(Ordering::Relaxed), quality.fps.load(Ordering::Relaxed).clamp(1, MAX_FPS));
        if target != applied {
            apply_rate(&mut enc, target.0, target.1);
            applied = target;
        }
        let interval = Duration::from_micros(1_000_000 / applied.1 as u64);
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                rgba[i] = ((x + n * 4) % 256) as u8;
                rgba[i + 1] = ((y + n * 2) % 256) as u8;
                rgba[i + 2] = 160;
                rgba[i + 3] = 255;
            }
        }
        let bx = (n * 8) % (w - 120);
        for y in 300..420 {
            for x in bx..bx + 120 {
                let i = ((y * w + x) * 4) as usize;
                rgba[i..i + 4].copy_from_slice(&[255, 122, 61, 255]);
            }
        }
        // Time only what a real capture also costs: conversion and encoding.
        let started = Instant::now();
        let yuv = YUVBuffer::from_rgb_source(RgbaSliceU8::new(&rgba, (w as usize, h as usize)));
        if force_keyframe.swap(false, Ordering::Relaxed) {
            enc.force_intra_frame();
        }
        let data = enc.encode(&yuv).map_err(|e| e.to_string())?.to_vec();
        if !data.is_empty() {
            quality.record(data.len(), w * h, started.elapsed());
            let sample = Sample { data: Bytes::from(data), duration: interval, ..Default::default() };
            if rt.block_on(track.write_sample(&sample)).is_err() {
                break;
            }
        }
        n += 1;
        std::thread::sleep(interval.saturating_sub(frame_start.elapsed()));
    }
    Ok(())
}

#[cfg(test)]
mod bench {
    use super::*;

    /// cargo test --release -p rf-core media::bench -- --ignored --nocapture
    #[test]
    #[ignore]
    fn frame_cost() {
        for (w, h) in [(1920u32, 1080u32), (2560, 1440), (2880, 1800)] {
            let mut rgba = vec![255u8; (w * h * 4) as usize];
            // Text-like content: thin dark strokes on white.
            for (i, px) in rgba.chunks_mut(4).enumerate() {
                let (x, y) = (i as u32 % w, i as u32 / w);
                if (x * 7 + y * 13) % 11 == 0 && y % 20 < 14 {
                    px[..3].copy_from_slice(&[30, 30, 30]);
                }
            }
            let t = Instant::now();
            let p = prepare(w, h, &rgba).unwrap();
            let prep = t.elapsed();
            let mut enc = make_encoder(8_000_000, 30).unwrap();
            let t = Instant::now();
            let _ = enc.encode(&p.yuv).unwrap().to_vec();
            let first = t.elapsed();
            // Scrolling: shift the content a few rows each frame.
            let mut total = Duration::ZERO;
            for k in 1..=10 {
                let shift = (k * 4 * w * 4) as usize;
                let mut moved = rgba[shift..].to_vec();
                moved.extend_from_slice(&rgba[..shift]);
                let t = Instant::now();
                let p = prepare(w, h, &moved).unwrap();
                let _ = enc.encode(&p.yuv).unwrap().to_vec();
                total += t.elapsed();
            }
            // A page-like picture: lines of "words" and a photo-like block.
            let mut page = vec![255u8; (w * h * 4) as usize];
            for (i, px) in page.chunks_mut(4).enumerate() {
                let (x, y) = (i as u32 % w, i as u32 / w);
                let in_photo = x > w / 2 && x < w * 9 / 10 && y > h / 4 && y < h * 3 / 4;
                if in_photo {
                    let v = ((x * 31 + y * 17) ^ (x * y / 7)) as u8;
                    px[..3].copy_from_slice(&[v, v.wrapping_mul(3), 255 - v]);
                } else if y % 28 > 8 && y % 28 < 22 && x % 9 < 6 && (x / 60 + y / 28) % 5 != 0 && x < w / 2 {
                    if (x * 3 + y * 5) % 4 != 0 {
                        px[..3].copy_from_slice(&[40, 40, 40]);
                    }
                }
            }
            for (label, skip, qp) in [("skip", true, None), ("no skip", false, None), ("no skip, qp<=42", false, Some(42u8))] {
                let mut cfg = EncoderConfig::new()
                    .bitrate(BitRate::from_bps(4_000_000))
                    .max_frame_rate(FrameRate::from_hz(60.0))
                    .rate_control_mode(RateControlMode::Bitrate)
                    .usage_type(UsageType::ScreenContentRealTime)
                    .profile(Profile::Baseline)
                    .skip_frames(skip);
                if let Some(q) = qp {
                    cfg = cfg.qp(openh264::encoder::QpRange::new(0, q));
                }
                let mut enc = Encoder::with_api_config(OpenH264API::from_source(), cfg).unwrap();
                let (mut sent, mut bytes, mut biggest) = (0, 0, 0);
                for k in 0..60u32 {
                    let shift = ((k % 50) * 6 * w * 4) as usize;
                    let mut moved = page[shift..].to_vec();
                    moved.extend_from_slice(&page[..shift]);
                    let p = prepare(w, h, &moved).unwrap();
                    let d = enc.encode_at(&p.yuv, openh264::Timestamp::from_millis(k as u64 * 16)).unwrap().to_vec();
                    if !d.is_empty() {
                        sent += 1;
                        bytes += d.len();
                        biggest = biggest.max(d.len());
                    }
                }
                println!("{w}x{h} {label}: {sent}/60 frames, {} KB in 1 s ({:.1} Mbit/s), biggest {} KB", bytes / 1024, bytes as f64 * 8.0 / 1e6, biggest / 1024);
            }
            println!("{w}x{h}: prepare {prep:?}, keyframe {first:?}, scroll frame avg {:?}", total / 10);
        }
    }
}
