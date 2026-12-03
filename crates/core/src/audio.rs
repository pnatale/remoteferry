//! The host's system audio (what its speakers play), sent to the viewer as
//! Opus over the WebRTC audio track.
//!
//! macOS: ScreenCaptureKit (macOS 13+, same permission as screen capture).
//! Windows: WASAPI loopback of the default output device.
//! Capture runs only while the viewer has audio turned on.

use bytes::Bytes;
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc as std_mpsc, Arc,
    },
    time::Duration,
};
use tracing::{info, warn};
use webrtc::{media::Sample, track::track_local::track_local_static_sample::TrackLocalStaticSample};

pub const RATE: u32 = 48_000;
pub const CHANNELS: usize = 2;
/// 20 ms of audio per Opus packet.
const FRAME: usize = RATE as usize / 50;
const BITRATE: i32 = 96_000;

/// Whether this computer can capture its system audio: Windows, or macOS 13
/// and later (ScreenCaptureKit gained audio in macOS 13).
pub fn supported() -> bool {
    #[cfg(target_os = "macos")]
    {
        static MAJOR: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
        *MAJOR.get_or_init(|| {
            std::process::Command::new("/usr/bin/sw_vers")
                .arg("-productVersion")
                .output()
                .ok()
                .and_then(|o| String::from_utf8(o.stdout).ok())
                .and_then(|v| v.trim().split('.').next()?.parse().ok())
                .unwrap_or(0)
        }) >= 13
    }
    #[cfg(not(target_os = "macos"))]
    cfg!(target_os = "windows")
}

/// Interleaved stereo f32 at [`RATE`], in pieces of any length.
type Pcm = Vec<f32>;

/// Stops capturing when dropped.
pub struct AudioCapture {
    stop: Arc<AtomicBool>,
    _source: Option<platform::Source>,
}

impl Drop for AudioCapture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl AudioCapture {
    pub fn start(track: Arc<TrackLocalStaticSample>, rt: tokio::runtime::Handle) -> Result<Self, String> {
        if !supported() && std::env::var_os("RF_TEST_TONE").is_none() {
            return Err("unsupported".into());
        }
        let (tx, rx) = std_mpsc::sync_channel::<Pcm>(64);
        let stop = Arc::new(AtomicBool::new(false));
        // RF_TEST_TONE=1: a 440 Hz tone instead of the real sound (tests).
        let source = if std::env::var_os("RF_TEST_TONE").is_some() {
            tone(tx, stop.clone());
            None
        } else {
            Some(platform::Source::start(tx, stop.clone())?)
        };
        let s = stop.clone();
        std::thread::Builder::new()
            .name("rf-audio-enc".into())
            .spawn(move || encode(rx, track, rt, s))
            .map_err(|e| e.to_string())?;
        info!("audio capture started");
        Ok(Self { stop, _source: source })
    }
}

fn encode(rx: std_mpsc::Receiver<Pcm>, track: Arc<TrackLocalStaticSample>, rt: tokio::runtime::Handle, stop: Arc<AtomicBool>) {
    let mut enc = match opus::Encoder::new(RATE, opus::Channels::Stereo, opus::Application::Audio) {
        Ok(e) => e,
        Err(e) => {
            warn!("opus: {e}");
            return;
        }
    };
    let _ = enc.set_bitrate(opus::Bitrate::Bits(BITRATE));
    let mut pending: Vec<f32> = Vec::with_capacity(FRAME * CHANNELS * 4);
    let mut out = vec![0u8; 4000];
    while !stop.load(Ordering::Relaxed) {
        let Ok(pcm) = rx.recv_timeout(Duration::from_millis(200)) else { continue };
        pending.extend_from_slice(&pcm);
        // Never fall behind by more than ~200 ms: drop the oldest audio.
        let max = FRAME * CHANNELS * 10;
        if pending.len() > max {
            let excess = (pending.len() - max) / (FRAME * CHANNELS) * (FRAME * CHANNELS);
            pending.drain(..excess);
        }
        while pending.len() >= FRAME * CHANNELS {
            let frame: Vec<f32> = pending.drain(..FRAME * CHANNELS).collect();
            match enc.encode_float(&frame, &mut out) {
                Ok(n) => {
                    let sample = Sample { data: Bytes::copy_from_slice(&out[..n]), duration: Duration::from_millis(20), ..Default::default() };
                    let _ = rt.block_on(track.write_sample(&sample));
                }
                Err(e) => warn!("opus encode: {e}"),
            }
        }
    }
    info!("audio capture stopped");
}

fn tone(tx: std_mpsc::SyncSender<Pcm>, stop: Arc<AtomicBool>) {
    std::thread::spawn(move || {
        let mut t = 0u64;
        while !stop.load(Ordering::Relaxed) {
            let pcm: Pcm = (0..FRAME)
                .flat_map(|i| {
                    let v = ((t + i as u64) as f32 * 440.0 * std::f32::consts::TAU / RATE as f32).sin() * 0.2;
                    [v, v]
                })
                .collect();
            t += FRAME as u64;
            let _ = tx.try_send(pcm);
            std::thread::sleep(Duration::from_millis(20));
        }
    });
}

/// Turn `frames` of `channels`-channel audio at `rate` into interleaved
/// stereo at [`RATE`] (linear resampling; `pos` carries the phase between calls).
#[allow(dead_code)]
pub(crate) fn to_stereo_48k(input: &[f32], channels: usize, rate: u32, pos: &mut f64, last: &mut [f32; 2]) -> Pcm {
    if channels == 0 || rate == 0 {
        return Vec::new();
    }
    let frames = input.len() / channels;
    let stereo = |i: usize| -> [f32; 2] {
        let f = &input[i * channels..i * channels + channels];
        if channels == 1 { [f[0], f[0]] } else { [f[0], f[1]] }
    };
    if rate == RATE {
        let mut out = Vec::with_capacity(frames * 2);
        for i in 0..frames {
            out.extend_from_slice(&stereo(i));
        }
        return out;
    }
    let step = rate as f64 / RATE as f64;
    let mut out = Vec::with_capacity((frames as f64 / step) as usize * 2 + 4);
    // `pos` is the read position, in input frames, relative to this buffer
    // (-1.0..0.0 means between the previous buffer's last frame and frame 0).
    while *pos < frames as f64 - 1.0 || (frames > 0 && *pos < 0.0) {
        let i = pos.floor();
        let t = (*pos - i) as f32;
        let a = if i < 0.0 { *last } else { stereo(i as usize) };
        let b = stereo((i + 1.0).max(0.0) as usize);
        out.push(a[0] + (b[0] - a[0]) * t);
        out.push(a[1] + (b[1] - a[1]) * t);
        *pos += step;
    }
    if frames > 0 {
        *last = stereo(frames - 1);
        *pos -= frames as f64;
    }
    out
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use screencapturekit::prelude::*;

    pub struct Source {
        stream: SCStream,
    }

    impl Drop for Source {
        fn drop(&mut self) {
            let _ = self.stream.stop_capture();
        }
    }

    struct Handler {
        tx: std_mpsc::SyncSender<Pcm>,
    }

    impl SCStreamOutputTrait for Handler {
        fn did_output_sample_buffer(&self, sample: CMSampleBuffer, kind: SCStreamOutputType) {
            if !matches!(kind, SCStreamOutputType::Audio) {
                return;
            }
            let Ok(list) = sample.audio_buffer_list() else { return };
            let floats = |b: &[u8]| -> Vec<f32> {
                b.chunks_exact(4).map(|c| f32::from_ne_bytes([c[0], c[1], c[2], c[3]])).collect()
            };
            let pcm = match (list.get(0), list.get(1)) {
                // Planar: one buffer per channel.
                (Some(l), Some(r)) => {
                    let (l, r) = (floats(l.data()), floats(r.data()));
                    l.iter().zip(r.iter()).flat_map(|(a, b)| [*a, *b]).collect()
                }
                (Some(b), None) if b.number_channels >= 2 => floats(b.data()),
                (Some(b), None) => floats(b.data()).iter().flat_map(|s| [*s, *s]).collect(),
                _ => return,
            };
            let _ = self.tx.try_send(pcm);
        }
    }

    impl Source {
        pub fn start(tx: std_mpsc::SyncSender<Pcm>, _stop: Arc<AtomicBool>) -> Result<Self, String> {
            let content = SCShareableContent::get().map_err(|e| format!("{e:?}"))?;
            let display = content.displays().into_iter().next().ok_or("no display")?;
            let filter = SCContentFilter::create()
                .with_display(&display)
                .with_excluding_windows(&[])
                .build()
                .map_err(|e| format!("{e:?}"))?;
            // Audio only: keep the (mandatory) video tiny and rare.
            let config = SCStreamConfiguration::new()
                .with_width(2)
                .with_height(2)
                .with_minimum_frame_interval(&CMTime::new(1, 1))
                .with_captures_audio(true)
                .with_excludes_current_process_audio(true)
                .with_sample_rate(RATE as i32)
                .with_channel_count(CHANNELS as i32);
            let mut stream = SCStream::new(&filter, &config).map_err(|e| format!("{e:?}"))?;
            stream.add_output_handler(Handler { tx }, SCStreamOutputType::Audio).map_err(|e| format!("{e:?}"))?;
            stream.start_capture().map_err(|e| format!("{e:?}"))?;
            Ok(Self { stream })
        }
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use super::*;
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

    pub struct Source;

    impl Source {
        /// cpal streams are not `Send`: own the stream on a thread of its own.
        pub fn start(tx: std_mpsc::SyncSender<Pcm>, stop: Arc<AtomicBool>) -> Result<Self, String> {
            let (ready_tx, ready_rx) = std_mpsc::channel::<Result<(), String>>();
            std::thread::Builder::new()
                .name("rf-audio-cap".into())
                .spawn(move || {
                    let run = || -> Result<cpal::Stream, String> {
                        let host = cpal::default_host();
                        let dev = host.default_output_device().ok_or("no output device")?;
                        let cfg = dev.default_output_config().map_err(|e| e.to_string())?;
                        if cfg.sample_format() != cpal::SampleFormat::F32 {
                            return Err(format!("unsupported sample format {:?}", cfg.sample_format()));
                        }
                        let channels = cfg.channels() as usize;
                        let rate = cfg.sample_rate().0;
                        let mut pos = 0.0f64;
                        let mut last = [0f32; 2];
                        // An input stream on an output device = WASAPI loopback.
                        let stream = dev
                            .build_input_stream(
                                &cfg.config(),
                                move |data: &[f32], _: &cpal::InputCallbackInfo| {
                                    let _ = tx.try_send(to_stereo_48k(data, channels, rate, &mut pos, &mut last));
                                },
                                |e| warn!("audio capture: {e}"),
                                None,
                            )
                            .map_err(|e| e.to_string())?;
                        stream.play().map_err(|e| e.to_string())?;
                        Ok(stream)
                    };
                    match run() {
                        Ok(stream) => {
                            let _ = ready_tx.send(Ok(()));
                            while !stop.load(Ordering::Relaxed) {
                                std::thread::sleep(Duration::from_millis(100));
                            }
                            drop(stream);
                        }
                        Err(e) => {
                            let _ = ready_tx.send(Err(e));
                        }
                    }
                })
                .map_err(|e| e.to_string())?;
            ready_rx.recv().map_err(|e| e.to_string())??;
            Ok(Self)
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod platform {
    use super::*;

    pub struct Source;

    impl Source {
        pub fn start(_tx: std_mpsc::SyncSender<Pcm>, _stop: Arc<AtomicBool>) -> Result<Self, String> {
            Err("unsupported".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_rate_stereo_passes_through() {
        let (mut pos, mut last) = (0.0, [0.0; 2]);
        let out = to_stereo_48k(&[0.1, 0.2, 0.3, 0.4], 2, RATE, &mut pos, &mut last);
        assert_eq!(out, vec![0.1, 0.2, 0.3, 0.4]);
    }

    #[test]
    fn mono_and_surround_become_stereo() {
        let (mut pos, mut last) = (0.0, [0.0; 2]);
        assert_eq!(to_stereo_48k(&[0.5, -0.5], 1, RATE, &mut pos, &mut last), vec![0.5, 0.5, -0.5, -0.5]);
        let six = [0.1, 0.2, 9.0, 9.0, 9.0, 9.0];
        assert_eq!(to_stereo_48k(&six, 6, RATE, &mut pos, &mut last), vec![0.1, 0.2]);
    }

    #[test]
    fn resampling_keeps_the_length_over_many_buffers() {
        // 1 s of 44.1 kHz in 10 ms buffers must give ~1 s at 48 kHz.
        let (mut pos, mut last) = (0.0, [0.0; 2]);
        let buf = vec![0.25f32; 441 * 2];
        let total: usize = (0..100).map(|_| to_stereo_48k(&buf, 2, 44_100, &mut pos, &mut last).len() / 2).sum();
        assert!((47_900..=48_100).contains(&total), "{total}");
    }
}
