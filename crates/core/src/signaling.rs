//! Persistent connection to the rendezvous server, with automatic reconnect.

use futures_util::{SinkExt, StreamExt};
use rf_proto::{
    crypto::{unb64, DeviceKey},
    signal::{ClientMsg, IceConfig, ServerMsg},
    PROTOCOL_VERSION,
};
use std::{sync::Arc, time::Duration};
use tokio::sync::{mpsc, watch};
use tokio_tungstenite::tungstenite::Message;
use tracing::{debug, info, warn};

#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    Connecting,
    /// `features`: optional messages the server understands.
    Online { id: u32, ice: IceConfig, features: Vec<String> },
    /// Could not reach or authenticate with the server; `reason` is technical.
    Offline { reason: String },
}

#[derive(Clone)]
pub struct SignalHandle {
    tx: mpsc::Sender<ClientMsg>,
    status: watch::Receiver<Status>,
}

impl SignalHandle {
    pub async fn send(&self, msg: ClientMsg) {
        let _ = self.tx.send(msg).await;
    }

    pub fn status(&self) -> Status {
        self.status.borrow().clone()
    }

    pub fn watch(&self) -> watch::Receiver<Status> {
        self.status.clone()
    }
}

/// Start the signaling loop. Messages from the server (other than the
/// handshake) are delivered on the returned receiver.
pub fn spawn(url: String, key: Arc<DeviceKey>) -> (SignalHandle, mpsc::Receiver<ServerMsg>) {
    let (out_tx, mut out_rx) = mpsc::channel::<ClientMsg>(256);
    let (in_tx, in_rx) = mpsc::channel::<ServerMsg>(256);
    let (status_tx, status_rx) = watch::channel(Status::Connecting);

    tokio::spawn(async move {
        let mut backoff = Duration::from_secs(1);
        loop {
            let _ = status_tx.send(Status::Connecting);
            match run_once(&url, &key, &mut out_rx, &in_tx, &status_tx).await {
                Ok(()) => {
                    // Clean close (e.g. server restart): retry quickly.
                    backoff = Duration::from_secs(1);
                    let _ = status_tx.send(Status::Offline { reason: "disconnected".into() });
                }
                Err(e) => {
                    warn!("signaling: {e}");
                    let _ = status_tx.send(Status::Offline { reason: e });
                }
            }
            if in_tx.is_closed() {
                return;
            }
            tokio::time::sleep(backoff).await;
            backoff = (backoff * 2).min(Duration::from_secs(30));
        }
    });

    (SignalHandle { tx: out_tx, status: status_rx }, in_rx)
}

async fn run_once(
    url: &str,
    key: &DeviceKey,
    out_rx: &mut mpsc::Receiver<ClientMsg>,
    in_tx: &mpsc::Sender<ServerMsg>,
    status_tx: &watch::Sender<Status>,
) -> Result<(), String> {
    let (ws, _) = tokio::time::timeout(Duration::from_secs(10), tokio_tungstenite::connect_async(url))
        .await
        .map_err(|_| "connection timeout".to_string())?
        .map_err(|e| e.to_string())?;
    let (mut sink, mut stream) = ws.split();
    let to_text = |m: &ClientMsg| Message::Text(serde_json::to_string(m).unwrap().into());

    async fn next(
        stream: &mut (impl StreamExt<Item = Result<Message, tokio_tungstenite::tungstenite::Error>> + Unpin),
    ) -> Result<Option<ServerMsg>, String> {
        loop {
            match stream.next().await {
                None => return Ok(None),
                Some(Err(e)) => return Err(e.to_string()),
                // Skip messages this version does not know, so a newer
                // server can add some without dropping older clients.
                Some(Ok(Message::Text(t))) => match serde_json::from_str(t.as_str()) {
                    Ok(m) => return Ok(Some(m)),
                    Err(e) => debug!("ignoring server message: {e}"),
                },
                Some(Ok(Message::Close(_))) => return Ok(None),
                Some(Ok(_)) => continue,
            }
        }
    }

    sink.send(to_text(&ClientMsg::Hello {
        version: PROTOCOL_VERSION,
        pubkey: key.public_b64(),
        features: vec![rf_proto::signal::FEATURE_NOTICES.into()],
    }))
        .await
        .map_err(|e| e.to_string())?;
    let nonce = match next(&mut stream).await? {
        Some(ServerMsg::Challenge { nonce }) => unb64(&nonce).map_err(|e| e.to_string())?,
        Some(ServerMsg::Error { message, .. }) => return Err(message),
        other => return Err(format!("unexpected: {other:?}")),
    };
    let mut context = b"remoteferry-server-auth-v1".to_vec();
    context.extend_from_slice(&nonce);
    sink.send(to_text(&ClientMsg::Auth { signature: key.sign_b64(&context) }))
        .await
        .map_err(|e| e.to_string())?;
    match next(&mut stream).await? {
        Some(ServerMsg::Registered { id, ice, features }) => {
            info!("online as {}", rf_proto::format_id(id));
            let _ = status_tx.send(Status::Online { id, ice, features });
        }
        Some(ServerMsg::Error { message, .. }) => return Err(message),
        other => return Err(format!("unexpected: {other:?}")),
    }

    let mut ping = tokio::time::interval(Duration::from_secs(30));
    ping.tick().await;
    loop {
        tokio::select! {
            msg = next(&mut stream) => match msg? {
                None => return Ok(()),
                Some(ServerMsg::Pong) => {}
                Some(m) => {
                    debug!("server: {m:?}");
                    if in_tx.send(m).await.is_err() {
                        return Ok(());
                    }
                }
            },
            out = out_rx.recv() => match out {
                None => return Ok(()),
                Some(m) => sink.send(to_text(&m)).await.map_err(|e| e.to_string())?,
            },
            _ = ping.tick() => {
                sink.send(to_text(&ClientMsg::Ping)).await.map_err(|e| e.to_string())?;
            }
        }
    }
}
