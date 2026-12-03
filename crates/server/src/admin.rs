//! Admin dashboard: a token-protected page at `/admin` and a small JSON API to
//! watch the server (devices, sessions, relay and host load) and to act on it
//! (close a session, disconnect or block a device).
//!
//! Disabled unless `RF_ADMIN_TOKEN` is set.

use crate::{client_ip, limits::RateLimiter, unix_now, App};
use axum::{
    extract::{ConnectInfo, Path, Query, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, VecDeque},
    net::{IpAddr, SocketAddr},
    sync::{atomic::Ordering, Arc, Mutex},
    time::Duration,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const PAGE: &str = include_str!("admin.html");
/// One sample a minute, kept for 24 hours.
const SAMPLE_EVERY: Duration = Duration::from_secs(60);
const HISTORY_LEN: usize = 24 * 60;
/// Wrong tokens allowed per IP in 15 minutes.
const MAX_FAILURES: usize = 10;

pub struct Admin {
    token: Option<String>,
    metrics_url: Option<String>,
    net_dev: Option<String>,
    db_path: String,
    pub limiter: RateLimiter<IpAddr>,
    history: Mutex<VecDeque<Sample>>,
}

#[derive(Clone, Copy)]
struct Sample {
    t: u64,
    online: usize,
    sessions: usize,
    net: Option<(u64, u64)>,
    turn: Option<(f64, f64)>,
}

fn env_opt(name: &str) -> Option<String> {
    std::env::var(name).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

impl Admin {
    pub fn from_env() -> Self {
        let token = env_opt("RF_ADMIN_TOKEN");
        if token.as_ref().is_some_and(|t| t.len() < 24) {
            tracing::warn!("RF_ADMIN_TOKEN is shorter than 24 characters: admin dashboard disabled");
        }
        Self {
            token: token.filter(|t| t.len() >= 24),
            metrics_url: env_opt("RF_TURN_METRICS_URL"),
            net_dev: env_opt("RF_HOST_NET_DEV"),
            db_path: std::env::var("RF_DB").unwrap_or_else(|_| "remoteferry.db".into()),
            limiter: RateLimiter::new(MAX_FAILURES, Duration::from_secs(15 * 60)),
            history: Mutex::new(VecDeque::with_capacity(HISTORY_LEN)),
        }
    }

    pub fn enabled(&self) -> bool {
        self.token.is_some()
    }
}

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/admin", get(page))
        .route("/admin/", get(page))
        .route("/admin/api/stats", get(stats))
        .route("/admin/api/devices", get(devices))
        .route("/admin/api/sessions/{sid}/close", post(close_session))
        .route("/admin/api/devices/{id}/disconnect", post(disconnect))
        .route("/admin/api/devices/{id}/block", post(block))
        .route("/admin/api/devices/{id}/unblock", post(unblock))
        .route("/admin/api/notices", get(list_notices).post(create_notice))
        .route("/admin/api/notices/{id}/delete", post(delete_notice))
}

/// Public, read-only list of active notices for the apps' notification bell.
/// Always available, even when the dashboard is disabled.
pub async fn public_notices(State(app): State<Arc<App>>) -> Response {
    let list = app.registry.notices(true, 20).unwrap_or_default();
    let mut r = Json(json!({ "notices": list })).into_response();
    let h = r.headers_mut();
    h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("public, max-age=60"));
    h.insert("x-content-type-options", HeaderValue::from_static("nosniff"));
    r
}

// ---- auth --------------------------------------------------------------------

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn no_store(mut r: Response) -> Response {
    let h = r.headers_mut();
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert("x-content-type-options", HeaderValue::from_static("nosniff"));
    h.insert("x-frame-options", HeaderValue::from_static("DENY"));
    h.insert("referrer-policy", HeaderValue::from_static("no-referrer"));
    r
}

/// Checks the bearer token; wrong tokens are rate limited per IP.
fn authorize(app: &App, headers: &HeaderMap, addr: SocketAddr) -> Result<(), Response> {
    let ip = client_ip(app, addr, headers);
    if app.admin.limiter.is_full(ip) {
        return Err(no_store((StatusCode::TOO_MANY_REQUESTS, "too many attempts").into_response()));
    }
    let given = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or("");
    let expected = app.admin.token.as_deref().unwrap_or("");
    if expected.is_empty() || !ct_eq(given.as_bytes(), expected.as_bytes()) {
        app.admin.limiter.check(ip);
        tracing::warn!("admin: rejected token from {ip}");
        return Err(no_store((StatusCode::UNAUTHORIZED, "unauthorized").into_response()));
    }
    Ok(())
}

async fn page() -> Response {
    let mut r = no_store(([(header::CONTENT_TYPE, "text/html; charset=utf-8")], PAGE).into_response());
    r.headers_mut().insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; connect-src 'self'; img-src data:; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
        ),
    );
    r
}

// ---- data sources --------------------------------------------------------------

/// Fetch `http://host:port/path` (coturn's metrics endpoint) without a client library.
async fn http_get(url: &str) -> Option<String> {
    let rest = url.strip_prefix("http://")?;
    let (hostport, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let fetch = async {
        let mut s = tokio::net::TcpStream::connect(hostport).await.ok()?;
        let req = format!("GET {path} HTTP/1.0\r\nHost: {hostport}\r\nConnection: close\r\n\r\n");
        s.write_all(req.as_bytes()).await.ok()?;
        let mut buf = Vec::new();
        s.take(8 * 1024 * 1024).read_to_end(&mut buf).await.ok()?;
        let text = String::from_utf8_lossy(&buf).into_owned();
        let status = text.lines().next()?;
        if !status.contains(" 200") {
            return None;
        }
        let body = text.find("\r\n\r\n")? + 4;
        Some(text[body..].to_string())
    };
    tokio::time::timeout(Duration::from_secs(2), fetch).await.ok().flatten()
}

#[derive(Default)]
struct Turn {
    /// Current relay allocations.
    allocations: f64,
    /// Packets processed by the relay since it started.
    packets: f64,
    /// Bytes relayed by finished relay sessions, all legs.
    finished_bytes: f64,
    /// Bytes relayed by finished relay sessions, per device.
    by_device: HashMap<u32, f64>,
}

/// Parses `key="value",...` from a Prometheus label set.
fn labels(s: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(eq) = rest.find('=') {
        let key = rest[..eq].trim().trim_start_matches(',').trim().to_string();
        let after = &rest[eq + 1..];
        let Some(after) = after.strip_prefix('"') else { break };
        let mut val = String::new();
        let mut end = None;
        let mut chars = after.char_indices();
        while let Some((i, c)) = chars.next() {
            match c {
                '\\' => {
                    if let Some((_, n)) = chars.next() {
                        val.push(n)
                    }
                }
                '"' => {
                    end = Some(i);
                    break;
                }
                _ => val.push(c),
            }
        }
        let Some(end) = end else { break };
        out.push((key, val));
        rest = &after[end + 1..];
    }
    out
}

fn parse_turn(text: &str) -> Turn {
    let mut t = Turn::default();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (name, lbl, rest) = match (line.find('{'), line.rfind('}')) {
            (Some(a), Some(b)) if b > a => (&line[..a], &line[a + 1..b], &line[b + 1..]),
            _ => match line.split_once(char::is_whitespace) {
                Some((n, r)) => (n, "", r),
                None => continue,
            },
        };
        let Some(v) = rest.split_whitespace().next().and_then(|v| v.parse::<f64>().ok()) else { continue };
        if !v.is_finite() {
            continue;
        }
        match name {
            "turn_total_allocations" => t.allocations += v,
            "turn_packet_processed" => t.packets += v,
            "turn_total_traffic_rcvb"
            | "turn_total_traffic_sentb"
            | "turn_total_traffic_peer_rcvb"
            | "turn_total_traffic_peer_sentb" => t.finished_bytes += v,
            "turn_traffic_rcvb" | "turn_traffic_sentb" | "turn_traffic_peer_rcvb" | "turn_traffic_peer_sentb" => {
                // TURN usernames are `expiry:device-id` (see `ice_for`).
                let id = labels(lbl)
                    .into_iter()
                    .find(|(k, _)| k.contains("user"))
                    .and_then(|(_, u)| u.rsplit(':').next().and_then(|x| x.parse::<u32>().ok()));
                if let Some(id) = id {
                    *t.by_device.entry(id).or_default() += v;
                }
            }
            _ => {}
        }
    }
    t
}

/// Received and sent bytes of the host's physical interfaces.
fn net_totals(text: &str) -> Option<(u64, u64)> {
    let mut found = false;
    let (mut rx, mut tx) = (0u64, 0u64);
    for line in text.lines().skip(2) {
        let Some((iface, data)) = line.split_once(':') else { continue };
        let iface = iface.trim();
        if iface == "lo" || ["docker", "br-", "veth", "virbr"].iter().any(|p| iface.starts_with(p)) {
            continue;
        }
        let f: Vec<u64> = data.split_whitespace().filter_map(|x| x.parse().ok()).collect();
        if f.len() >= 9 {
            rx += f[0];
            tx += f[8];
            found = true;
        }
    }
    found.then_some((rx, tx))
}

fn read(path: &str) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

fn kb_field(text: &str, key: &str) -> Option<u64> {
    text.lines()
        .find(|l| l.starts_with(key))
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|v| v.parse::<u64>().ok())
        .map(|kb| kb * 1024)
}

fn host_info(admin: &Admin) -> Value {
    let load: Option<Vec<f64>> =
        read("/proc/loadavg").map(|s| s.split_whitespace().take(3).filter_map(|x| x.parse().ok()).collect());
    let mem = read("/proc/meminfo");
    let status = read("/proc/self/status");
    let db: u64 = ["", "-wal"]
        .iter()
        .filter_map(|ext| std::fs::metadata(format!("{}{ext}", admin.db_path)).ok())
        .map(|m| m.len())
        .sum();
    let net = admin.net_dev.as_deref().and_then(read).and_then(|t| net_totals(&t));
    json!({
        "load": load,
        // Host CPUs (the load average is host-wide; the container may be limited to fewer).
        "cpus": read("/proc/cpuinfo")
            .map(|c| c.lines().filter(|l| l.starts_with("processor")).count())
            .filter(|n| *n > 0)
            .or_else(|| std::thread::available_parallelism().map(|n| n.get()).ok()),
        "mem_total": mem.as_deref().and_then(|m| kb_field(m, "MemTotal:")),
        "mem_available": mem.as_deref().and_then(|m| kb_field(m, "MemAvailable:")),
        "rss": status.as_deref().and_then(|s| kb_field(s, "VmRSS:")),
        "db_bytes": db,
        "net_rx": net.map(|n| n.0),
        "net_tx": net.map(|n| n.1),
    })
}

async fn turn_info(admin: &Admin) -> Option<Turn> {
    let url = admin.metrics_url.as_deref()?;
    http_get(url).await.map(|t| parse_turn(&t))
}

/// Records one sample a minute for the 24-hour charts.
pub async fn sampler(app: Arc<App>) {
    loop {
        let (online, sessions) = {
            let hub = app.hub.lock().await;
            (hub.online.len(), hub.sessions.len())
        };
        let net = app.admin.net_dev.as_deref().and_then(read).and_then(|t| net_totals(&t));
        let turn = turn_info(&app.admin).await.map(|t| (t.allocations, t.packets));
        {
            let mut h = app.admin.history.lock().unwrap();
            if h.len() == HISTORY_LEN {
                h.pop_front();
            }
            h.push_back(Sample { t: unix_now(), online, sessions, net, turn });
        }
        tokio::time::sleep(SAMPLE_EVERY).await;
    }
}

// ---- API -------------------------------------------------------------------------

async fn stats(State(app): State<Arc<App>>, ConnectInfo(addr): ConnectInfo<SocketAddr>, headers: HeaderMap) -> Response {
    if let Err(r) = authorize(&app, &headers, addr) {
        return r;
    }
    let turn = turn_info(&app.admin).await;
    let by_device = turn.as_ref().map(|t| &t.by_device);

    let (online_list, session_list) = {
        let hub = app.hub.lock().await;
        let mut sessions_per: HashMap<u32, usize> = HashMap::new();
        for s in hub.sessions.values() {
            *sessions_per.entry(s.viewer).or_default() += 1;
            *sessions_per.entry(s.host).or_default() += 1;
        }
        let mut online: Vec<Value> = hub
            .online
            .iter()
            .map(|(id, o)| {
                json!({
                    "id": id,
                    "ip": o.ip.to_string(),
                    "since": o.since,
                    "sessions": sessions_per.get(id).copied().unwrap_or(0),
                    "relay_bytes": by_device.and_then(|m| m.get(id)).copied(),
                })
            })
            .collect();
        online.sort_by_key(|v| std::cmp::Reverse((v["sessions"].as_u64(), v["since"].as_u64())));
        online.truncate(500);
        let mut sessions: Vec<Value> = hub
            .sessions
            .iter()
            .map(|(sid, s)| {
                json!({
                    "id": sid.to_string(),
                    "viewer": s.viewer,
                    "host": s.host,
                    "started": s.started,
                    "msgs": s.msgs,
                    "bytes": s.bytes,
                    "viewer_ip": hub.online.get(&s.viewer).map(|o| o.ip.to_string()),
                    "host_ip": hub.online.get(&s.host).map(|o| o.ip.to_string()),
                })
            })
            .collect();
        sessions.sort_by_key(|v| v["started"].as_u64());
        (online, sessions)
    };

    let counts = app.registry.counts().unwrap_or_default();
    let c = &app.counters;
    let history: Vec<Value> = app
        .admin
        .history
        .lock()
        .unwrap()
        .iter()
        .map(|s| {
            json!({
                "t": s.t, "online": s.online, "sessions": s.sessions,
                "net_rx": s.net.map(|n| n.0), "net_tx": s.net.map(|n| n.1),
                "turn_allocations": s.turn.map(|t| t.0), "turn_packets": s.turn.map(|t| t.1),
            })
        })
        .collect();
    let mut top_relay: Vec<(u32, f64)> = by_device.map(|m| m.iter().map(|(k, v)| (*k, *v)).collect()).unwrap_or_default();
    top_relay.sort_by(|a, b| b.1.total_cmp(&a.1));
    top_relay.truncate(10);

    no_store(
        Json(json!({
            "now": unix_now(),
            "uptime": app.started.elapsed().as_secs(),
            "version": env!("CARGO_PKG_VERSION"),
            "online": online_list.len(),
            "sessions": session_list.len(),
            "devices": {
                "registered": counts[0], "day": counts[1], "week": counts[2], "month": counts[3], "blocked": counts[4],
            },
            "counters": {
                "connections": c.connections.load(Ordering::Relaxed),
                "auth_failures": c.auth_failures.load(Ordering::Relaxed),
                "rate_limited": c.rate_limited.load(Ordering::Relaxed),
                "sessions_opened": c.sessions_opened.load(Ordering::Relaxed),
                "blocked_rejected": c.blocked_rejected.load(Ordering::Relaxed),
            },
            "host": host_info(&app.admin),
            "turn": turn.as_ref().map(|t| json!({
                "allocations": t.allocations,
                "packets": t.packets,
                "finished_bytes": t.finished_bytes,
                "top": top_relay.iter().map(|(id, b)| json!({"id": id, "bytes": b})).collect::<Vec<_>>(),
            })),
            "turn_configured": app.admin.metrics_url.is_some(),
            "online_list": online_list,
            "session_list": session_list,
            "history": history,
        }))
        .into_response(),
    )
}

#[derive(serde::Deserialize)]
struct DeviceQuery {
    q: Option<String>,
}

async fn devices(
    State(app): State<Arc<App>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Query(q): Query<DeviceQuery>,
) -> Response {
    if let Err(r) = authorize(&app, &headers, addr) {
        return r;
    }
    let prefix: String = q.q.unwrap_or_default().chars().filter(|c| c.is_ascii_digit()).take(9).collect();
    let rows = match app.registry.list((!prefix.is_empty()).then_some(prefix.as_str()), 200) {
        Ok(r) => r,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    };
    let hub = app.hub.lock().await;
    let list: Vec<Value> = rows
        .iter()
        .map(|d| {
            json!({
                "id": d.id, "created": d.created, "last_seen": d.last_seen,
                "blocked": d.blocked, "online": hub.online.contains_key(&d.id),
            })
        })
        .collect();
    no_store(Json(json!({ "devices": list })).into_response())
}

fn ok(done: bool) -> Response {
    let code = if done { StatusCode::OK } else { StatusCode::NOT_FOUND };
    no_store((code, Json(json!({ "ok": done }))).into_response())
}

async fn close_session(
    State(app): State<Arc<App>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path(sid): Path<String>,
) -> Response {
    if let Err(r) = authorize(&app, &headers, addr) {
        return r;
    }
    let Ok(sid) = sid.parse::<u64>() else { return ok(false) };
    let done = app.hub.lock().await.close_session(sid, "closed_by_admin");
    tracing::info!("admin: closed session {sid}: {done}");
    ok(done)
}

/// Drops the device's connection (it reconnects by itself unless blocked).
async fn kick(app: &App, id: u32) -> bool {
    let mut hub = app.hub.lock().await;
    let Some(o) = hub.online.get(&id) else { return false };
    o.kick.notify_one();
    hub.drop_device(id);
    true
}

async fn disconnect(
    State(app): State<Arc<App>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path(id): Path<u32>,
) -> Response {
    if let Err(r) = authorize(&app, &headers, addr) {
        return r;
    }
    let done = kick(&app, id).await;
    tracing::info!("admin: disconnected device {id}: {done}");
    ok(done)
}

#[derive(serde::Deserialize, Default)]
struct BlockBody {
    reason: Option<String>,
}

async fn block(
    State(app): State<Arc<App>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path(id): Path<u32>,
    body: Option<Json<BlockBody>>,
) -> Response {
    if let Err(r) = authorize(&app, &headers, addr) {
        return r;
    }
    let reason: String = body.and_then(|b| b.0.reason).unwrap_or_default().chars().take(200).collect();
    if let Err(e) = app.registry.block(id, &reason) {
        return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response();
    }
    kick(&app, id).await;
    tracing::info!("admin: blocked device {id}");
    ok(true)
}

async fn unblock(
    State(app): State<Arc<App>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path(id): Path<u32>,
) -> Response {
    if let Err(r) = authorize(&app, &headers, addr) {
        return r;
    }
    if let Err(e) = app.registry.unblock(id) {
        return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response();
    }
    tracing::info!("admin: unblocked device {id}");
    ok(true)
}

async fn list_notices(State(app): State<Arc<App>>, ConnectInfo(addr): ConnectInfo<SocketAddr>, headers: HeaderMap) -> Response {
    if let Err(r) = authorize(&app, &headers, addr) {
        return r;
    }
    match app.registry.notices(false, 200) {
        Ok(list) => no_store(Json(json!({ "notices": list, "now": unix_now() })).into_response()),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

#[derive(serde::Deserialize)]
struct NewNotice {
    level: String,
    title: String,
    body: String,
    #[serde(default)]
    title_en: String,
    #[serde(default)]
    body_en: String,
    /// Hide after this many days; 0 or missing = never.
    #[serde(default)]
    days: u32,
}

fn clip(s: &str, max: usize) -> String {
    s.trim().chars().take(max).collect()
}

async fn create_notice(
    State(app): State<Arc<App>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(n): Json<NewNotice>,
) -> Response {
    if let Err(r) = authorize(&app, &headers, addr) {
        return r;
    }
    if !["info", "warning", "critical"].contains(&n.level.as_str()) || n.title.trim().is_empty() {
        return no_store((StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": "invalid" }))).into_response());
    }
    let notice = crate::registry::Notice {
        id: 0,
        created: 0,
        expires: (n.days > 0).then(|| unix_now() as i64 + n.days.min(3650) as i64 * 86400),
        level: n.level,
        title: clip(&n.title, 120),
        body: clip(&n.body, 2000),
        title_en: clip(&n.title_en, 120),
        body_en: clip(&n.body_en, 2000),
    };
    match app.registry.add_notice(&notice) {
        Ok(id) => {
            let pushed = app.hub.lock().await.notices_changed();
            tracing::info!("admin: published notice {id}, pushed to {pushed} apps");
            no_store(Json(json!({ "ok": true, "id": id })).into_response())
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

async fn delete_notice(
    State(app): State<Arc<App>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Response {
    if let Err(r) = authorize(&app, &headers, addr) {
        return r;
    }
    let done = app.registry.delete_notice(id).unwrap_or(false);
    if done {
        app.hub.lock().await.notices_changed();
    }
    tracing::info!("admin: deleted notice {id}: {done}");
    ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_coturn_metrics() {
        let text = r#"
# HELP turn_total_allocations Current allocations
turn_total_allocations{type="UDP",proto="IPv4"} 3
turn_total_allocations{type="TCP",proto="IPv4"} 1
turn_packet_processed 120
turn_traffic_rcvb{realm="r",user="1796300000:482913057"} 1000
turn_traffic_sentb{realm="r",user="1796300000:482913057"} 500
turn_traffic_peer_sentb{realm="r",user="17:123456789"} 42
turn_total_traffic_rcvb 1500
"#;
        let t = parse_turn(text);
        assert_eq!(t.allocations, 4.0);
        assert_eq!(t.packets, 120.0);
        assert_eq!(t.finished_bytes, 1500.0);
        assert_eq!(t.by_device[&482913057], 1500.0);
        assert_eq!(t.by_device[&123456789], 42.0);
    }

    #[test]
    fn parses_net_dev() {
        let text = "Inter-|   Receive\n face |bytes    packets\n    lo: 100 1 0 0 0 0 0 0 100 1 0 0 0 0 0 0\n  eth0: 5000 10 0 0 0 0 0 0 7000 9 0 0 0 0 0 0\nbr-123: 9 1 0 0 0 0 0 0 9 1 0 0 0 0 0 0\n";
        assert_eq!(net_totals(text), Some((5000, 7000)));
    }

    #[test]
    fn constant_time_compare() {
        assert!(ct_eq(b"abc", b"abc"));
        assert!(!ct_eq(b"abc", b"abd"));
        assert!(!ct_eq(b"abc", b"abcd"));
    }
}
