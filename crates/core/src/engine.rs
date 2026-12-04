//! The engine ties everything together: it keeps the device online, routes
//! relayed messages to sessions, and reports what happens to the UI.

#[cfg(feature = "host")]
use crate::host;
use crate::{signaling, viewer};
use rf_proto::{
    crypto::{DeviceKey, PasswordVerifier},
    signal::{ClientMsg, ErrorCode, IceConfig, ServerMsg},
};
use serde::Serialize;
use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex, RwLock},
};
use tokio::sync::{mpsc, oneshot};
use tracing::debug;

/// What the UI needs to know. Serialized to the front end as-is.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum CoreEvent {
    Status { state: String, id: Option<u32>, detail: Option<String> },
    /// Someone authenticated and is now controlling this device.
    HostSessionStarted {
        #[serde(serialize_with = "as_str")]
        session: u64,
        from: u32,
        unattended: bool,
    },
    HostSessionEnded {
        #[serde(serialize_with = "as_str")]
        session: u64,
        reason: String,
    },
    /// Viewer side: authenticated, here is the host's WebRTC offer.
    ViewerOffer {
        #[serde(serialize_with = "as_str")]
        session: u64,
        target: u32,
        sdp: String,
        host_name: String,
        host_os: String,
        ice: IceConfig,
    },
    /// Viewer side: the attempt failed. `reason` is a stable code for i18n.
    ViewerFailed { target: u32, reason: String, retry_after_secs: u64 },
    ViewerClosed {
        #[serde(serialize_with = "as_str")]
        session: u64,
        reason: String,
    },
    /// The server published or removed a notice.
    NoticesChanged,
    /// Host side: the viewer sent a chat message.
    HostChat {
        #[serde(serialize_with = "as_str")]
        session: u64,
        text: String,
    },
    /// Host side: the viewer turned privacy mode (a black screen here) on or off.
    HostPrivacy {
        #[serde(serialize_with = "as_str")]
        session: u64,
        on: bool,
    },
    /// Host side: the viewer sent a file, now in `path`.
    HostFileReceived {
        #[serde(serialize_with = "as_str")]
        session: u64,
        name: String,
        path: String,
    },
    /// Answer to [`Engine::presence`]: the asked devices that are online.
    Presence { online: Vec<u32> },
}

/// Session IDs are 64-bit: send them to JavaScript as strings.
fn as_str<S: serde::Serializer>(v: &u64, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&v.to_string())
}

/// Passwords that unlock this device.
pub struct Passwords {
    /// Shown on screen, changes every start (and on demand).
    pub one_time: String,
    pub one_time_verifier: PasswordVerifier,
    /// Unattended access.
    pub permanent: Option<PasswordVerifier>,
}

impl Passwords {
    pub fn new(permanent: Option<PasswordVerifier>) -> Self {
        let one_time = generate_one_time();
        Self { one_time_verifier: PasswordVerifier::new(&one_time), one_time, permanent }
    }
}

/// 8 characters from an unambiguous alphabet (~40 bits).
pub fn generate_one_time() -> String {
    use rand::Rng;
    const ALPHABET: &[u8] = b"abcdefghjkmnpqrstuvwxyz23456789";
    let mut rng = rand::rngs::OsRng;
    (0..8).map(|_| ALPHABET[rng.gen_range(0..ALPHABET.len())] as char).collect()
}

pub(crate) enum SessionInput {
    Relay(String),
    Closed(String),
    /// Viewer: the local WebRTC answer to send to the host.
    Answer(String),
    /// Close from this side.
    Close,
    /// Host: a chat message to send to the viewer.
    Chat(String),
}

pub(crate) struct Shared {
    pub signal: signaling::SignalHandle,
    pub events: mpsc::Sender<CoreEvent>,
    pub passwords: RwLock<Passwords>,
    #[cfg(feature = "host")]
    pub lockout: Mutex<host::Lockout>,
    pub host_name: String,
    /// Runtime the engine was started on: lets sync callers (UI threads) spawn work.
    rt: tokio::runtime::Handle,
    sessions: Mutex<HashMap<u64, mpsc::Sender<SessionInput>>>,
    pending: Mutex<VecDeque<(u32, oneshot::Sender<Result<u64, (String, u64)>>)>>,
}

impl Shared {
    pub fn my_id(&self) -> Option<u32> {
        match self.signal.status() {
            signaling::Status::Online { id, .. } => Some(id),
            _ => None,
        }
    }

    pub fn ice(&self) -> IceConfig {
        match self.signal.status() {
            signaling::Status::Online { ice, .. } => ice,
            _ => IceConfig::default(),
        }
    }

    pub fn register(&self, session: u64) -> mpsc::Receiver<SessionInput> {
        let (tx, rx) = mpsc::channel(64);
        self.sessions.lock().unwrap().insert(session, tx);
        rx
    }

    pub fn unregister(&self, session: u64) {
        self.sessions.lock().unwrap().remove(&session);
    }

    pub async fn relay(&self, session: u64, payload: String) {
        self.signal.send(ClientMsg::Relay { session, payload }).await;
    }

    pub async fn close(&self, session: u64) {
        self.signal.send(ClientMsg::Close { session }).await;
    }

    pub fn emit(&self, ev: CoreEvent) {
        let _ = self.events.try_send(ev);
    }
}

#[derive(Clone)]
pub struct Engine {
    shared: Arc<Shared>,
}

impl Engine {
    /// Start the engine. Must be called inside a Tokio runtime.
    pub fn start(
        server_url: String,
        key: DeviceKey,
        permanent: Option<PasswordVerifier>,
        host_name: String,
    ) -> (Self, mpsc::Receiver<CoreEvent>) {
        let (events_tx, events_rx) = mpsc::channel(256);
        let (signal, mut incoming) = signaling::spawn(server_url, Arc::new(key));
        let shared = Arc::new(Shared {
            signal: signal.clone(),
            events: events_tx,
            passwords: RwLock::new(Passwords::new(permanent)),
            #[cfg(feature = "host")]
            lockout: Mutex::new(host::Lockout::default()),
            host_name,
            rt: tokio::runtime::Handle::current(),
            sessions: Mutex::new(HashMap::new()),
            pending: Mutex::new(VecDeque::new()),
        });

        // Status changes -> UI.
        let s = shared.clone();
        let mut watch = signal.watch();
        tokio::spawn(async move {
            loop {
                let ev = match watch.borrow_and_update().clone() {
                    signaling::Status::Connecting => {
                        CoreEvent::Status { state: "connecting".into(), id: None, detail: None }
                    }
                    signaling::Status::Online { id, .. } => {
                        CoreEvent::Status { state: "online".into(), id: Some(id), detail: None }
                    }
                    signaling::Status::Offline { reason } => {
                        CoreEvent::Status { state: "offline".into(), id: None, detail: Some(reason) }
                    }
                };
                s.emit(ev);
                if watch.changed().await.is_err() {
                    return;
                }
            }
        });

        // Server messages -> sessions.
        let s = shared.clone();
        tokio::spawn(async move {
            while let Some(msg) = incoming.recv().await {
                debug!("route {msg:?}");
                match msg {
                    #[cfg(feature = "host")]
                    ServerMsg::Incoming { session, from } => {
                        let rx = s.register(session);
                        tokio::spawn(host::run(s.clone(), session, from, rx));
                    }
                    // A viewer-only build cannot be controlled.
                    #[cfg(not(feature = "host"))]
                    ServerMsg::Incoming { session, .. } => s.close(session).await,
                    ServerMsg::SessionOpened { session, target } => {
                        let mut pending = s.pending.lock().unwrap();
                        if let Some(pos) = pending.iter().position(|(t, _)| *t == target) {
                            let (_, reply) = pending.remove(pos).unwrap();
                            let _ = reply.send(Ok(session));
                        }
                    }
                    ServerMsg::Relay { session, payload } => {
                        let tx = s.sessions.lock().unwrap().get(&session).cloned();
                        if let Some(tx) = tx {
                            let _ = tx.send(SessionInput::Relay(payload)).await;
                        }
                    }
                    ServerMsg::SessionClosed { session, reason } => {
                        let tx = s.sessions.lock().unwrap().get(&session).cloned();
                        if let Some(tx) = tx {
                            let _ = tx.send(SessionInput::Closed(reason)).await;
                        }
                    }
                    ServerMsg::NoticesChanged => s.emit(CoreEvent::NoticesChanged),
                    ServerMsg::Presence { online } => s.emit(CoreEvent::Presence { online }),
                    ServerMsg::Error { code, message } => {
                        debug!("server error {code:?}: {message}");
                        // Errors answer the oldest pending connect, if any.
                        let reason = match code {
                            ErrorCode::PeerOffline => "offline",
                            ErrorCode::RateLimited => "rate_limited",
                            ErrorCode::BadRequest => "bad_request",
                            _ => "server_error",
                        };
                        if let Some((_, reply)) = s.pending.lock().unwrap().pop_front() {
                            let _ = reply.send(Err((reason.to_string(), 0)));
                        }
                    }
                    _ => {}
                }
            }
        });

        (Self { shared }, events_rx)
    }

    pub fn status(&self) -> signaling::Status {
        self.shared.signal.status()
    }

    pub fn one_time_password(&self) -> String {
        self.shared.passwords.read().unwrap().one_time.clone()
    }

    pub fn regenerate_one_time(&self) -> String {
        let mut p = self.shared.passwords.write().unwrap();
        p.one_time = generate_one_time();
        p.one_time_verifier = PasswordVerifier::new(&p.one_time);
        p.one_time.clone()
    }

    pub fn set_permanent(&self, verifier: Option<PasswordVerifier>) {
        self.shared.passwords.write().unwrap().permanent = verifier;
    }

    /// Ask which of `ids` are online; the answer arrives as
    /// [`CoreEvent::Presence`]. Returns false when the server cannot answer
    /// (offline, or a server older than presence).
    pub fn presence(&self, mut ids: Vec<u32>) -> bool {
        let supported = matches!(
            self.shared.signal.status(),
            signaling::Status::Online { features, .. }
                if features.iter().any(|f| f == rf_proto::signal::FEATURE_PRESENCE)
        );
        if !supported {
            return false;
        }
        ids.sort_unstable();
        ids.dedup();
        ids.truncate(rf_proto::signal::PRESENCE_MAX_IDS);
        let s = self.shared.clone();
        self.shared.rt.clone().spawn(async move {
            s.signal.send(ClientMsg::Presence { ids }).await;
        });
        true
    }

    /// Viewer: connect to `target` with `password`. Progress arrives as events.
    pub fn connect(&self, target: u32, password: String) {
        let s = self.shared.clone();
        self.shared.rt.clone().spawn(async move {
            let (tx, rx) = oneshot::channel();
            s.pending.lock().unwrap().push_back((target, tx));
            s.signal.send(ClientMsg::Connect { target }).await;
            let result = tokio::time::timeout(std::time::Duration::from_secs(15), rx).await;
            let session = match result {
                Ok(Ok(Ok(session))) => session,
                Ok(Ok(Err((reason, retry)))) => {
                    s.emit(CoreEvent::ViewerFailed { target, reason, retry_after_secs: retry });
                    return;
                }
                _ => {
                    s.pending.lock().unwrap().retain(|(t, _)| *t != target);
                    s.emit(CoreEvent::ViewerFailed {
                        target,
                        reason: "timeout".into(),
                        retry_after_secs: 0,
                    });
                    return;
                }
            };
            let rx = s.register(session);
            viewer::run(s, session, target, password, rx).await;
        });
    }

    /// Viewer: hand the local WebRTC answer to the session.
    pub async fn answer(&self, session: u64, sdp: String) {
        let tx = self.shared.sessions.lock().unwrap().get(&session).cloned();
        if let Some(tx) = tx {
            let _ = tx.send(SessionInput::Answer(sdp)).await;
        }
    }

    /// Host: send a chat message to the viewer of `session`.
    pub async fn host_chat(&self, session: u64, text: String) {
        let tx = self.shared.sessions.lock().unwrap().get(&session).cloned();
        if let Some(tx) = tx {
            let _ = tx.send(SessionInput::Chat(text)).await;
        }
    }

    /// Close any session (viewer or host side).
    pub async fn close(&self, session: u64) {
        let tx = self.shared.sessions.lock().unwrap().get(&session).cloned();
        if let Some(tx) = tx {
            let _ = tx.send(SessionInput::Close).await;
        }
    }
}

#[cfg(feature = "host")]
pub(crate) fn kind_is_unattended(kind: rf_proto::crypto::PasswordKind) -> bool {
    kind == rf_proto::crypto::PasswordKind::Permanent
}
