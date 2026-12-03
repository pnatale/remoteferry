//! Session handshake helpers shared by the host and viewer sides.

use crate::engine::{SessionInput, Shared};
use rf_proto::{
    crypto::SecureChannel,
    session::{Handshake, SecureMsg},
};
use std::time::Duration;
use tokio::sync::mpsc;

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
