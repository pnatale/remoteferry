//! RemoteFerry viewer core for iOS.
//!
//! A small C API (see `include/rf_mobile.h`) over [`rf_core::Engine`] built
//! without the host role, plus the viewer's WebRTC peer: the host's H.264
//! stream is depacketized here and handed to the app as Annex-B access units
//! (the app decodes them with VideoToolbox), and the control data channel is
//! bridged as JSON text.
//!
//! Everything the app needs to know arrives through the event callback as a
//! JSON object with a `type` field: the engine's own events (`status`,
//! `viewer_failed`, `viewer_closed`, `notices_changed`) and these:
//! `viewer_offer` (authenticated, WebRTC starting), `peer_state`,
//! `channel_open` and `control` (a message from the host, e.g. `stats`,
//! `monitors`, `error`). Callbacks run on background threads.

use bytes::Bytes;
use rf_core::{rtc, CoreEvent, DeviceKey, Engine};
use rf_proto::signal::IceConfig;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    ffi::{c_char, c_void, CStr, CString},
    path::PathBuf,
    sync::{
        atomic::{AtomicU32, Ordering},
        Arc, Mutex, OnceLock,
    },
    time::Duration,
};
use tracing::{info, warn};
use webrtc::{
    api::{interceptor_registry::register_default_interceptors, media_engine::MediaEngine, APIBuilder},
    data_channel::{data_channel_message::DataChannelMessage, RTCDataChannel},
    interceptor::registry::Registry,
    media::io::sample_builder::SampleBuilder,
    peer_connection::{
        configuration::RTCConfiguration, peer_connection_state::RTCPeerConnectionState,
        sdp::session_description::RTCSessionDescription, RTCPeerConnection,
    },
    rtcp::payload_feedbacks::picture_loss_indication::PictureLossIndication,
    rtp::codecs::h264::H264Packet,
    track::track_remote::TrackRemote,
};

/// `void (*)(void *ctx, const char *json)`
pub type EventCallback = extern "C" fn(ctx: *mut c_void, json: *const c_char);
/// `void (*)(void *ctx, const char *session, const uint8_t *data, size_t len, uint32_t rtp_ts, uint8_t keyframe)`
pub type FrameCallback =
    extern "C" fn(ctx: *mut c_void, session: *const c_char, data: *const u8, len: usize, rtp_ts: u32, keyframe: u8);

struct Callbacks {
    event: EventCallback,
    frame: FrameCallback,
    /// The app's context pointer, kept as an integer so it can cross threads.
    ctx: usize,
}

impl Callbacks {
    fn emit(&self, v: Value) {
        if let Ok(s) = CString::new(v.to_string()) {
            (self.event)(self.ctx as *mut c_void, s.as_ptr());
        }
    }

    fn frame(&self, session: u64, data: &Bytes, rtp_ts: u32, keyframe: bool) {
        let s = CString::new(session.to_string()).unwrap();
        (self.frame)(self.ctx as *mut c_void, s.as_ptr(), data.as_ptr(), data.len(), rtp_ts, keyframe as u8);
    }
}

struct Peer {
    pc: Arc<RTCPeerConnection>,
    dc: Mutex<Option<Arc<RTCDataChannel>>>,
    /// SSRC of the incoming video, for keyframe requests (0 until known).
    media_ssrc: AtomicU32,
}

struct App {
    rt: tokio::runtime::Runtime,
    engine: Engine,
    cb: Arc<Callbacks>,
    peers: Mutex<HashMap<u64, Arc<Peer>>>,
}

static APP: OnceLock<App> = OnceLock::new();

fn app() -> Option<&'static App> {
    APP.get()
}

/// # Safety
/// `p` must be null or a valid NUL-terminated string.
unsafe fn string(p: *const c_char) -> Option<String> {
    if p.is_null() {
        return None;
    }
    CStr::from_ptr(p).to_str().ok().map(str::to_owned)
}

fn load_key(dir: &PathBuf) -> DeviceKey {
    let path = dir.join("device.key");
    if let Ok(bytes) = std::fs::read(&path) {
        if let Ok(k) = DeviceKey::from_bytes(&bytes) {
            return k;
        }
    }
    let k = DeviceKey::generate();
    let _ = std::fs::create_dir_all(dir);
    if let Err(e) = std::fs::write(&path, k.to_bytes()) {
        warn!("cannot save the device key: {e}");
    }
    k
}

// ------------------------------------------------------------------ C API --

/// Start the engine. Returns 0 on success, 1 if it was already started, -1 on
/// bad arguments.
///
/// # Safety
/// String arguments must be valid NUL-terminated UTF-8; the callbacks and
/// `ctx` must stay valid for the life of the process.
#[no_mangle]
pub unsafe extern "C" fn rf_start(
    server_url: *const c_char,
    data_dir: *const c_char,
    device_name: *const c_char,
    event: EventCallback,
    frame: FrameCallback,
    ctx: *mut c_void,
) -> i32 {
    if APP.get().is_some() {
        return 1;
    }
    let (Some(url), Some(dir), Some(name)) = (string(server_url), string(data_dir), string(device_name)) else {
        return -1;
    };
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,webrtc=warn,webrtc_ice=warn".into()),
        )
        .with_writer(std::io::stderr)
        .try_init();

    let rt = match tokio::runtime::Builder::new_multi_thread().enable_all().worker_threads(2).build() {
        Ok(rt) => rt,
        Err(_) => return -1,
    };
    let key = load_key(&PathBuf::from(dir));
    let (engine, mut events) = rt.block_on(async { Engine::start(url, key, None, name) });
    let cb = Arc::new(Callbacks { event, frame, ctx: ctx as usize });
    let app = App { rt, engine, cb, peers: Mutex::new(HashMap::new()) };
    if APP.set(app).is_err() {
        return 1;
    }
    let app = APP.get().unwrap();
    app.rt.spawn(async move {
        while let Some(ev) = events.recv().await {
            on_core_event(ev);
        }
    });
    0
}

/// Connect to `id` (digits, spaces and dashes allowed). Returns 0, or -1 if
/// the ID is not valid or the engine is not started. Progress arrives as events.
///
/// # Safety
/// String arguments must be valid NUL-terminated UTF-8.
#[no_mangle]
pub unsafe extern "C" fn rf_connect(id: *const c_char, password: *const c_char) -> i32 {
    let (Some(app), Some(id), Some(pw)) = (app(), string(id), string(password)) else { return -1 };
    let Some(target) = rf_core::parse_id(&id) else { return -1 };
    app.engine.connect(target, pw);
    0
}

/// Send a control message (JSON text) to the host over the data channel.
///
/// # Safety
/// String arguments must be valid NUL-terminated UTF-8.
#[no_mangle]
pub unsafe extern "C" fn rf_send(session: *const c_char, json: *const c_char) {
    let (Some(app), Some(s), Some(text)) = (app(), string(session), string(json)) else { return };
    let Some(peer) = s.parse::<u64>().ok().and_then(|s| app.peers.lock().unwrap().get(&s).cloned()) else { return };
    let dc = peer.dc.lock().unwrap().clone();
    if let Some(dc) = dc {
        app.rt.spawn(async move {
            let _ = dc.send_text(text).await;
        });
    }
}

/// Ask the host for a keyframe (after a decode error or on resume).
///
/// # Safety
/// `session` must be a valid NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn rf_request_keyframe(session: *const c_char) {
    let (Some(app), Some(s)) = (app(), string(session)) else { return };
    if let Ok(s) = s.parse::<u64>() {
        request_keyframe(app, s);
    }
}

/// Close a session.
///
/// # Safety
/// `session` must be a valid NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn rf_close(session: *const c_char) {
    let (Some(app), Some(s)) = (app(), string(session)) else { return };
    let Ok(s) = s.parse::<u64>() else { return };
    let engine = app.engine.clone();
    app.rt.spawn(async move {
        engine.close(s).await;
        drop_peer(s).await;
    });
}

/// Ask which of these devices are online (IDs separated by commas). The
/// answer arrives as a `presence` event with the `online` IDs. Returns 1 if
/// asked, 0 if the server cannot answer (offline or too old).
///
/// # Safety
/// `ids` must be a valid NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn rf_presence(ids: *const c_char) -> i32 {
    let (Some(app), Some(list)) = (app(), string(ids)) else { return 0 };
    let ids: Vec<u32> = list.split(',').filter_map(rf_core::parse_id).collect();
    (!ids.is_empty() && app.engine.presence(ids)) as i32
}

/// Format a device ID for display (`123456789` -> `123 456 789`). The result
/// must be released with [`rf_free_string`]; null if `id` is not valid.
///
/// # Safety
/// `id` must be a valid NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn rf_format_id(id: *const c_char) -> *mut c_char {
    let Some(target) = string(id).and_then(|s| rf_core::parse_id(&s)) else { return std::ptr::null_mut() };
    CString::new(rf_core::format_id(target)).map(CString::into_raw).unwrap_or(std::ptr::null_mut())
}

/// # Safety
/// `s` must come from this library (or be null).
#[no_mangle]
pub unsafe extern "C" fn rf_free_string(s: *mut c_char) {
    if !s.is_null() {
        drop(CString::from_raw(s));
    }
}

// --------------------------------------------------------------- internals --

fn on_core_event(ev: CoreEvent) {
    let Some(app) = app() else { return };
    match ev {
        CoreEvent::ViewerOffer { session, target, sdp, host_name, host_os, ice } => {
            app.cb.emit(json!({
                "type": "viewer_offer",
                "session": session.to_string(),
                "target": target,
                "host_name": host_name,
                "host_os": host_os,
            }));
            app.rt.spawn(async move {
                if let Err(e) = start_peer(app, session, sdp, ice).await {
                    warn!("webrtc: {e}");
                    app.cb.emit(json!({ "type": "viewer_failed", "target": target, "reason": "webrtc_error", "retry_after_secs": 0 }));
                    app.engine.close(session).await;
                    drop_peer(session).await;
                }
            });
        }
        CoreEvent::ViewerClosed { session, .. } => {
            if let Ok(v) = serde_json::to_value(&ev) {
                app.cb.emit(v);
            }
            app.rt.spawn(drop_peer(session));
        }
        other => {
            if let Ok(v) = serde_json::to_value(&other) {
                app.cb.emit(v);
            }
        }
    }
}

async fn drop_peer(session: u64) {
    let Some(app) = app() else { return };
    let peer = app.peers.lock().unwrap().remove(&session);
    if let Some(p) = peer {
        let _ = p.pc.close().await;
    }
}

fn request_keyframe(app: &'static App, session: u64) {
    let Some(peer) = app.peers.lock().unwrap().get(&session).cloned() else { return };
    app.rt.spawn(async move {
        let ssrc = peer.media_ssrc.load(Ordering::Relaxed);
        if ssrc != 0 {
            let _ = peer.pc.write_rtcp(&[Box::new(PictureLossIndication { sender_ssrc: 0, media_ssrc: ssrc })]).await;
        }
        let dc = peer.dc.lock().unwrap().clone();
        if let Some(dc) = dc {
            let _ = dc.send_text(json!({ "t": "kf" }).to_string()).await;
        }
    });
}

async fn start_peer(app: &'static App, session: u64, offer: String, ice: IceConfig) -> webrtc::error::Result<()> {
    let mut media = MediaEngine::default();
    media.register_default_codecs()?;
    let registry = register_default_interceptors(Registry::new(), &mut media)?;
    let api = APIBuilder::new().with_media_engine(media).with_interceptor_registry(registry).build();
    let pc = Arc::new(
        api.new_peer_connection(RTCConfiguration { ice_servers: rtc::ice_servers(&ice), ..Default::default() })
            .await?,
    );
    let peer = Arc::new(Peer { pc: pc.clone(), dc: Mutex::new(None), media_ssrc: AtomicU32::new(0) });
    app.peers.lock().unwrap().insert(session, peer.clone());

    let cb = app.cb.clone();
    pc.on_peer_connection_state_change(Box::new(move |state| {
        let name = match state {
            RTCPeerConnectionState::New => "new",
            RTCPeerConnectionState::Connecting => "connecting",
            RTCPeerConnectionState::Connected => "connected",
            RTCPeerConnectionState::Disconnected => "disconnected",
            RTCPeerConnectionState::Failed => "failed",
            RTCPeerConnectionState::Closed => "closed",
            _ => "unknown",
        };
        cb.emit(json!({ "type": "peer_state", "session": session.to_string(), "state": name }));
        Box::pin(async {})
    }));

    let p = peer.clone();
    pc.on_track(Box::new(move |track, _, _| {
        let p = p.clone();
        Box::pin(async move {
            p.media_ssrc.store(track.ssrc(), Ordering::Relaxed);
            tokio::spawn(read_video(app, session, track));
        })
    }));

    let p = peer.clone();
    pc.on_data_channel(Box::new(move |dc: Arc<RTCDataChannel>| {
        let p = p.clone();
        Box::pin(async move {
            *p.dc.lock().unwrap() = Some(dc.clone());
            let cb = app.cb.clone();
            dc.on_open(Box::new(move || {
                cb.emit(json!({ "type": "channel_open", "session": session.to_string() }));
                Box::pin(async {})
            }));
            let cb = app.cb.clone();
            let reply = dc.clone();
            dc.on_message(Box::new(move |m: DataChannelMessage| {
                let cb = cb.clone();
                let reply = reply.clone();
                Box::pin(async move {
                    let Ok(msg) = serde_json::from_slice::<Value>(&m.data) else { return };
                    // Answer pings here: the round trip drives the host's adaptive quality.
                    if msg.get("t").and_then(Value::as_str) == Some("ping") {
                        let n = msg.get("n").cloned().unwrap_or(Value::Null);
                        let _ = reply.send_text(json!({ "t": "pong", "n": n }).to_string()).await;
                        return;
                    }
                    cb.emit(json!({ "type": "control", "session": session.to_string(), "msg": msg }));
                })
            }));
        })
    }));

    pc.set_remote_description(RTCSessionDescription::offer(offer)?).await?;
    let answer = pc.create_answer(None).await?;
    let mut gathered = pc.gathering_complete_promise().await;
    pc.set_local_description(answer).await?;
    let _ = tokio::time::timeout(Duration::from_secs(3), gathered.recv()).await;
    let sdp = pc.local_description().await.map(|d| d.sdp).unwrap_or_default();
    app.engine.answer(session, sdp).await;
    info!("answer sent for session {session}");
    Ok(())
}

/// Reassemble the H.264 stream into access units and hand them to the app.
async fn read_video(app: &'static App, session: u64, track: Arc<TrackRemote>) {
    let mut builder = SampleBuilder::new(512, H264Packet::default(), 90_000);
    let mut waiting_for_keyframe = true;
    while let Ok((pkt, _)) = track.read_rtp().await {
        builder.push(pkt);
        while let Some(sample) = builder.pop() {
            if sample.prev_dropped_packets > 0 {
                // A gap: the next frames would decode to garbage until a keyframe.
                waiting_for_keyframe = true;
                request_keyframe(app, session);
            }
            let key = is_keyframe(&sample.data);
            if waiting_for_keyframe && !key {
                continue;
            }
            waiting_for_keyframe = false;
            app.cb.frame(session, &sample.data, sample.packet_timestamp, key);
        }
    }
}

/// Whether an Annex-B access unit starts a new picture sequence (SPS or IDR).
fn is_keyframe(data: &[u8]) -> bool {
    let mut i = 0;
    while i + 3 < data.len() {
        if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            let nal = data[i + 3] & 0x1f;
            if nal == 5 || nal == 7 {
                return true;
            }
            i += 3;
        } else {
            i += 1;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    #[test]
    fn keyframes() {
        assert!(super::is_keyframe(&[0, 0, 0, 1, 0x67, 1, 2, 0, 0, 1, 0x68, 0, 0, 1, 0x65]));
        assert!(!super::is_keyframe(&[0, 0, 0, 1, 0x41, 9, 9]));
    }
}
