//! End-to-end handshake check against a running server:
//! `cargo run -p rf-core --example handshake -- ws://127.0.0.1:21118/ws`
use rf_core::{CoreEvent, DeviceKey, Engine, PasswordVerifier};
use std::time::Duration;

async fn wait_online(rx: &mut tokio::sync::mpsc::Receiver<CoreEvent>) -> u32 {
    loop {
        if let Some(CoreEvent::Status { id: Some(id), .. }) = rx.recv().await {
            return id;
        }
    }
}

async fn attempt(viewer: &Engine, vrx: &mut tokio::sync::mpsc::Receiver<CoreEvent>, target: u32, pw: &str) -> String {
    viewer.connect(target, pw.to_string());
    loop {
        match tokio::time::timeout(Duration::from_secs(20), vrx.recv()).await {
            Ok(Some(CoreEvent::ViewerOffer { session, sdp, host_os, .. })) => {
                viewer.close(session).await;
                return format!("OK offer from {host_os}, sdp has video: {}", sdp.contains("m=video"));
            }
            Ok(Some(CoreEvent::ViewerFailed { reason, retry_after_secs, .. })) => {
                return format!("FAILED {reason} retry={retry_after_secs}")
            }
            Ok(Some(_)) => continue,
            _ => return "TIMEOUT".into(),
        }
    }
}

#[tokio::main]
async fn main() {
    let url = std::env::args().nth(1).unwrap_or("ws://127.0.0.1:21118/ws".into());
    let (host, mut hrx) = Engine::start(url.clone(), DeviceKey::generate(), Some(PasswordVerifier::new("Unattended#2026")), "test-host".into());
    let (viewer, mut vrx) = Engine::start(url, DeviceKey::generate(), None, "test-viewer".into());
    let hid = wait_online(&mut hrx).await;
    wait_online(&mut vrx).await;
    tokio::spawn(async move { while let Some(e) = hrx.recv().await { println!("  host event: {e:?}"); } });
    let otp = host.one_time_password();
    println!("one-time password : {}", attempt(&viewer, &mut vrx, hid, &otp).await);
    println!("permanent password: {}", attempt(&viewer, &mut vrx, hid, "Unattended#2026").await);
    for i in 1..=4 {
        println!("wrong password #{i}: {}", attempt(&viewer, &mut vrx, hid, "guess").await);
    }
    println!("offline target    : {}", attempt(&viewer, &mut vrx, 111111111, "x").await);
    tokio::time::sleep(Duration::from_millis(500)).await;
}
