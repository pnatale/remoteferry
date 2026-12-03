//! Host side of a session: authenticate the viewer, then stream the screen and
//! accept input over WebRTC.

use crate::{
    audio::{self, AudioCapture},
    clipboard::{ClipWatch, CLIP_MAX_BYTES},
    engine::{kind_is_unattended, CoreEvent, SessionInput, Shared},
    input::{InputEvent, Injector},
    media::{Pipeline, Quality},
    monitors::{self, MonitorInfo},
    rate::{self, Controller, Mode},
    rtc,
};
use rf_proto::{
    crypto::{b64, unb64, HostPake, PasswordVerifier, Role, SecureChannel},
    session::{DenyReason, Handshake, SecureMsg},
    PROTOCOL_VERSION,
};
use serde::Deserialize;
use std::{
    collections::{HashMap, VecDeque},
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};
use tokio::sync::mpsc;
use tracing::{debug, info, warn};
use webrtc::{
    data_channel::data_channel_message::DataChannelMessage,
    peer_connection::{peer_connection_state::RTCPeerConnectionState, sdp::session_description::RTCSessionDescription},
    rtcp::{
        payload_feedbacks::{full_intra_request::FullIntraRequest, picture_loss_indication::PictureLossIndication},
        receiver_report::ReceiverReport,
    },
};

// ------------------------------------------------------------------ lockout --

/// Brute-force protection. Each viewer device gets a growing lock after
/// repeated failures, and the host stops accepting attempts for a while if
/// there are too many failures overall.
#[derive(Default)]
pub struct Lockout {
    per_viewer: HashMap<u32, (u32, Option<Instant>)>,
    global: VecDeque<Instant>,
    global_until: Option<Instant>,
}

const FREE_ATTEMPTS: u32 = 3;
const GLOBAL_MAX: usize = 20;
const GLOBAL_WINDOW: Duration = Duration::from_secs(600);
const GLOBAL_LOCK: Duration = Duration::from_secs(300);

impl Lockout {
    /// Seconds to wait before `viewer` may try again, if locked.
    pub fn check(&mut self, viewer: u32) -> Option<u64> {
        let now = Instant::now();
        let remaining = |until: Option<Instant>| until.filter(|u| *u > now).map(|u| (u - now).as_secs() + 1);
        if let Some(s) = remaining(self.global_until) {
            return Some(s);
        }
        self.per_viewer.get(&viewer).and_then(|(_, until)| remaining(*until))
    }

    pub fn fail(&mut self, viewer: u32) {
        let now = Instant::now();
        let entry = self.per_viewer.entry(viewer).or_insert((0, None));
        entry.0 += 1;
        if entry.0 >= FREE_ATTEMPTS {
            let secs = (30u64 << (entry.0 - FREE_ATTEMPTS).min(7)).min(3600);
            entry.1 = Some(now + Duration::from_secs(secs));
        }
        self.global.push_back(now);
        while self.global.front().is_some_and(|t| now.duration_since(*t) > GLOBAL_WINDOW) {
            self.global.pop_front();
        }
        if self.global.len() >= GLOBAL_MAX {
            self.global_until = Some(now + GLOBAL_LOCK);
            self.global.clear();
        }
    }

    pub fn success(&mut self, viewer: u32) {
        self.per_viewer.remove(&viewer);
    }
}

// ----------------------------------------------------------------- helpers --

pub(crate) async fn send_hs(shared: &Shared, session: u64, msg: &Handshake) {
    shared.relay(session, serde_json::to_string(msg).unwrap()).await;
}

/// Wait for the next handshake message. `Err` carries a reason code.
pub(crate) async fn recv_hs(rx: &mut mpsc::Receiver<SessionInput>, timeout: Duration) -> Result<Handshake, String> {
    loop {
        match tokio::time::timeout(timeout, rx.recv()).await {
            Err(_) => return Err("timeout".into()),
            Ok(None) | Ok(Some(SessionInput::Close)) => return Err("closed".into()),
            Ok(Some(SessionInput::Closed(r))) => return Err(r),
            Ok(Some(SessionInput::Answer(_))) | Ok(Some(SessionInput::Chat(_))) => continue,
            Ok(Some(SessionInput::Relay(p))) => {
                return serde_json::from_str(&p).map_err(|_| "protocol_error".to_string())
            }
        }
    }
}

pub(crate) async fn send_secure(shared: &Shared, session: u64, ch: &mut SecureChannel, msg: &SecureMsg) {
    let data = ch.seal(serde_json::to_string(msg).unwrap().as_bytes());
    send_hs(shared, session, &Handshake::Secure { data }).await;
}

pub(crate) fn open_secure(ch: &mut SecureChannel, hs: Handshake) -> Result<SecureMsg, String> {
    let Handshake::Secure { data } = hs else { return Err("protocol_error".into()) };
    let plain = ch.open(&data).map_err(|_| "protocol_error".to_string())?;
    serde_json::from_slice(&plain).map_err(|_| "protocol_error".to_string())
}

// ------------------------------------------------------------- the session --

pub(crate) async fn run(shared: Arc<Shared>, session: u64, from: u32, mut rx: mpsc::Receiver<SessionInput>) {
    let reason = match session_inner(&shared, session, from, &mut rx).await {
        Ok(r) => r,
        Err(r) => r,
    };
    shared.unregister(session);
    shared.close(session).await;
    shared.emit(CoreEvent::HostSessionEnded { session, reason });
}

async fn authenticate(
    shared: &Shared,
    session: u64,
    from: u32,
    rx: &mut mpsc::Receiver<SessionInput>,
) -> Result<(SecureChannel, bool), String> {
    let Handshake::Hello { version } = recv_hs(rx, Duration::from_secs(15)).await? else {
        return Err("protocol_error".into());
    };
    if version != PROTOCOL_VERSION {
        return Err("version_mismatch".into());
    }
    let my_id = shared.my_id().ok_or("offline")?;

    let locked = shared.lockout.lock().unwrap().check(from);
    if let Some(secs) = locked {
        send_hs(shared, session, &Handshake::Denied { reason: DenyReason::TooManyAttempts, retry_after_secs: secs })
            .await;
        return Err("locked_out".into());
    }

    let (temp, perm): (PasswordVerifier, PasswordVerifier) = {
        let p = shared.passwords.read().unwrap();
        (p.one_time_verifier.clone(), p.permanent.clone().unwrap_or_else(PasswordVerifier::unmatchable))
    };
    send_hs(shared, session, &Handshake::Salts { temp: b64(&temp.salt), perm: b64(&perm.salt) }).await;

    let Handshake::ViewerPake { temp: a0, perm: a1 } = recv_hs(rx, Duration::from_secs(30)).await? else {
        return Err("protocol_error".into());
    };
    let a0 = unb64(&a0).map_err(|_| "protocol_error")?;
    let a1 = unb64(&a1).map_err(|_| "protocol_error")?;
    let (pake, reply) = HostPake::respond(my_id, &temp, &perm, [&a0, &a1]);
    send_hs(
        shared,
        session,
        &Handshake::HostPake {
            temp: b64(&reply.msgs[0]),
            perm: b64(&reply.msgs[1]),
            confirm_temp: b64(&reply.confirms[0]),
            confirm_perm: b64(&reply.confirms[1]),
        },
    )
    .await;

    let confirm = recv_hs(rx, Duration::from_secs(30)).await;
    let verified = match confirm {
        Ok(Handshake::ViewerConfirm { mac }) => unb64(&mac).ok().and_then(|m| pake.verify(&m).ok()),
        _ => None,
    };
    let Some((key, kind)) = verified else {
        shared.lockout.lock().unwrap().fail(from);
        send_hs(shared, session, &Handshake::Denied { reason: DenyReason::WrongPassword, retry_after_secs: 0 }).await;
        warn!("failed login attempt from {}", rf_proto::format_id(from));
        return Err("wrong_password".into());
    };
    shared.lockout.lock().unwrap().success(from);
    Ok((SecureChannel::new(key, Role::Host), kind_is_unattended(kind)))
}

/// Messages from the viewer's data channel that are not input.
#[derive(Deserialize)]
#[serde(tag = "t")]
enum ControlMsg {
    #[serde(rename = "hello")]
    Hello,
    #[serde(rename = "mon")]
    Monitor { i: usize },
    #[serde(rename = "kf")]
    Keyframe,
    /// Answer to our `ping` (adaptive quality).
    #[serde(rename = "pong")]
    Pong { n: u64 },
    /// The viewer's quality preference.
    #[serde(rename = "quality")]
    Quality { m: Mode },
    /// A chat message from the viewer.
    #[serde(rename = "chat")]
    Chat { text: String },
    /// Clipboard sync on or off (off until the viewer turns it on).
    #[serde(rename = "clipsync")]
    ClipSync { on: bool },
    /// Text the viewer copied: put it on this computer's clipboard.
    #[serde(rename = "clip")]
    Clip { text: String },
    /// The remote computer's sound on or off (off until the viewer asks).
    #[serde(rename = "audio")]
    Audio { on: bool },
    /// Black out this computer's screens while the viewer works.
    #[serde(rename = "privacy")]
    Privacy { on: bool },
}

/// Longest chat message, in characters.
const CHAT_MAX_CHARS: usize = 2000;

async fn session_inner(
    shared: &Arc<Shared>,
    session: u64,
    from: u32,
    rx: &mut mpsc::Receiver<SessionInput>,
) -> Result<String, String> {
    let (mut channel, unattended) = authenticate(shared, session, from, rx).await?;
    info!("{} connected (unattended: {unattended})", rf_proto::format_id(from));
    shared.emit(CoreEvent::HostSessionStarted { session, from, unattended });

    send_secure(
        shared,
        session,
        &mut channel,
        &SecureMsg::HostInfo { name: shared.host_name.clone(), os: std::env::consts::OS.into() },
    )
    .await;

    // ---- WebRTC ----
    let force_kf = Arc::new(AtomicBool::new(true));
    let rtc::HostPeer { pc, video: track, video_sender: sender, audio: audio_track } =
        rtc::host_peer(&shared.ice()).await.map_err(|e| {
            warn!("webrtc: {e}");
            "webrtc_error".to_string()
        })?;
    // File transfer runs on its own channel, opened by the viewer.
    let files_shared = shared.clone();
    pc.on_data_channel(Box::new(move |d| {
        if d.label() == crate::files::LABEL {
            crate::files::attach(d, files_shared.clone(), session);
        }
        Box::pin(async {})
    }));
    let (state_tx, mut state_rx) = mpsc::channel::<RTCPeerConnectionState>(8);
    pc.on_peer_connection_state_change(Box::new(move |s| {
        let _ = state_tx.try_send(s);
        Box::pin(async {})
    }));

    let kf = force_kf.clone();
    // Packet loss reported by the viewer, in 1/256 (RTCP "fraction lost").
    let loss = Arc::new(AtomicU32::new(0));
    let loss_w = loss.clone();
    tokio::spawn(async move {
        while let Ok((packets, _)) = sender.read_rtcp().await {
            for p in packets {
                let any = p.as_any();
                if any.is::<PictureLossIndication>() || any.is::<FullIntraRequest>() {
                    kf.store(true, Ordering::Relaxed);
                } else if let Some(rr) = any.downcast_ref::<ReceiverReport>() {
                    if let Some(r) = rr.reports.first() {
                        loss_w.store(r.fraction_lost as u32, Ordering::Relaxed);
                    }
                }
            }
        }
    });

    let dc = pc.create_data_channel("control", None).await.map_err(|_| "webrtc_error")?;
    let (ctl_tx, mut ctl_rx) = mpsc::channel::<String>(1024);
    dc.on_message(Box::new(move |m: DataChannelMessage| {
        if let Ok(s) = String::from_utf8(m.data.to_vec()) {
            let _ = ctl_tx.try_send(s);
        }
        Box::pin(async {})
    }));

    let offer = rtc::local_offer(&pc).await.map_err(|_| "webrtc_error")?;
    send_secure(shared, session, &mut channel, &SecureMsg::Offer { sdp: offer }).await;

    let answer = loop {
        let hs = recv_hs(rx, Duration::from_secs(30)).await?;
        match open_secure(&mut channel, hs)? {
            SecureMsg::Answer { sdp } => break sdp,
            SecureMsg::Bye => return Ok("closed_by_viewer".into()),
            _ => continue,
        }
    };
    pc.set_remote_description(RTCSessionDescription::answer(answer).map_err(|_| "protocol_error")?)
        .await
        .map_err(|_| "webrtc_error")?;

    // ---- streaming ----
    let monitors = monitors::list();
    let Some(first) = monitors.first().cloned() else {
        let _ = pc.close().await;
        return Err("no_monitor".into());
    };
    let rt = tokio::runtime::Handle::current();
    let (err_tx, mut err_rx) = mpsc::channel::<String>(1);
    let quality = Arc::new(Quality::new(rate::START_BITRATE, crate::media::FPS));
    let mut control = Controller::new(Mode::Auto);
    let start_pipeline = |m: MonitorInfo| {
        let err_tx = err_tx.clone();
        Pipeline::start(m, track.clone(), rt.clone(), force_kf.clone(), quality.clone(), move |e| {
            let _ = err_tx.try_send(e);
        })
    };
    let mut ticker = tokio::time::interval(Duration::from_millis(250));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut ticks = 0u64;
    let mut last_tick = Instant::now();
    let mut last_stats = (Instant::now(), 0u64, 0u64);
    let mut active = 0usize;
    let mut pipeline = Some(start_pipeline(first.clone()));
    let injector = Injector::new(first);
    let mut clip: Option<(ClipWatch, mpsc::Receiver<String>)> = None;
    let mut sound: Option<AudioCapture> = None;
    let monitors_msg = |active: usize| {
        serde_json::json!({ "t": "monitors", "active": active, "list": monitors }).to_string()
    };

    let reason = loop {
        tokio::select! {
            input = rx.recv() => match input {
                None | Some(SessionInput::Close) => {
                    send_secure(shared, session, &mut channel, &SecureMsg::Bye).await;
                    break "closed_by_host".to_string();
                }
                Some(SessionInput::Closed(r)) => break r,
                Some(SessionInput::Relay(p)) => {
                    if let Ok(hs) = serde_json::from_str::<Handshake>(&p) {
                        if let Ok(SecureMsg::Bye) = open_secure(&mut channel, hs) {
                            break "closed_by_viewer".to_string();
                        }
                    }
                }
                Some(SessionInput::Answer(_)) => {}
                Some(SessionInput::Chat(text)) => {
                    let text: String = text.chars().take(CHAT_MAX_CHARS).collect();
                    let _ = dc.send_text(serde_json::json!({ "t": "chat", "text": text }).to_string()).await;
                }
            },
            state = state_rx.recv() => match state {
                Some(RTCPeerConnectionState::Failed) | Some(RTCPeerConnectionState::Closed) | None => {
                    break "connection_lost".to_string();
                }
                _ => {}
            },
            _ = ticker.tick() => {
                let now = Instant::now();
                ticks += 1;
                control.report_loss(loss.load(Ordering::Relaxed) as f64 / 256.0);
                if ticks.is_multiple_of(2) {
                    if let Some(n) = control.ping(now) {
                        let _ = dc.send_text(serde_json::json!({ "t": "ping", "n": n }).to_string()).await;
                    }
                }
                let (bps, fps) = control.tick(
                    now,
                    now.duration_since(last_tick),
                    quality.pixels.load(Ordering::Relaxed),
                    quality.encode_us.load(Ordering::Relaxed),
                );
                last_tick = now;
                quality.bitrate.store(bps, Ordering::Relaxed);
                quality.fps.store(fps, Ordering::Relaxed);
                // Once a second: what is actually being sent, for the viewer's toolbar.
                if ticks.is_multiple_of(4) {
                    let bytes = quality.sent_bytes.load(Ordering::Relaxed);
                    let frames = quality.sent_frames.load(Ordering::Relaxed);
                    let secs = now.duration_since(last_stats.0).as_secs_f64().max(0.001);
                    let stats = serde_json::json!({
                        "t": "stats",
                        "fps": ((frames - last_stats.2) as f64 / secs).round(),
                        "kbps": ((bytes - last_stats.1) as f64 * 8.0 / 1000.0 / secs).round(),
                        "target_kbps": bps / 1000,
                        "max_fps": fps,
                        "rtt": control.rtt_ms(),
                    });
                    last_stats = (now, bytes, frames);
                    debug!("stats: {stats}");
                    let _ = dc.send_text(stats.to_string()).await;
                }
            },
            copied = async { clip.as_mut().unwrap().1.recv().await }, if clip.is_some() => {
                match copied {
                    Some(text) => {
                        debug!("clipboard: {} bytes to the viewer", text.len());
                        let _ = dc.send_text(serde_json::json!({ "t": "clip", "text": text }).to_string()).await;
                    }
                    None => clip = None,
                }
            },
            err = err_rx.recv() => {
                let code = if crate::permissions::check().screen_recording { "capture_failed" } else { "screen_permission" };
                warn!("capture error: {err:?}");
                let _ = dc.send_text(serde_json::json!({ "t": "error", "code": code }).to_string()).await;
            },
            ctl = ctl_rx.recv() => {
                let Some(text) = ctl else { continue };
                if let Ok(ev) = serde_json::from_str::<InputEvent>(&text) {
                    injector.send(ev);
                } else if let Ok(msg) = serde_json::from_str::<ControlMsg>(&text) {
                    match msg {
                        ControlMsg::Hello => {
                            let _ = dc.send_text(monitors_msg(active)).await;
                            // What this host understands beyond the basics (older hosts send nothing).
                            let caps = serde_json::json!({ "t": "caps", "chat": true, "clip": true, "text": true, "files": true, "audio": audio::supported(),
                                "privacy": cfg!(any(target_os = "macos", target_os = "windows")) });
                            let _ = dc.send_text(caps.to_string()).await;
                            if !crate::permissions::check().accessibility {
                                let _ = dc.send_text(serde_json::json!({ "t": "error", "code": "input_permission" }).to_string()).await;
                            }
                        }
                        ControlMsg::Keyframe => force_kf.store(true, Ordering::Relaxed),
                        ControlMsg::Chat { text } => {
                            let text: String = text.chars().take(CHAT_MAX_CHARS).collect();
                            if !text.trim().is_empty() {
                                shared.emit(CoreEvent::HostChat { session, text });
                            }
                        }
                        ControlMsg::ClipSync { on } => {
                            debug!("clipboard sync: {on}");
                            if on != clip.is_some() {
                                clip = on.then(ClipWatch::start);
                            }
                        }
                        ControlMsg::Clip { text } => {
                            if let Some((watch, _)) = &clip {
                                if text.len() <= CLIP_MAX_BYTES {
                                    debug!("clipboard: {} bytes from the viewer", text.len());
                                    watch.set(text);
                                }
                            }
                        }
                        ControlMsg::Privacy { on } => {
                            info!("privacy mode: {on}");
                            shared.emit(CoreEvent::HostPrivacy { session, on });
                            let _ = dc.send_text(serde_json::json!({ "t": "privacy", "on": on }).to_string()).await;
                        }
                        ControlMsg::Audio { on } => {
                            if !on {
                                sound = None;
                            } else if sound.is_none() {
                                match AudioCapture::start(audio_track.clone(), rt.clone()) {
                                    Ok(a) => sound = Some(a),
                                    Err(e) => {
                                        warn!("audio: {e}");
                                        let _ = dc.send_text(serde_json::json!({ "t": "error", "code": "audio_failed" }).to_string()).await;
                                    }
                                }
                            }
                        }
                        ControlMsg::Pong { n } => control.pong(n, Instant::now()),
                        ControlMsg::Quality { m } => {
                            info!("quality mode: {m:?}");
                            control.set_mode(m);
                        }
                        ControlMsg::Monitor { i } => {
                            if let Some(m) = monitors.get(i).cloned() {
                                active = i;
                                drop(pipeline.take()); // stop the old capture first
                                force_kf.store(true, Ordering::Relaxed);
                                pipeline = Some(start_pipeline(m.clone()));
                                injector.set_monitor(m);
                                let _ = dc.send_text(monitors_msg(active)).await;
                            }
                        }
                    }
                }
            }
        }
    };
    drop(sound);
    drop(pipeline);
    drop(injector);
    let _ = pc.close().await;
    info!("session with {} ended: {reason}", rf_proto::format_id(from));
    Ok(reason)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lockout_grows() {
        let mut l = Lockout::default();
        assert!(l.check(1).is_none());
        l.fail(1);
        l.fail(1);
        assert!(l.check(1).is_none());
        l.fail(1);
        assert!(l.check(1).is_some());
        assert!(l.check(2).is_none(), "other viewers are not affected");
        l.success(1);
        assert!(l.check(1).is_none());
    }

    #[test]
    fn global_lock() {
        let mut l = Lockout::default();
        for v in 0..GLOBAL_MAX as u32 {
            l.fail(1000 + v);
        }
        assert!(l.check(42).is_some());
    }
}
