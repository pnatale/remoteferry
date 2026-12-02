//! Screen capture -> H.264 -> WebRTC video track.

use crate::monitors::{self, MonitorInfo};
use bytes::Bytes;
use openh264::{
    encoder::{BitRate, Encoder, EncoderConfig, FrameRate, Profile, UsageType},
    formats::{RgbaSliceU8, YUVBuffer},
    OpenH264API,
};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::RecvTimeoutError,
        Arc,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
use tracing::{info, warn};
use webrtc::{media::Sample, track::track_local::track_local_static_sample::TrackLocalStaticSample};

const FPS: u32 = 30;
/// Re-send the last frame at least this often, so a static screen stays fresh
/// and a viewer that lost a packet recovers.
const IDLE_REFRESH: Duration = Duration::from_secs(1);
/// Frames wider than this are downscaled (4K and above).
const MAX_WIDTH: u32 = 2560;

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
        on_error: impl FnOnce(String) + Send + 'static,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = stop.clone();
        let thread = std::thread::Builder::new()
            .name("rf-capture".into())
            .spawn(move || {
                if let Err(e) = run(monitor, track, rt, force_keyframe, stop2) {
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

fn make_encoder(width: u32, height: u32) -> Result<Encoder, String> {
    // ~2 bits per pixel per second, between 1.5 and 8 Mbit/s.
    let bps = ((width * height) as u64 * 2).clamp(1_500_000, 8_000_000) as u32;
    let config = EncoderConfig::new()
        .bitrate(BitRate::from_bps(bps))
        .max_frame_rate(FrameRate::from_hz(FPS as f32))
        .usage_type(UsageType::ScreenContentRealTime)
        .profile(Profile::Baseline)
        .skip_frames(true);
    Encoder::with_api_config(OpenH264API::from_source(), config).map_err(|e| e.to_string())
}

fn run(
    monitor: MonitorInfo,
    track: Arc<TrackLocalStaticSample>,
    rt: tokio::runtime::Handle,
    force_keyframe: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
) -> Result<(), String> {
    // Development aid: RF_TEST_PATTERN=1 streams a synthetic moving image
    // instead of the screen (no OS permission needed).
    if std::env::var("RF_TEST_PATTERN").is_ok() {
        return run_pattern(track, rt, force_keyframe, stop);
    }
    let xmon = monitors::find(&monitor).ok_or("monitor not found")?;
    #[allow(unused_mut)]
    let mut opts = xcap::VideoRecorderOptions::default()
        .fps(FPS)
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

    let mut encoder: Option<(Encoder, u32, u32)> = None;
    let mut last: Option<Prepared> = None;
    let mut last_sent = Instant::now();
    let frame_interval = Duration::from_millis(1000 / FPS as u64);

    while !stop.load(Ordering::Relaxed) {
        let mut fresh = match frames.recv_timeout(Duration::from_millis(100)) {
            Ok(f) => Some(f),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        // Always encode the newest frame: drop any backlog to keep latency low.
        while let Ok(f) = frames.try_recv() {
            fresh = Some(f);
        }
        if let Some(f) = fresh {
            if let Some(p) = prepare(f.width, f.height, &f.raw) {
                last = Some(p);
            }
        } else if !(force_keyframe.load(Ordering::Relaxed) || last_sent.elapsed() >= IDLE_REFRESH) {
            continue;
        }
        let Some(frame) = last.as_ref() else { continue };

        let needs_new = !matches!(&encoder, Some((_, w, h)) if *w == frame.width && *h == frame.height);
        if needs_new {
            encoder = Some((make_encoder(frame.width, frame.height)?, frame.width, frame.height));
        }
        let (enc, _, _) = encoder.as_mut().unwrap();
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
            continue;
        }
        let duration = last_sent.elapsed().max(frame_interval);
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
    stop: Arc<AtomicBool>,
) -> Result<(), String> {
    let (w, h) = (1280u32, 720u32);
    let mut enc = make_encoder(w, h)?;
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    let interval = Duration::from_millis(1000 / FPS as u64);
    let mut n = 0u32;
    while !stop.load(Ordering::Relaxed) {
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
        let yuv = YUVBuffer::from_rgb_source(RgbaSliceU8::new(&rgba, (w as usize, h as usize)));
        if force_keyframe.swap(false, Ordering::Relaxed) {
            enc.force_intra_frame();
        }
        let data = enc.encode(&yuv).map_err(|e| e.to_string())?.to_vec();
        if !data.is_empty() {
            let sample = Sample { data: Bytes::from(data), duration: interval, ..Default::default() };
            if rt.block_on(track.write_sample(&sample)).is_err() {
                break;
            }
        }
        n += 1;
        std::thread::sleep(interval);
    }
    Ok(())
}
