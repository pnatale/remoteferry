//! End-to-end session check, with a Rust stand-in for the viewer's browser:
//! `cargo run -p rf-core --example session_test -- wss://connect.remoteferry.com/ws`
//! (against a local server: `RF_LISTEN=127.0.0.1:21119 cargo run -p rf-server`,
//! then `RF_TEST_PATTERN=1 RF_TEST_TONE=1 cargo run -p rf-core --example
//! session_test -- ws://127.0.0.1:21119/ws`)
//!
//! Runs a host and a viewer in this process, connects them, then checks the
//! host's capabilities, a folder listing, and a file sent each way.
use bytes::Bytes;
use rf_core::{CoreEvent, DeviceKey, Engine, PasswordVerifier};
use std::{sync::Arc, time::Duration};
use tokio::sync::mpsc;
use webrtc::{
    api::{media_engine::MediaEngine, APIBuilder},
    data_channel::{data_channel_message::DataChannelMessage, RTCDataChannel},
    peer_connection::{configuration::RTCConfiguration, sdp::session_description::RTCSessionDescription},
};

const PW: &str = "Session#Test2026";

async fn online(rx: &mut mpsc::Receiver<CoreEvent>) -> u32 {
    loop {
        if let Some(CoreEvent::Status { id: Some(id), .. }) = rx.recv().await {
            return id;
        }
    }
}

fn pipe(dc: &Arc<RTCDataChannel>) -> mpsc::UnboundedReceiver<DataChannelMessage> {
    let (tx, rx) = mpsc::unbounded_channel();
    dc.on_message(Box::new(move |m| {
        let _ = tx.send(m);
        Box::pin(async {})
    }));
    rx
}

async fn next_json(rx: &mut mpsc::UnboundedReceiver<DataChannelMessage>, t: &str) -> serde_json::Value {
    loop {
        let m = tokio::time::timeout(Duration::from_secs(20), rx.recv()).await.expect("timeout").expect("closed");
        if m.is_string {
            let v: serde_json::Value = serde_json::from_slice(&m.data).unwrap();
            if v["t"] == t {
                return v;
            }
        }
    }
}

fn check(name: &str, ok: bool) {
    println!("{} {name}", if ok { "PASS" } else { "FAIL" });
    if !ok {
        std::process::exit(1);
    }
}

#[tokio::main]
async fn main() {
    let url = std::env::args().nth(1).unwrap_or("wss://connect.remoteferry.com/ws".into());
    let (_host, mut hrx) = Engine::start(url.clone(), DeviceKey::generate(), Some(PasswordVerifier::new(PW)), "session-test".into());
    let (viewer, mut vrx) = Engine::start(url, DeviceKey::generate(), None, "session-test-viewer".into());
    let hid = online(&mut hrx).await;
    online(&mut vrx).await;
    let (host_ev_tx, mut host_ev) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        while let Some(e) = hrx.recv().await {
            let _ = host_ev_tx.send(e);
        }
    });

    viewer.connect(hid, PW.into());
    let (session, sdp) = loop {
        match tokio::time::timeout(Duration::from_secs(20), vrx.recv()).await.expect("no offer") {
            Some(CoreEvent::ViewerOffer { session, sdp, .. }) => break (session, sdp),
            Some(CoreEvent::ViewerFailed { reason, .. }) => panic!("connect failed: {reason}"),
            _ => continue,
        }
    };
    check("authenticated, got the host's offer", true);

    let mut media = MediaEngine::default();
    media.register_default_codecs().unwrap();
    let api = APIBuilder::new().with_media_engine(media).build();
    let pc = Arc::new(api.new_peer_connection(RTCConfiguration::default()).await.unwrap());
    // Count audio packets, video packets and keyframes that arrive.
    let audio_packets = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let ap = audio_packets.clone();
    let video_packets = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let keyframes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (vp, kfs) = (video_packets.clone(), keyframes.clone());
    pc.on_track(Box::new(move |track, _, _| {
        let ap = ap.clone();
        let (vp, kfs) = (vp.clone(), kfs.clone());
        if track.kind() == webrtc::rtp_transceiver::rtp_codec::RTPCodecType::Video {
            tokio::spawn(async move {
                while let Ok((pkt, _)) = track.read_rtp().await {
                    let p = &pkt.payload;
                    if p.is_empty() {
                        continue;
                    }
                    vp.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    // An SPS alone, an SPS first in a STAP-A, or the start
                    // of an IDR slice in FU-A packets.
                    let sps = match p[0] & 0x1f {
                        7 => true,
                        24 => p.len() > 3 && p[3] & 0x1f == 7,
                        _ => false,
                    };
                    if sps {
                        kfs.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    }
                }
            });
        } else if track.kind() == webrtc::rtp_transceiver::rtp_codec::RTPCodecType::Audio {
            tokio::spawn(async move {
                while let Ok((pkt, _)) = track.read_rtp().await {
                    if !pkt.payload.is_empty() {
                        ap.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    }
                }
            });
        }
        Box::pin(async {})
    }));
    let (ctl_tx, mut ctl_rx) = mpsc::unbounded_channel::<Arc<RTCDataChannel>>();
    pc.on_data_channel(Box::new(move |d| {
        let _ = ctl_tx.send(d);
        Box::pin(async {})
    }));
    pc.set_remote_description(RTCSessionDescription::offer(sdp).unwrap()).await.unwrap();
    let answer = pc.create_answer(None).await.unwrap();
    let mut gathered = pc.gathering_complete_promise().await;
    pc.set_local_description(answer).await.unwrap();
    let _ = tokio::time::timeout(Duration::from_secs(5), gathered.recv()).await;
    viewer.answer(session, pc.local_description().await.unwrap().sdp).await;

    let ctl = tokio::time::timeout(Duration::from_secs(20), ctl_rx.recv()).await.expect("no control channel").unwrap();
    let mut ctl_in = pipe(&ctl);
    let (open_tx, mut open_rx) = mpsc::unbounded_channel::<()>();
    ctl.on_open(Box::new(move || {
        let _ = open_tx.send(());
        Box::pin(async {})
    }));
    let _ = tokio::time::timeout(Duration::from_secs(10), open_rx.recv()).await;
    ctl.send_text(r#"{"t":"hello"}"#).await.unwrap();
    let caps = next_json(&mut ctl_in, "caps").await;
    check(&format!("caps {caps}"), caps["files"] == true && caps["clip"] == true && caps["text"] == true);

    // ---- files ----
    let files = pc.create_data_channel("files", None).await.unwrap();
    let mut fin = pipe(&files);
    let (fo_tx, mut fo_rx) = mpsc::unbounded_channel::<()>();
    files.on_open(Box::new(move || {
        let _ = fo_tx.send(());
        Box::pin(async {})
    }));
    tokio::time::timeout(Duration::from_secs(10), fo_rx.recv()).await.expect("files channel did not open");

    files.send_text(r#"{"t":"ls","path":""}"#).await.unwrap();
    let ls = next_json(&mut fin, "ls").await;
    check(&format!("ls home: {} entries, {} roots", ls["entries"].as_array().map_or(0, |a| a.len()), ls["roots"].as_array().map_or(0, |a| a.len())), ls["entries"].is_array());

    // Upload 300 KB.
    let data: Vec<u8> = (0..300_000u32).map(|i| (i * 7 + i / 13) as u8).collect();
    let name = format!("rf-session-test-{}.bin", std::process::id());
    files.send_text(serde_json::json!({ "t": "put", "id": 1, "name": name, "size": data.len() }).to_string()).await.unwrap();
    next_json(&mut fin, "put_ready").await;
    for c in data.chunks(16 * 1024) {
        files.send(&Bytes::copy_from_slice(c)).await.unwrap();
    }
    files.send_text(r#"{"t":"put_end","id":1}"#).await.unwrap();
    let ok = next_json(&mut fin, "put_ok").await;
    let saved = dirs::download_dir().unwrap().join(ok["name"].as_str().unwrap());
    let same = std::fs::read(&saved).map(|b| b == data).unwrap_or(false);
    let _ = std::fs::remove_file(&saved);
    check(&format!("upload saved as {} with the same bytes", saved.display()), same);
    let got_event = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            if let Some(CoreEvent::HostFileReceived { name, .. }) = host_ev.recv().await {
                return name;
            }
        }
    })
    .await;
    check("host app told about the received file", got_event.is_ok());

    // Download 2 MB back.
    let src = std::env::temp_dir().join(format!("rf-session-src-{}.bin", std::process::id()));
    let big: Vec<u8> = (0..2_000_000u32).map(|i| (i ^ (i >> 7)) as u8).collect();
    std::fs::write(&src, &big).unwrap();
    files.send_text(serde_json::json!({ "t": "get", "id": 2, "path": src }).to_string()).await.unwrap();
    let start = next_json(&mut fin, "get_start").await;
    let mut got = Vec::new();
    loop {
        let m = tokio::time::timeout(Duration::from_secs(20), fin.recv()).await.expect("timeout").unwrap();
        if m.is_string {
            let v: serde_json::Value = serde_json::from_slice(&m.data).unwrap();
            if v["t"] == "get_end" {
                break;
            }
        } else {
            got.extend_from_slice(&m.data);
        }
    }
    let _ = std::fs::remove_file(&src);
    check(&format!("download of {} bytes intact", start["size"]), got == big);

    // A name with folders in it must stay in Downloads.
    files.send_text(r#"{"t":"put","id":3,"name":"../../evil.txt","size":1}"#).await.unwrap();
    next_json(&mut fin, "put_ready").await;
    files.send(&Bytes::from_static(b"x")).await.unwrap();
    files.send_text(r#"{"t":"put_end","id":3}"#).await.unwrap();
    let ok = next_json(&mut fin, "put_ok").await;
    let p = dirs::download_dir().unwrap().join(ok["name"].as_str().unwrap());
    let inside = p.exists();
    let _ = std::fs::remove_file(&p);
    check(&format!("unsafe name saved as {:?} inside Downloads", ok["name"]), inside && ok["name"] == "evil.txt");

    // ---- privacy mode ----
    if caps["privacy"] == true {
        ctl.send_text(r#"{"t":"privacy","on":true}"#).await.unwrap();
        let r = next_json(&mut ctl_in, "privacy").await;
        check("privacy reply", r["on"] == true);
        let ev = tokio::time::timeout(std::time::Duration::from_secs(3), async {
            loop {
                if let Some(CoreEvent::HostPrivacy { on, .. }) = host_ev.recv().await {
                    return on;
                }
            }
        })
        .await;
        check("privacy event", ev == Ok(true));
        ctl.send_text(r#"{"t":"privacy","on":false}"#).await.unwrap();
        let r = next_json(&mut ctl_in, "privacy").await;
        check("privacy off", r["on"] == false);
    }

    // ---- audio (RF_TEST_TONE=1 makes the host send a tone) ----
    if caps["audio"] == true {
        ctl.send_text(r#"{"t":"audio","on":true}"#).await.unwrap();
        tokio::time::sleep(Duration::from_secs(2)).await;
        let n = audio_packets.load(std::sync::atomic::Ordering::Relaxed);
        check(&format!("audio: {n} Opus packets in 2 s"), n > 50);
        ctl.send_text(r#"{"t":"audio","on":false}"#).await.unwrap();
        tokio::time::sleep(Duration::from_millis(500)).await;
        let before = audio_packets.load(std::sync::atomic::Ordering::Relaxed);
        tokio::time::sleep(Duration::from_secs(1)).await;
        let after = audio_packets.load(std::sync::atomic::Ordering::Relaxed);
        check("audio stops when turned off", after - before < 5);
    }

    // ---- video (RF_TEST_PATTERN=1 streams a moving test image) ----
    let n = video_packets.load(std::sync::atomic::Ordering::Relaxed);
    check(&format!("video: {n} H.264 packets"), n > 50);
    check("video started with a keyframe", keyframes.load(std::sync::atomic::Ordering::Relaxed) > 0);
    let before = keyframes.load(std::sync::atomic::Ordering::Relaxed);
    ctl.send_text(r#"{"t":"kf"}"#).await.unwrap();
    tokio::time::sleep(Duration::from_secs(1)).await;
    check("keyframe on request", keyframes.load(std::sync::atomic::Ordering::Relaxed) > before);

    viewer.close(session).await;
    println!("all checks passed");
}
