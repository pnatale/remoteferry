//! File transfer during a session, on its own data channel ("files", opened
//! by the viewer) so big files never hold up input or the picture.
//!
//! Viewer → host: `put` {id, name, size}, the bytes as binary messages, then
//! `put_end`. The file lands in the host's Downloads folder.
//! Host → viewer: the viewer browses with `ls` {path} and asks for a file with
//! `get` {id, path}; the host answers `get_start`, binary messages, `get_end`.
//! One transfer per direction at a time; `cancel` {id} stops either.

use crate::engine::{CoreEvent, Shared};
use bytes::Bytes;
use serde::Deserialize;
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        Arc,
    },
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    sync::{mpsc, Notify},
};
use tracing::{debug, info, warn};
use webrtc::data_channel::{data_channel_message::DataChannelMessage, RTCDataChannel};

pub(crate) const LABEL: &str = "files";

/// Bytes per binary message (well under the 64 KiB message limit).
const CHUNK: usize = 16 * 1024;
/// Pause sending while this much is still queued.
const HIGH_WATER: usize = 1024 * 1024;
const LOW_WATER: usize = 256 * 1024;
/// Directory entries per `ls` message.
const LS_PAGE: usize = 200;
/// At most this many entries are listed.
const LS_MAX: usize = 5000;

#[derive(Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
enum Msg {
    Put { id: u32, name: String, size: u64 },
    PutEnd { id: u32 },
    Ls { path: String },
    Get { id: u32, path: String },
    Cancel { id: u32 },
}

struct Upload {
    id: u32,
    name: String,
    size: u64,
    written: u64,
    part: PathBuf,
    target: PathBuf,
    file: tokio::fs::File,
}

/// Take over a viewer's "files" channel. Call it from `on_data_channel`
/// itself: the handlers must be in place before the first message arrives.
pub(crate) fn attach(dc: Arc<RTCDataChannel>, shared: Arc<Shared>, session: u64) {
    let (tx, rx) = mpsc::channel::<DataChannelMessage>(64);
    dc.on_message(Box::new(move |m| {
        let tx = tx.clone();
        // Awaiting here slows the sender down when we cannot write fast enough.
        Box::pin(async move {
            let _ = tx.send(m).await;
        })
    }));
    let closed = Arc::new(Notify::new());
    let c = closed.clone();
    dc.on_close(Box::new(move || {
        let c = c.clone();
        Box::pin(async move { c.notify_one() })
    }));
    tokio::spawn(serve(dc, shared, session, rx, closed));
}

/// Serve one viewer's "files" channel until it closes.
async fn serve(
    dc: Arc<RTCDataChannel>,
    shared: Arc<Shared>,
    session: u64,
    mut rx: mpsc::Receiver<DataChannelMessage>,
    closed: Arc<Notify>,
) {
    let low = Arc::new(Notify::new());
    dc.set_buffered_amount_low_threshold(LOW_WATER).await;
    let l = low.clone();
    dc.on_buffered_amount_low(Box::new(move || {
        let l = l.clone();
        Box::pin(async move { l.notify_one() })
    }))
    .await;

    let mut upload: Option<Upload> = None;
    // Id of the download being sent (0 = none) and whether to stop it.
    let sending = Arc::new(AtomicU32::new(0));
    let stop = Arc::new(AtomicBool::new(false));

    loop {
        let m = tokio::select! {
            m = rx.recv() => m,
            _ = closed.notified() => None,
        };
        let Some(m) = m else { break };
        if !m.is_string {
            if let Some(u) = upload.as_mut() {
                if u.file.write_all(&m.data).await.is_err() {
                    let u = upload.take().unwrap();
                    fail_upload(&dc, u, "write_failed").await;
                } else {
                    u.written += m.data.len() as u64;
                    if u.written > u.size {
                        let u = upload.take().unwrap();
                        fail_upload(&dc, u, "protocol_error").await;
                    }
                }
            }
            continue;
        }
        let Ok(msg) = serde_json::from_slice::<Msg>(&m.data) else { continue };
        match msg {
            Msg::Put { id, name, size } => {
                if let Some(old) = upload.take() {
                    fail_upload(&dc, old, "cancelled").await;
                }
                match start_upload(id, &name, size).await {
                    Ok(u) => {
                        info!("receiving {} ({} bytes)", u.name, size);
                        upload = Some(u);
                        reply(&dc, serde_json::json!({ "t": "put_ready", "id": id })).await;
                    }
                    Err(code) => reply(&dc, serde_json::json!({ "t": "put_err", "id": id, "code": code })).await,
                }
            }
            Msg::PutEnd { id } => {
                let Some(u) = upload.take_if(|u| u.id == id) else { continue };
                if u.written != u.size {
                    fail_upload(&dc, u, "incomplete").await;
                    continue;
                }
                let Upload { mut file, part, target, name, .. } = u;
                let _ = file.flush().await;
                drop(file);
                let target = unique(&target);
                if tokio::fs::rename(&part, &target).await.is_err() {
                    let _ = tokio::fs::remove_file(&part).await;
                    reply(&dc, serde_json::json!({ "t": "put_err", "id": id, "code": "write_failed" })).await;
                    continue;
                }
                let saved = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or(name);
                info!("received {}", target.display());
                reply(&dc, serde_json::json!({ "t": "put_ok", "id": id, "name": saved })).await;
                shared.emit(CoreEvent::HostFileReceived { session, name: saved, path: target.to_string_lossy().into_owned() });
            }
            Msg::Ls { path } => list(&dc, &path).await,
            Msg::Get { id, path } => {
                if sending.load(Ordering::Relaxed) != 0 {
                    reply(&dc, serde_json::json!({ "t": "get_err", "id": id, "code": "busy" })).await;
                    continue;
                }
                sending.store(id, Ordering::Relaxed);
                stop.store(false, Ordering::Relaxed);
                let (dc, low, sending, stop) = (dc.clone(), low.clone(), sending.clone(), stop.clone());
                tokio::spawn(async move {
                    if let Err(code) = send_file(&dc, &low, &stop, id, Path::new(&path)).await {
                        reply(&dc, serde_json::json!({ "t": "get_err", "id": id, "code": code })).await;
                    }
                    sending.store(0, Ordering::Relaxed);
                });
            }
            Msg::Cancel { id } => {
                if let Some(u) = upload.take_if(|u| u.id == id) {
                    fail_upload(&dc, u, "cancelled").await;
                }
                if sending.load(Ordering::Relaxed) == id {
                    stop.store(true, Ordering::Relaxed);
                }
            }
        }
    }
    stop.store(true, Ordering::Relaxed);
    // The handlers hold the channel's sender: drop them so nothing stays alive.
    dc.on_message(Box::new(|_| Box::pin(async {})));
    if let Some(u) = upload.take() {
        let _ = tokio::fs::remove_file(&u.part).await;
    }
    debug!("files channel closed");
}

async fn reply(dc: &RTCDataChannel, v: serde_json::Value) {
    let _ = dc.send_text(v.to_string()).await;
}

async fn fail_upload(dc: &RTCDataChannel, u: Upload, code: &str) {
    warn!("upload of {} failed: {code}", u.name);
    drop(u.file);
    let _ = tokio::fs::remove_file(&u.part).await;
    reply(dc, serde_json::json!({ "t": "put_err", "id": u.id, "code": code })).await;
}

/// Where received files go: the Downloads folder (home if there is none).
fn downloads() -> Option<PathBuf> {
    dirs::download_dir().or_else(dirs::home_dir)
}

/// A plain file name: no folders, no control characters, not hidden.
pub fn safe_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let clean: String = base
        .chars()
        .map(|c| if c.is_control() || matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|') { '_' } else { c })
        .collect();
    let clean = clean.trim().trim_start_matches('.').trim();
    if clean.is_empty() { "file".into() } else { clean.chars().take(200).collect() }
}

/// `name.ext`, or `name (2).ext` ... when it already exists.
fn unique(path: &Path) -> PathBuf {
    if !path.exists() {
        return path.to_path_buf();
    }
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    for n in 2..10_000 {
        let p = path.with_file_name(format!("{stem} ({n}){ext}"));
        if !p.exists() {
            return p;
        }
    }
    path.to_path_buf()
}

async fn start_upload(id: u32, name: &str, size: u64) -> Result<Upload, &'static str> {
    let dir = downloads().ok_or("no_folder")?;
    let name = safe_name(name);
    let target = dir.join(&name);
    let part = dir.join(format!(".{name}.{id}.rfpart"));
    let file = tokio::fs::File::create(&part).await.map_err(|_| "write_failed")?;
    Ok(Upload { id, name, size, written: 0, part, target, file })
}

async fn list(dc: &RTCDataChannel, path: &str) {
    let dir = if path.is_empty() { dirs::home_dir().unwrap_or_else(|| PathBuf::from("/")) } else { PathBuf::from(path) };
    let mut rd = match tokio::fs::read_dir(&dir).await {
        Ok(rd) => rd,
        Err(e) => {
            let code = if e.kind() == std::io::ErrorKind::PermissionDenied { "denied" } else { "not_found" };
            reply(dc, serde_json::json!({ "t": "ls_err", "path": dir, "code": code })).await;
            return;
        }
    };
    let mut entries = Vec::new();
    while let Ok(Some(e)) = rd.next_entry().await {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let Ok(meta) = tokio::fs::metadata(e.path()).await else { continue };
        entries.push((meta.is_dir(), name, if meta.is_dir() { 0 } else { meta.len() }));
        if entries.len() >= LS_MAX {
            break;
        }
    }
    entries.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase())));
    let parent = dir.parent().map(|p| p.to_path_buf());
    let roots = roots();
    let pages: Vec<_> = entries.chunks(LS_PAGE).collect();
    let n = pages.len().max(1);
    for i in 0..n {
        let list: Vec<_> = pages
            .get(i)
            .map(|p| p.iter().map(|(d, name, s)| serde_json::json!({ "n": name, "d": d, "s": s })).collect())
            .unwrap_or_default();
        let mut v = serde_json::json!({ "t": "ls", "path": dir, "parent": parent, "sep": std::path::MAIN_SEPARATOR.to_string(), "entries": list, "more": i + 1 < n });
        if i == 0 {
            v["roots"] = roots.clone();
        }
        reply(dc, v).await;
    }
}

/// Quick starting points: home, Desktop, Documents, Downloads and, on
/// Windows, the drives.
fn roots() -> serde_json::Value {
    let mut out = Vec::new();
    for (key, dir) in [
        ("home", dirs::home_dir()),
        ("desktop", dirs::desktop_dir()),
        ("documents", dirs::document_dir()),
        ("downloads", dirs::download_dir()),
    ] {
        if let Some(d) = dir {
            out.push(serde_json::json!({ "k": key, "p": d }));
        }
    }
    #[cfg(windows)]
    for letter in b'A'..=b'Z' {
        let d = format!("{}:\\", letter as char);
        if Path::new(&d).exists() {
            out.push(serde_json::json!({ "k": "drive", "n": format!("{}:", letter as char), "p": d }));
        }
    }
    serde_json::Value::Array(out)
}

async fn send_file(dc: &RTCDataChannel, low: &Notify, stop: &AtomicBool, id: u32, path: &Path) -> Result<(), &'static str> {
    let meta = tokio::fs::metadata(path).await.map_err(|_| "not_found")?;
    if !meta.is_file() {
        return Err("not_a_file");
    }
    let mut file = tokio::fs::File::open(path).await.map_err(|_| "denied")?;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "file".into());
    info!("sending {} ({} bytes)", path.display(), meta.len());
    reply(dc, serde_json::json!({ "t": "get_start", "id": id, "name": name, "size": meta.len() })).await;
    let mut buf = vec![0u8; CHUNK];
    loop {
        if stop.load(Ordering::Relaxed) {
            return Err("cancelled");
        }
        let n = file.read(&mut buf).await.map_err(|_| "read_failed")?;
        if n == 0 {
            break;
        }
        while dc.buffered_amount().await > HIGH_WATER {
            // Woken when the queue drains; the timeout covers a missed wake-up.
            let _ = tokio::time::timeout(std::time::Duration::from_millis(200), low.notified()).await;
            if stop.load(Ordering::Relaxed) {
                return Err("cancelled");
            }
        }
        dc.send(&Bytes::copy_from_slice(&buf[..n])).await.map_err(|_| "closed")?;
    }
    reply(dc, serde_json::json!({ "t": "get_end", "id": id })).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_made_safe() {
        assert_eq!(safe_name("../../etc/passwd"), "passwd");
        assert_eq!(safe_name("C:\\Users\\x\\report.pdf"), "report.pdf");
        assert_eq!(safe_name(".bashrc"), "bashrc");
        assert_eq!(safe_name("a\u{0}b?.txt"), "a_b_.txt");
        assert_eq!(safe_name(""), "file");
        assert_eq!(safe_name(".."), "file");
    }
}
