//! Screen capture -> H.264 -> WebRTC video track.

use crate::{
    encoder::{self, Choice, Image, VideoEncoder},
    monitors::{self, MonitorInfo},
};
use bytes::Bytes;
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
    /// Average CPU time to prepare and encode one frame (µs): see
    /// [`FrameTimer`].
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

/// Measures the cost of one frame for the rate controller's CPU cap.
///
/// Where the OS has a precise per-thread CPU clock (macOS, Linux) this is the
/// capture thread's CPU time, so a hardware encoder's wait for the GPU does
/// not count as CPU. Elsewhere (Windows, whose thread times tick in 15.6 ms
/// steps) it is wall time, which includes that wait.
struct FrameTimer {
    wall: Instant,
    #[cfg(unix)]
    cpu: Option<Duration>,
}

impl FrameTimer {
    fn start() -> Self {
        Self {
            wall: Instant::now(),
            #[cfg(unix)]
            cpu: thread_cpu(),
        }
    }

    fn elapsed(&self) -> Duration {
        #[cfg(unix)]
        if let (Some(a), Some(b)) = (self.cpu, thread_cpu()) {
            return b.saturating_sub(a);
        }
        self.wall.elapsed()
    }
}

#[cfg(unix)]
fn thread_cpu() -> Option<Duration> {
    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: clock_gettime fills `ts`.
    let ok = unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts) } == 0;
    ok.then(|| Duration::new(ts.tv_sec as u64, ts.tv_nsec as u32))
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

/// Downscale (box filter, integer factor) and crop to even dimensions.
/// Without downscaling the capture buffer is reused, not copied.
fn prepare(width: u32, height: u32, mut rgba: Vec<u8>) -> Option<Image> {
    if width < 2 || height < 2 || rgba.len() < (width * height * 4) as usize {
        return None;
    }
    let factor = width.div_ceil(MAX_WIDTH).max(1);
    let (ow, oh) = ((width / factor) & !1, (height / factor) & !1);
    if factor == 1 && ow == width {
        rgba.truncate((ow * oh * 4) as usize);
        return Some(Image { width: ow, height: oh, rgba });
    }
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
    Some(Image { width: ow, height: oh, rgba: out })
}

/// The encoder of a capture session, with the size and rate it was set to.
struct Active {
    enc: Box<dyn VideoEncoder>,
    width: u32,
    height: u32,
    bps: u32,
    fps: u32,
}

/// Opens encoders for one session and replaces a hardware encoder that
/// fails with OpenH264, without ending the session.
struct Encoders {
    choice: Choice,
    active: Option<Active>,
}

impl Encoders {
    fn new() -> Self {
        Self { choice: Choice::from_env(), active: None }
    }

    /// Encode `frame` at the given targets; Ok(empty) when nothing came out.
    fn encode(&mut self, frame: &Image, bps: u32, fps: u32, keyframe: bool) -> Result<Vec<u8>, String> {
        loop {
            let a = match &mut self.active {
                Some(a) if a.width == frame.width && a.height == frame.height => a,
                slot => slot.insert(Active {
                    enc: encoder::open(frame.width, frame.height, bps, fps, self.choice)?,
                    width: frame.width,
                    height: frame.height,
                    bps,
                    fps,
                }),
            };
            if a.bps != bps || a.fps != fps {
                a.enc.set_rate(bps, fps);
                (a.bps, a.fps) = (bps, fps);
            }
            match a.enc.encode(frame, keyframe) {
                Ok(data) => return Ok(data),
                Err(e) if a.enc.hardware() && self.choice == Choice::Auto => {
                    // A fresh encoder starts with a keyframe, so the viewer
                    // picks up the new stream at once.
                    warn!("{} failed ({e}); switching to OpenH264 for this session", a.enc.name());
                    self.choice = Choice::Software;
                    self.active = None;
                }
                Err(e) => return Err(e),
            }
        }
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

    let mut encoders = Encoders::new();
    let mut last: Option<Image> = None;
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

        let started = FrameTimer::start();
        if let Some(f) = pending.take() {
            if let Some(p) = prepare(f.width, f.height, f.raw) {
                last = Some(p);
            }
        }
        let Some(frame) = last.as_ref() else { continue };

        let bps = quality.bitrate.load(Ordering::Relaxed).max(100_000);
        let keyframe = force_keyframe.swap(false, Ordering::Relaxed);
        let data = match encoders.encode(frame, bps, fps, keyframe) {
            Ok(data) => data,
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
    let mut encoders = Encoders::new();
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    let mut n = 0u32;
    while !stop.load(Ordering::Relaxed) {
        let frame_start = Instant::now();
        let (bps, fps) = (quality.bitrate.load(Ordering::Relaxed).max(100_000), quality.fps.load(Ordering::Relaxed).clamp(1, MAX_FPS));
        let interval = Duration::from_micros(1_000_000 / fps as u64);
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
        let started = FrameTimer::start();
        let frame = Image { width: w, height: h, rgba };
        let data = encoders.encode(&frame, bps, fps, force_keyframe.swap(false, Ordering::Relaxed))?;
        rgba = frame.rgba;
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
mod tests {
    use super::*;

    /// A hardware encoder that breaks after its first frame.
    struct Broken(u32);

    impl VideoEncoder for Broken {
        fn name(&self) -> &str {
            "Broken"
        }
        fn hardware(&self) -> bool {
            true
        }
        fn encode(&mut self, _: &Image, _: bool) -> Result<Vec<u8>, String> {
            self.0 += 1;
            if self.0 > 1 {
                Err("device lost".into())
            } else {
                Ok(vec![0, 0, 0, 1, 0x65])
            }
        }
        fn set_rate(&mut self, _: u32, _: u32) {}
    }

    #[test]
    fn hardware_failure_falls_back_to_openh264() {
        let frame = Image { width: 64, height: 64, rgba: vec![128; 64 * 64 * 4] };
        let mut e = Encoders {
            choice: Choice::Auto,
            active: Some(Active { enc: Box::new(Broken(0)), width: 64, height: 64, bps: 500_000, fps: 30 }),
        };
        assert!(!e.encode(&frame, 500_000, 30, false).unwrap().is_empty());
        let data = e.encode(&frame, 500_000, 30, false).unwrap();
        assert_eq!(e.active.as_ref().unwrap().enc.name(), "OpenH264");
        assert_eq!(e.choice, Choice::Software);
        // The replacement starts with a keyframe (SPS first).
        assert_eq!(encoder::nal_units(&data)[0][0] & 0x1f, 7);
    }
}

#[cfg(test)]
mod bench {
    use super::*;
    use ::openh264::{encoder::Encoder, OpenH264API};

    /// CPU time of this whole process (every thread, including the ones a
    /// hardware encoder's framework runs in here; not the GPU, not other
    /// processes).
    #[cfg(unix)]
    fn cpu_time() -> Duration {
        // SAFETY: getrusage fills the struct.
        let ru = unsafe {
            let mut ru: libc::rusage = std::mem::zeroed();
            libc::getrusage(libc::RUSAGE_SELF, &mut ru);
            ru
        };
        let tv = |t: libc::timeval| Duration::from_micros(t.tv_sec as u64 * 1_000_000 + t.tv_usec as u64);
        tv(ru.ru_utime) + tv(ru.ru_stime)
    }

    #[cfg(not(unix))]
    fn cpu_time() -> Duration {
        Duration::ZERO
    }

    fn text_like(w: u32, h: u32) -> Vec<u8> {
        let mut rgba = vec![255u8; (w * h * 4) as usize];
        // Text-like content: thin dark strokes on white.
        for (i, px) in rgba.chunks_mut(4).enumerate() {
            let (x, y) = (i as u32 % w, i as u32 / w);
            if (x * 7 + y * 13) % 11 == 0 && y % 20 < 14 {
                px[..3].copy_from_slice(&[30, 30, 30]);
            }
        }
        rgba
    }

    /// Per-frame cost of each encoder this machine has, on a scrolling
    /// page: wall time and process CPU time for prepare + encode.
    ///
    /// cargo test --release -p rf-core media::bench -- --ignored --nocapture
    #[test]
    #[ignore]
    fn frame_cost() {
        const FRAMES: u32 = 60;
        for (w, h) in [(1920u32, 1080u32), (2560, 1440), (2880, 1800)] {
            let rgba = text_like(w, h);
            let t = Instant::now();
            let first = prepare(w, h, rgba.clone()).unwrap();
            let prep = t.elapsed();
            for choice in [Choice::Software, Choice::Hardware] {
                let mut enc = match encoder::open(first.width, first.height, 8_000_000, 60, choice) {
                    Ok(e) => e,
                    Err(e) => {
                        println!("{w}x{h} {choice:?}: not available ({e})");
                        continue;
                    }
                };
                let t = Instant::now();
                let key = enc.encode(&first, true).unwrap();
                let keyframe = t.elapsed();
                // Scrolling: shift the content a few rows each frame.
                let (mut wall, mut cpu, mut bytes) = (Duration::ZERO, Duration::ZERO, 0);
                for k in 1..=FRAMES {
                    let shift = ((k % 100) * 4 * w * 4) as usize;
                    let mut moved = rgba[shift..].to_vec();
                    moved.extend_from_slice(&rgba[..shift]);
                    let (t, c) = (Instant::now(), cpu_time());
                    let p = prepare(w, h, moved).unwrap();
                    bytes += enc.encode(&p, false).unwrap().len();
                    wall += t.elapsed();
                    cpu += cpu_time() - c;
                }
                println!(
                    "{w}x{h} -> {}x{} {}: prepare {prep:.1?}, keyframe {keyframe:.1?} ({} KB), scroll frame avg {:.1?} wall, {:.1?} CPU, {:.1} Mbit/s at 60 fps",
                    first.width,
                    first.height,
                    enc.name(),
                    key.len() / 1024,
                    wall / FRAMES,
                    cpu / FRAMES,
                    bytes as f64 * 8.0 / 1e6 * 60.0 / FRAMES as f64,
                );
            }
        }
    }

    /// OpenH264 with and without frame skipping, on a page with a photo
    /// (why skipping is off, see `encoder::openh264::config`).
    ///
    /// cargo test --release -p rf-core media::bench -- --ignored --nocapture
    #[test]
    #[ignore]
    fn openh264_skip() {
        for (w, h) in [(1920u32, 1080u32), (2560, 1440)] {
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
                let mut cfg = encoder::openh264_config(4_000_000, 60).skip_frames(skip);
                if let Some(q) = qp {
                    cfg = cfg.qp(::openh264::encoder::QpRange::new(0, q));
                }
                let mut enc = Encoder::with_api_config(OpenH264API::from_source(), cfg).unwrap();
                let (mut sent, mut bytes, mut biggest) = (0, 0, 0);
                for k in 0..60u32 {
                    let shift = ((k % 50) * 6 * w * 4) as usize;
                    let mut moved = page[shift..].to_vec();
                    moved.extend_from_slice(&page[..shift]);
                    let p = prepare(w, h, moved).unwrap();
                    let yuv = ::openh264::formats::YUVBuffer::from_rgba8_source(::openh264::formats::RgbaSliceU8::new(
                        &p.rgba,
                        (p.width as usize, p.height as usize),
                    ));
                    let d = enc.encode_at(&yuv, ::openh264::Timestamp::from_millis(k as u64 * 16)).unwrap().to_vec();
                    if !d.is_empty() {
                        sent += 1;
                        bytes += d.len();
                        biggest = biggest.max(d.len());
                    }
                }
                println!("{w}x{h} {label}: {sent}/60 frames, {} KB in 1 s ({:.1} Mbit/s), biggest {} KB", bytes / 1024, bytes as f64 * 8.0 / 1e6, biggest / 1024);
            }
        }
    }
}
