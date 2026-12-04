//! Viewer side of a session: authenticate with the host, then hand the WebRTC
//! offer to the UI (which renders the stream) and relay its answer back.

use crate::{
    engine::{CoreEvent, SessionInput, Shared},
    wire::{open_secure, recv_hs, send_hs, send_secure},
};
use rf_proto::{
    crypto::{b64, random_bytes, unb64, Role, SecureChannel, ViewerPake},
    session::{DenyReason, Handshake, SecureMsg},
    PROTOCOL_VERSION,
};
use std::{sync::Arc, time::Duration};
use tokio::sync::mpsc;

pub(crate) async fn run(
    shared: Arc<Shared>,
    session: u64,
    target: u32,
    password: String,
    mut rx: mpsc::Receiver<SessionInput>,
) {
    let result = inner(&shared, session, target, password, &mut rx).await;
    shared.unregister(session);
    shared.close(session).await;
    match result {
        Ok(reason) => shared.emit(CoreEvent::ViewerClosed { session, reason }),
        Err((reason, retry_after_secs)) => shared.emit(CoreEvent::ViewerFailed {
            target,
            reason,
            retry_after_secs,
        }),
    }
}

fn denied(reason: DenyReason, retry: u64) -> (String, u64) {
    let code = match reason {
        DenyReason::WrongPassword => "wrong_password",
        DenyReason::TooManyAttempts => "too_many_attempts",
        DenyReason::Busy => "busy",
        DenyReason::Rejected => "rejected",
    };
    (code.to_string(), retry)
}

async fn inner(
    shared: &Arc<Shared>,
    session: u64,
    target: u32,
    password: String,
    rx: &mut mpsc::Receiver<SessionInput>,
) -> Result<String, (String, u64)> {
    let e = |r: String| (r, 0u64);
    send_hs(shared, session, &Handshake::Hello { version: PROTOCOL_VERSION }).await;

    let (salt_t, salt_p) = match recv_hs(rx, Duration::from_secs(15)).await.map_err(e)? {
        Handshake::Salts { temp, perm } => (
            unb64(&temp).map_err(|_| e("protocol_error".into()))?,
            unb64(&perm).map_err(|_| e("protocol_error".into()))?,
        ),
        Handshake::Denied { reason, retry_after_secs } => return Err(denied(reason, retry_after_secs)),
        _ => return Err(e("protocol_error".into())),
    };

    // Argon2 is deliberately slow: keep it off the async threads.
    let (pake, msgs) = tokio::task::spawn_blocking(move || ViewerPake::start(&password, target, &salt_t, &salt_p))
        .await
        .map_err(|_| e("internal".into()))?;
    send_hs(shared, session, &Handshake::ViewerPake { temp: b64(&msgs[0]), perm: b64(&msgs[1]) }).await;

    let (key, mac) = match recv_hs(rx, Duration::from_secs(30)).await.map_err(e)? {
        Handshake::HostPake { temp, perm, confirm_temp, confirm_perm } => {
            let dec = |s: &str| unb64(s).map_err(|_| e("protocol_error".into()));
            let (m0, m1, c0, c1) = (dec(&temp)?, dec(&perm)?, dec(&confirm_temp)?, dec(&confirm_perm)?);
            match pake.finish([&m0, &m1], [&c0, &c1]) {
                Ok((key, _kind, mac)) => (key, mac),
                Err(_) => {
                    // Let the host record the failure right away.
                    send_hs(shared, session, &Handshake::ViewerConfirm { mac: b64(&random_bytes::<32>()) }).await;
                    return Err(e("wrong_password".into()));
                }
            }
        }
        Handshake::Denied { reason, retry_after_secs } => return Err(denied(reason, retry_after_secs)),
        _ => return Err(e("protocol_error".into())),
    };
    send_hs(shared, session, &Handshake::ViewerConfirm { mac: b64(&mac) }).await;
    let mut channel = SecureChannel::new(key, Role::Viewer);

    // HostInfo then Offer.
    let mut host_name = String::new();
    let mut host_os = String::new();
    let offer = loop {
        let hs = recv_hs(rx, Duration::from_secs(30)).await.map_err(e)?;
        if let Handshake::Denied { reason, retry_after_secs } = hs {
            return Err(denied(reason, retry_after_secs));
        }
        match open_secure(&mut channel, hs).map_err(e)? {
            SecureMsg::HostInfo { name, os } => {
                host_name = name;
                host_os = os;
            }
            SecureMsg::Offer { sdp } => break sdp,
            SecureMsg::Bye => return Ok("closed_by_host".into()),
            SecureMsg::Answer { .. } => return Err(e("protocol_error".into())),
        }
    };
    shared.emit(CoreEvent::ViewerOffer { session, target, sdp: offer, host_name, host_os, ice: shared.ice() });

    // Wait for the UI's answer, then stay around until the session ends.
    loop {
        match rx.recv().await {
            None | Some(SessionInput::Close) => {
                send_secure(shared, session, &mut channel, &SecureMsg::Bye).await;
                return Ok("closed_by_viewer".into());
            }
            Some(SessionInput::Closed(r)) => return Ok(r),
            // The viewer's chat goes over the data channel, from the window.
            Some(SessionInput::Chat(_)) => {}
            Some(SessionInput::Answer(sdp)) => {
                send_secure(shared, session, &mut channel, &SecureMsg::Answer { sdp }).await;
            }
            Some(SessionInput::Relay(p)) => {
                if let Ok(hs) = serde_json::from_str::<Handshake>(&p) {
                    if let Ok(SecureMsg::Bye) = open_secure(&mut channel, hs) {
                        return Ok("closed_by_host".into());
                    }
                }
            }
        }
    }
}
