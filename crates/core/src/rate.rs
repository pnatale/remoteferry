//! Adaptive quality: chooses the bitrate and frame rate of the screen stream
//! from what the link and the computer can handle.
//!
//! Signals:
//! - round-trip time of pings on the data channel. The answer travels back
//!   behind the video, so when a link starts to queue the RTT rises above its
//!   minimum well before packets are lost;
//! - packet loss reported by the viewer (RTCP receiver reports);
//! - the time spent encoding a frame, so a slow computer is not asked for
//!   more frames than it can encode.
//!
//! The bitrate grows quickly at the start, then slowly, and drops by 30% when
//! the link is congested (AIMD, like TCP). The frame rate follows the bitrate.

use serde::Deserialize;
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

/// What the viewer prefers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Adapt to the link, up to 60 fps when there is room.
    Auto,
    /// Lowest delay: at most 30 fps and a lower bitrate.
    Speed,
    /// Smoothest picture: 60 fps as soon as possible, higher bitrate.
    Smooth,
}

pub const START_BITRATE: u32 = 1_500_000;
const MIN_BITRATE: f64 = 200_000.0;
const DEFAULT_PIXELS: u32 = 1920 * 1080;
/// How long the minimum RTT is remembered.
const BASE_WINDOW: Duration = Duration::from_secs(30);
/// Do not cut the bitrate twice within this time: the first cut needs a
/// moment to drain the queue.
const DECREASE_GAP: Duration = Duration::from_millis(1000);
/// Share of one CPU core the encoder may use.
const CPU_BUDGET: f64 = 0.6;
/// A ping without an answer after this long is given up (it may have been
/// sent before the data channel opened, or the viewer dropped it).
const PING_TIMEOUT: Duration = Duration::from_secs(3);

/// Bitrate that gives a good picture at 30 fps (the fixed value used before
/// adaptive quality): about 2 bits per pixel per second, 1.5 to 8 Mbit/s.
fn base_bitrate(pixels: u32) -> f64 {
    (pixels as f64 * 2.0).clamp(1_500_000.0, 8_000_000.0)
}

pub struct Controller {
    mode: Mode,
    bitrate: f64,
    slow_start: bool,
    last_decrease: Option<Instant>,
    /// RTT samples (ms) of the last [`BASE_WINDOW`].
    rtts: VecDeque<(Instant, f64)>,
    rtt: Option<f64>,
    /// Ping waiting for its answer.
    outstanding: Option<(u64, Instant)>,
    next_ping: u64,
    /// The viewer answers pings (older viewers do not).
    pongs_seen: bool,
    loss: f64,
}

impl Controller {
    pub fn new(mode: Mode) -> Self {
        Self {
            mode,
            bitrate: START_BITRATE as f64,
            slow_start: true,
            last_decrease: None,
            rtts: VecDeque::new(),
            rtt: None,
            outstanding: None,
            next_ping: 1,
            pongs_seen: false,
            loss: 0.0,
        }
    }

    pub fn set_mode(&mut self, mode: Mode) {
        if mode != self.mode {
            self.mode = mode;
            // Probe again from the current bitrate.
            self.slow_start = true;
        }
    }

    /// Number for the next ping, or `None` while the previous one is unanswered.
    pub fn ping(&mut self, now: Instant) -> Option<u64> {
        if self.outstanding.is_some_and(|(_, sent)| now.duration_since(sent) < PING_TIMEOUT) {
            return None;
        }
        let n = self.next_ping;
        self.next_ping += 1;
        self.outstanding = Some((n, now));
        Some(n)
    }

    pub fn pong(&mut self, n: u64, now: Instant) {
        let Some((sent_n, sent_at)) = self.outstanding else { return };
        if sent_n != n {
            return;
        }
        self.outstanding = None;
        self.pongs_seen = true;
        let ms = now.duration_since(sent_at).as_secs_f64() * 1000.0;
        // Light smoothing: one late answer should not halve the bitrate.
        self.rtt = Some(match self.rtt {
            Some(old) => old * 0.5 + ms * 0.5,
            None => ms,
        });
        self.rtts.push_back((now, ms));
        while self.rtts.front().is_some_and(|(t, _)| now.duration_since(*t) > BASE_WINDOW) {
            self.rtts.pop_front();
        }
    }

    /// Fraction of packets lost (0..1) from the latest receiver report.
    pub fn report_loss(&mut self, fraction: f64) {
        self.loss = fraction.clamp(0.0, 1.0);
    }

    /// Smoothed RTT in ms, for the statistics shown to the viewer.
    pub fn rtt_ms(&self) -> Option<u32> {
        self.rtt.map(|r| r.round() as u32)
    }

    fn cap(&self, pixels: u32) -> f64 {
        let base = base_bitrate(pixels);
        match self.mode {
            Mode::Speed => base * 0.6,
            Mode::Auto => (base * 1.5).min(12_000_000.0),
            Mode::Smooth => (base * 2.0).min(16_000_000.0),
        }
    }

    /// Queueing delay in ms: how far the RTT is above its recent minimum. An
    /// unanswered ping counts with its age, so a stalled link is noticed even
    /// before the answer arrives.
    fn queue_ms(&self, now: Instant) -> Option<(f64, f64)> {
        if !self.pongs_seen {
            return None;
        }
        let base = self.rtts.iter().map(|(_, r)| *r).fold(f64::INFINITY, f64::min);
        let mut rtt = self.rtt?;
        if let Some((_, sent)) = self.outstanding {
            rtt = rtt.max(now.duration_since(sent).as_secs_f64() * 1000.0);
        }
        Some(((rtt - base).max(0.0), base))
    }

    /// Update the targets. `dt` is the time since the previous call.
    /// Returns `(bitrate in bit/s, frames per second)`.
    pub fn tick(&mut self, now: Instant, dt: Duration, pixels: u32, encode_us: u32) -> (u32, u32) {
        let pixels = if pixels == 0 { DEFAULT_PIXELS } else { pixels };
        let dt = dt.as_secs_f64();
        let queue = self.queue_ms(now);
        // Speed mode reacts to smaller queues.
        let (limit, clear_below) = match (queue, self.mode) {
            (Some((_, base)), Mode::Speed) => ((base * 0.3).max(40.0), (base * 0.15).max(15.0)),
            (Some((_, base)), _) => ((base * 0.5).max(60.0), (base * 0.25).max(25.0)),
            (None, _) => (f64::INFINITY, f64::INFINITY),
        };
        let q = queue.map(|(q, _)| q).unwrap_or(0.0);
        let congested = q > limit || self.loss > 0.10;
        let clear = q < clear_below && self.loss < 0.02;

        if congested {
            let can_cut = self.last_decrease.is_none_or(|t| now.duration_since(t) >= DECREASE_GAP);
            if can_cut {
                // Moderate loss alone is a milder signal than a growing queue.
                let factor = if q > limit || self.loss > 0.25 { 0.7 } else { 0.85 };
                self.bitrate *= factor;
                self.slow_start = false;
                self.last_decrease = Some(now);
            }
        } else if clear {
            if self.slow_start {
                self.bitrate *= 1.0 + 0.6 * dt;
            } else {
                self.bitrate += (self.bitrate * 0.08).max(150_000.0) * dt;
            }
        }
        let cap = self.cap(pixels);
        if self.bitrate >= cap {
            self.slow_start = false;
        }
        self.bitrate = self.bitrate.clamp(MIN_BITRATE, cap);
        (self.bitrate as u32, self.fps(pixels, encode_us))
    }

    /// Frame rate for the current bitrate: fewer, sharper frames on a thin
    /// link; 60 fps only when the link has room beyond what 30 fps needs.
    fn fps(&self, pixels: u32, encode_us: u32) -> u32 {
        let br = self.bitrate;
        let room = br / base_bitrate(pixels);
        let by_link = if br < 400_000.0 {
            10
        } else if br < 800_000.0 {
            15
        } else if br < 1_500_000.0 {
            20
        } else {
            match self.mode {
                Mode::Speed => 30,
                Mode::Auto if room >= 1.0 => 60,
                Mode::Smooth if room >= 0.6 => 60,
                _ => 30,
            }
        };
        let by_cpu = if encode_us == 0 {
            60
        } else {
            ((CPU_BUDGET * 1_000_000.0 / encode_us as f64) as u32).clamp(5, 60)
        };
        by_link.min(by_cpu)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FHD: u32 = 1920 * 1080;

    /// Run the controller on a simulated link of `capacity` bit/s with a 40 ms
    /// base RTT, a queue that grows when the bitrate is above capacity.
    fn simulate(mode: Mode, capacity: f64, secs: u32) -> (u32, u32) {
        let mut c = Controller::new(mode);
        let start = Instant::now();
        let step = Duration::from_millis(250);
        let mut queue_ms = 0.0f64;
        let mut out = (0, 0);
        for i in 0..secs * 4 {
            let now = start + step * i;
            let br = c.bitrate;
            // Queue grows with the excess and drains at link speed.
            queue_ms = (queue_ms + (br - capacity) / capacity * 250.0).max(0.0);
            if i % 2 == 0 {
                if let Some(n) = c.ping(now) {
                    let rtt = Duration::from_micros(((40.0 + queue_ms) * 1000.0) as u64);
                    c.pong(n, now + rtt);
                }
            }
            out = c.tick(now, step, FHD, 4000);
        }
        out
    }

    #[test]
    fn fills_a_fast_link_and_reaches_60_fps() {
        let (br, fps) = simulate(Mode::Auto, 50_000_000.0, 30);
        assert!(br as f64 >= base_bitrate(FHD) * 1.4, "bitrate {br}");
        assert_eq!(fps, 60);
    }

    #[test]
    fn stays_under_a_slow_link() {
        let (br, fps) = simulate(Mode::Auto, 1_000_000.0, 60);
        assert!(br < 1_150_000, "bitrate {br} on a 1 Mbit/s link");
        assert!(br > 500_000, "bitrate {br} is too low");
        assert!(fps <= 20, "fps {fps}");
    }

    #[test]
    fn speed_mode_caps_at_30_fps() {
        let (_, fps) = simulate(Mode::Speed, 50_000_000.0, 30);
        assert_eq!(fps, 30);
    }

    #[test]
    fn slow_cpu_limits_frame_rate() {
        let mut c = Controller::new(Mode::Smooth);
        c.bitrate = 10_000_000.0;
        // 25 ms per frame: 60% of a core allows 24 fps.
        assert_eq!(c.fps(FHD, 25_000), 24);
    }

    #[test]
    fn old_viewers_without_pongs_are_not_throttled() {
        let mut c = Controller::new(Mode::Auto);
        let start = Instant::now();
        for i in 0..40 {
            let now = start + Duration::from_millis(250) * i;
            c.ping(now); // never answered
            c.tick(now, Duration::from_millis(250), FHD, 4000);
        }
        assert!(c.bitrate >= base_bitrate(FHD), "bitrate {}", c.bitrate);
    }

    #[test]
    fn a_lost_ping_does_not_stop_the_pings() {
        let mut c = Controller::new(Mode::Auto);
        let start = Instant::now();
        assert_eq!(c.ping(start), Some(1)); // lost
        assert_eq!(c.ping(start + Duration::from_secs(1)), None);
        let later = start + PING_TIMEOUT;
        assert_eq!(c.ping(later), Some(2));
        c.pong(2, later + Duration::from_millis(20));
        assert_eq!(c.rtt_ms(), Some(20));
    }

    #[test]
    fn heavy_loss_cuts_the_bitrate() {
        let mut c = Controller::new(Mode::Auto);
        c.bitrate = 4_000_000.0;
        c.report_loss(0.3);
        let (br, _) = c.tick(Instant::now(), Duration::from_millis(250), FHD, 4000);
        assert_eq!(br, 2_800_000);
    }
}
