//! RemoteFerry rendezvous server.
//!
//! * Assigns every device a permanent 9-digit ID bound to its Ed25519 key.
//! * Lets a viewer reach a host by ID and relays their (end-to-end encrypted)
//!   handshake messages. It never sees passwords, keys or screen content.
//! * Hands out short-lived TURN credentials for the media relay (coturn).
//!
//! Configuration (environment variables):
//!
//! | Variable             | Default                     |
//! |----------------------|-----------------------------|
//! | `RF_LISTEN`          | `0.0.0.0:21118`             |
//! | `RF_DB`              | `remoteferry.db`            |
//! | `RF_STUN_URLS`       | (none) comma separated      |
//! | `RF_TURN_URLS`       | (none) comma separated      |
//! | `RF_TURN_SECRET`     | (none) coturn `static-auth-secret` |
//! | `RF_TURN_TTL_SECS`   | `86400`                     |
//! | `RF_TRUST_PROXY`     | `0` – set `1` behind a reverse proxy to use `X-Forwarded-For` |
//! | `RF_ADMIN_TOKEN`     | (none) enables the admin dashboard at `/admin` (use 32+ random characters) |
//! | `RF_TURN_METRICS_URL`| (none) coturn Prometheus endpoint, e.g. `http://172.19.0.1:9641/metrics` |
//! | `RF_HOST_NET_DEV`    | (none) path of the host's `/proc/net/dev`, for the VPS bandwidth |

mod admin;
mod limits;
mod registry;

use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        ConnectInfo, State,
    },
    http::HeaderMap,
    response::IntoResponse,
    routing::get,
    Router,
};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use futures_util::{SinkExt, StreamExt};
use hmac::{Hmac, Mac};
use limits::RateLimiter;
use rand::Rng;
use registry::Registry;
use rf_proto::{
    crypto::{b64, random_bytes, verify_signature},
    signal::{ClientMsg, ErrorCode, IceConfig, IceServer, ServerMsg},
    PROTOCOL_VERSION,
};
use std::{
    collections::HashMap,
    net::{IpAddr, SocketAddr},
    sync::{atomic::AtomicU64, Arc},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::sync::{mpsc, Mutex, Notify};
use tracing::{info, warn};

const MAX_MESSAGE_BYTES: usize = 64 * 1024;
const MAX_SESSIONS_PER_DEVICE: usize = 8;
const AUTH_TIMEOUT: Duration = Duration::from_secs(10);
const IDLE_TIMEOUT: Duration = Duration::from_secs(90);
/// A device may ask who is online at most once in this time.
const PRESENCE_GAP: Duration = Duration::from_secs(10);

struct Config {
    stun_urls: Vec<String>,
    turn_urls: Vec<String>,
    turn_secret: Option<String>,
    turn_ttl: u64,
    trust_proxy: bool,
}

type Tx = mpsc::Sender<ServerMsg>;

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs()
}

struct Online {
    conn: u64,
    tx: Tx,
    ip: IpAddr,
    since: u64,
    /// Wakes the connection task to drop the device (admin action).
    kick: Arc<Notify>,
    /// The client understands `NoticesChanged`.
    wants_notices: bool,
}

struct Session {
    viewer: u32,
    host: u32,
    started: u64,
    /// Handshake messages and bytes relayed by this server.
    msgs: u64,
    bytes: u64,
}

/// Counters since the server started (shown on the admin dashboard).
#[derive(Default)]
struct Counters {
    connections: AtomicU64,
    auth_failures: AtomicU64,
    rate_limited: AtomicU64,
    sessions_opened: AtomicU64,
    blocked_rejected: AtomicU64,
}

fn bump(c: &AtomicU64) {
    c.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

#[derive(Default)]
struct Hub {
    online: HashMap<u32, Online>,
    sessions: HashMap<u64, Session>,
}

impl Hub {
    fn sessions_of(&self, id: u32) -> usize {
        self.sessions.values().filter(|s| s.viewer == id || s.host == id).count()
    }

    /// Tell every client that understands it to reload the notices.
    fn notices_changed(&self) -> usize {
        self.online
            .values()
            .filter(|o| o.wants_notices)
            .filter(|o| o.tx.try_send(ServerMsg::NoticesChanged).is_ok())
            .count()
    }

    fn send(&self, id: u32, msg: ServerMsg) {
        if let Some(o) = self.online.get(&id) {
            let _ = o.tx.try_send(msg);
        }
    }

    /// Remove every session of `id` and tell the other sides.
    fn drop_device(&mut self, id: u32) {
        let gone: Vec<u64> = self
            .sessions
            .iter()
            .filter(|(_, s)| s.viewer == id || s.host == id)
            .map(|(k, _)| *k)
            .collect();
        for sid in gone {
            if let Some(s) = self.sessions.remove(&sid) {
                let other = if s.viewer == id { s.host } else { s.viewer };
                self.send(other, ServerMsg::SessionClosed { session: sid, reason: "peer_disconnected".into() });
            }
        }
    }

    /// Close a session and tell both sides (admin action).
    fn close_session(&mut self, sid: u64, reason: &str) -> bool {
        let Some(s) = self.sessions.remove(&sid) else { return false };
        for id in [s.viewer, s.host] {
            self.send(id, ServerMsg::SessionClosed { session: sid, reason: reason.into() });
        }
        true
    }
}

struct App {
    cfg: Config,
    registry: Registry,
    hub: Mutex<Hub>,
    ip_limiter: RateLimiter<IpAddr>,
    connect_limiter: RateLimiter<u32>,
    target_limiter: RateLimiter<u32>,
    register_limiter: RateLimiter<IpAddr>,
    next_conn: AtomicU64,
    started: Instant,
    counters: Counters,
    admin: admin::Admin,
}

fn env_list(name: &str) -> Vec<String> {
    std::env::var(name)
        .unwrap_or_default()
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();

    let listen: SocketAddr = std::env::var("RF_LISTEN")
        .unwrap_or_else(|_| "0.0.0.0:21118".into())
        .parse()
        .expect("RF_LISTEN must be host:port");
    let db = std::env::var("RF_DB").unwrap_or_else(|_| "remoteferry.db".into());

    let cfg = Config {
        stun_urls: env_list("RF_STUN_URLS"),
        turn_urls: env_list("RF_TURN_URLS"),
        turn_secret: std::env::var("RF_TURN_SECRET").ok().filter(|s| !s.is_empty()),
        turn_ttl: std::env::var("RF_TURN_TTL_SECS").ok().and_then(|v| v.parse().ok()).unwrap_or(86400),
        trust_proxy: std::env::var("RF_TRUST_PROXY").map(|v| v == "1").unwrap_or(false),
    };
    if !cfg.turn_urls.is_empty() && cfg.turn_secret.is_none() {
        warn!("RF_TURN_URLS set without RF_TURN_SECRET: TURN will not be offered");
    }

    let app = Arc::new(App {
        cfg,
        registry: Registry::open(&db).expect("open database"),
        hub: Mutex::new(Hub::default()),
        // 30 WebSocket connections per minute per IP.
        ip_limiter: RateLimiter::new(30, Duration::from_secs(60)),
        // A viewer may try 20 connections per minute...
        connect_limiter: RateLimiter::new(20, Duration::from_secs(60)),
        // ...and a host may be targeted 30 times per minute overall.
        target_limiter: RateLimiter::new(30, Duration::from_secs(60)),
        // New devices (IDs) registered from one IP: 20 per hour, so the
        // registry cannot be flooded with throwaway keys.
        register_limiter: RateLimiter::new(20, Duration::from_secs(3600)),
        next_conn: 1.into(),
        started: Instant::now(),
        counters: Counters::default(),
        admin: admin::Admin::from_env(),
    });

    let cleaner = app.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(300)).await;
            cleaner.ip_limiter.cleanup();
            cleaner.connect_limiter.cleanup();
            cleaner.target_limiter.cleanup();
            cleaner.register_limiter.cleanup();
            cleaner.admin.limiter.cleanup();
        }
    });

    let mut router = Router::new()
        .route("/ws", get(ws_handler))
        .route("/health", get(|| async { "ok" }))
        .route("/api/notices", get(admin::public_notices));
    if app.admin.enabled() {
        tokio::spawn(admin::sampler(app.clone()));
        router = router.merge(admin::routes());
        info!("admin dashboard enabled at /admin");
    }
    let router = router.with_state(app);

    info!("RemoteFerry server listening on {listen} (WebSocket path /ws)");
    let listener = tokio::net::TcpListener::bind(listen).await.expect("bind");
    axum::serve(listener, router.into_make_service_with_connect_info::<SocketAddr>())
        .await
        .expect("server");
}

fn client_ip(app: &App, addr: SocketAddr, headers: &HeaderMap) -> IpAddr {
    if app.cfg.trust_proxy {
        if let Some(ip) = headers
            .get("x-forwarded-for")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(',').next())
            .and_then(|v| v.trim().parse().ok())
        {
            return ip;
        }
    }
    addr.ip()
}

async fn ws_handler(
    ws: WebSocketUpgrade,
    State(app): State<Arc<App>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> impl IntoResponse {
    let ip = client_ip(&app, addr, &headers);
    bump(&app.counters.connections);
    if !app.ip_limiter.check(ip) {
        bump(&app.counters.rate_limited);
        return (axum::http::StatusCode::TOO_MANY_REQUESTS, "rate limited").into_response();
    }
    ws.max_message_size(MAX_MESSAGE_BYTES)
        .on_upgrade(move |socket| async move {
            if let Err(e) = handle(socket, app, ip).await {
                tracing::debug!("connection from {ip} ended: {e}");
            }
        })
        .into_response()
}

fn ice_for(cfg: &Config, id: u32) -> IceConfig {
    let mut servers = Vec::new();
    if !cfg.stun_urls.is_empty() {
        servers.push(IceServer { urls: cfg.stun_urls.clone(), username: None, credential: None });
    }
    if let (false, Some(secret)) = (cfg.turn_urls.is_empty(), &cfg.turn_secret) {
        let expiry = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() + cfg.turn_ttl;
        let username = format!("{expiry}:{id}");
        let mut mac = <Hmac<sha1::Sha1> as Mac>::new_from_slice(secret.as_bytes()).expect("hmac");
        mac.update(username.as_bytes());
        let credential = B64.encode(mac.finalize().into_bytes());
        servers.push(IceServer { urls: cfg.turn_urls.clone(), username: Some(username), credential: Some(credential) });
    }
    IceConfig { servers }
}

fn err(code: ErrorCode, message: &str) -> ServerMsg {
    ServerMsg::Error { code, message: message.into() }
}

async fn recv_msg(ws: &mut futures_util::stream::SplitStream<WebSocket>) -> Result<Option<ClientMsg>, String> {
    loop {
        match ws.next().await {
            None => return Ok(None),
            Some(Err(e)) => return Err(e.to_string()),
            Some(Ok(Message::Text(t))) => {
                return serde_json::from_str(t.as_str()).map(Some).map_err(|e| format!("bad message: {e}"))
            }
            Some(Ok(Message::Close(_))) => return Ok(None),
            Some(Ok(_)) => continue, // ping/pong/binary ignored
        }
    }
}

async fn handle(socket: WebSocket, app: Arc<App>, ip: IpAddr) -> Result<(), String> {
    let (mut sink, mut stream) = socket.split();
    let send_now = |m: ServerMsg| Message::Text(serde_json::to_string(&m).unwrap().into());

    // ---- authentication: Hello -> Challenge -> Auth -> Registered ----------
    let hello = tokio::time::timeout(AUTH_TIMEOUT, recv_msg(&mut stream))
        .await
        .map_err(|_| "auth timeout")??;
    let Some(ClientMsg::Hello { version, pubkey, features }) = hello else {
        let _ = sink.send(send_now(err(ErrorCode::BadRequest, "expected hello"))).await;
        return Err("no hello".into());
    };
    if version != PROTOCOL_VERSION {
        let _ = sink.send(send_now(err(ErrorCode::VersionMismatch, "please update the app"))).await;
        return Err("version mismatch".into());
    }
    let nonce = random_bytes::<32>();
    sink.send(send_now(ServerMsg::Challenge { nonce: b64(&nonce) })).await.map_err(|e| e.to_string())?;
    let auth = tokio::time::timeout(AUTH_TIMEOUT, recv_msg(&mut stream))
        .await
        .map_err(|_| "auth timeout")??;
    let Some(ClientMsg::Auth { signature }) = auth else {
        return Err("no auth".into());
    };
    let mut context = b"remoteferry-server-auth-v1".to_vec();
    context.extend_from_slice(&nonce);
    let pk = match verify_signature(&pubkey, &context, &signature) {
        Ok(pk) => pk,
        Err(_) => {
            bump(&app.counters.auth_failures);
            let _ = sink.send(send_now(err(ErrorCode::AuthFailed, "bad signature"))).await;
            return Err("bad signature".into());
        }
    };
    if !app.registry.is_known(&pk) && !app.register_limiter.check(ip) {
        bump(&app.counters.rate_limited);
        let _ = sink.send(send_now(err(ErrorCode::RateLimited, "too many new devices from this address"))).await;
        return Err("registration rate limited".into());
    }
    let id = app.registry.id_for(&pk).map_err(|e| e.to_string())?;
    if app.registry.is_blocked(id) {
        bump(&app.counters.blocked_rejected);
        let _ = sink.send(send_now(err(ErrorCode::AuthFailed, "this device is blocked"))).await;
        return Err("blocked device".into());
    }
    let conn = app.next_conn.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let registered = ServerMsg::Registered {
        id,
        ice: ice_for(&app.cfg, id),
        features: vec![rf_proto::signal::FEATURE_PRESENCE.into()],
    };
    sink.send(send_now(registered))
        .await
        .map_err(|e| e.to_string())?;

    // ---- online -------------------------------------------------------------
    let (tx, mut rx) = mpsc::channel::<ServerMsg>(256);
    let kick = Arc::new(Notify::new());
    {
        let mut hub = app.hub.lock().await;
        let online = Online {
            conn,
            tx: tx.clone(),
            ip,
            since: unix_now(),
            kick: kick.clone(),
            wants_notices: features.iter().any(|f| f == rf_proto::signal::FEATURE_NOTICES),
        };
        if let Some(old) = hub.online.insert(id, online) {
            let _ = old.tx.try_send(err(ErrorCode::AuthFailed, "logged in elsewhere"));
            hub.drop_device(id);
        }
    }
    info!("device {} online from {ip}", rf_proto::format_id(id));

    let writer = tokio::spawn(async move {
        while let Some(m) = rx.recv().await {
            if sink.send(send_now(m)).await.is_err() {
                break;
            }
        }
    });

    let mut last_presence: Option<tokio::time::Instant> = None;
    let result = loop {
        let next = tokio::select! {
            r = tokio::time::timeout(IDLE_TIMEOUT, recv_msg(&mut stream)) => r,
            _ = kick.notified() => break Err("disconnected by admin".to_string()),
        };
        let msg = match next {
            Err(_) => break Err("idle timeout".to_string()),
            Ok(Err(e)) => break Err(e),
            Ok(Ok(None)) => break Ok(()),
            Ok(Ok(Some(m))) => m,
        };
        let mut hub = app.hub.lock().await;
        // A newer connection for the same device replaced us.
        if hub.online.get(&id).map(|o| o.conn) != Some(conn) {
            break Ok(());
        }
        match msg {
            ClientMsg::Ping => {
                let _ = tx.try_send(ServerMsg::Pong);
            }
            ClientMsg::Connect { target } => {
                if !app.connect_limiter.check(id) || !app.target_limiter.check(target) {
                    bump(&app.counters.rate_limited);
                    let _ = tx.try_send(err(ErrorCode::RateLimited, "too many attempts, wait a minute"));
                } else if target == id {
                    let _ = tx.try_send(err(ErrorCode::BadRequest, "cannot connect to yourself"));
                } else if !hub.online.contains_key(&target) {
                    let _ = tx.try_send(err(ErrorCode::PeerOffline, "the device is offline"));
                } else if hub.sessions_of(id) >= MAX_SESSIONS_PER_DEVICE
                    || hub.sessions_of(target) >= MAX_SESSIONS_PER_DEVICE
                {
                    let _ = tx.try_send(err(ErrorCode::RateLimited, "too many open sessions"));
                } else {
                    let session: u64 = rand::thread_rng().gen();
                    hub.sessions.insert(
                        session,
                        Session { viewer: id, host: target, started: unix_now(), msgs: 0, bytes: 0 },
                    );
                    bump(&app.counters.sessions_opened);
                    hub.send(target, ServerMsg::Incoming { session, from: id });
                    let _ = tx.try_send(ServerMsg::SessionOpened { session, target });
                }
            }
            ClientMsg::Relay { session, payload } => match hub.sessions.get_mut(&session) {
                Some(s) if s.viewer == id || s.host == id => {
                    let other = if s.viewer == id { s.host } else { s.viewer };
                    s.msgs += 1;
                    s.bytes += payload.len() as u64;
                    hub.send(other, ServerMsg::Relay { session, payload });
                }
                _ => {
                    let _ = tx.try_send(err(ErrorCode::UnknownSession, "unknown session"));
                }
            },
            ClientMsg::Close { session } => {
                if let Some(s) = hub.sessions.get(&session) {
                    if s.viewer == id || s.host == id {
                        let other = if s.viewer == id { s.host } else { s.viewer };
                        hub.sessions.remove(&session);
                        hub.send(other, ServerMsg::SessionClosed { session, reason: "closed".into() });
                    }
                }
            }
            ClientMsg::Presence { ids } => {
                // Rate limited and capped: it answers whether a device is
                // online, which the address book shows, and nothing more.
                let now = tokio::time::Instant::now();
                // Too soon: ignored without an error, which the client would
                // take as the answer to a pending connect.
                if !last_presence.is_some_and(|t| now.duration_since(t) < PRESENCE_GAP) {
                    last_presence = Some(now);
                    let online = ids
                        .into_iter()
                        .take(rf_proto::signal::PRESENCE_MAX_IDS)
                        .filter(|i| *i != id && hub.online.contains_key(i))
                        .collect();
                    let _ = tx.try_send(ServerMsg::Presence { online });
                }
            }
            ClientMsg::Hello { .. } | ClientMsg::Auth { .. } => {
                let _ = tx.try_send(err(ErrorCode::BadRequest, "already authenticated"));
            }
        }
    };

    {
        let mut hub = app.hub.lock().await;
        if hub.online.get(&id).map(|o| o.conn) == Some(conn) {
            hub.online.remove(&id);
            hub.drop_device(id);
        }
    }
    let _ = app.registry.touch(id);
    writer.abort();
    info!("device {} offline", rf_proto::format_id(id));
    result
}
