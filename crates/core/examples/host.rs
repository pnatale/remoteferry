//! Headless host for testing: `cargo run -p rf-core --example host -- ws://127.0.0.1:21118/ws`
use rf_core::{DeviceKey, Engine, PasswordVerifier};

#[tokio::main]
async fn main() {
    tracing_subscriber_init();
    let url = std::env::args().nth(1).unwrap_or("ws://127.0.0.1:21118/ws".into());
    let pw = std::env::var("RF_TEST_PASSWORD").unwrap_or("TestPassword1".into());
    // RF_TEST_KEY=<file>: keep the same device (and ID) across restarts.
    let key = match std::env::var("RF_TEST_KEY") {
        Ok(path) => match std::fs::read(&path).ok().and_then(|b| DeviceKey::from_bytes(&b).ok()) {
            Some(k) => k,
            None => {
                let k = DeviceKey::generate();
                std::fs::write(&path, k.to_bytes()).expect("write RF_TEST_KEY");
                k
            }
        },
        Err(_) => DeviceKey::generate(),
    };
    let (engine, mut rx) = Engine::start(url, key, Some(PasswordVerifier::new(&pw)), "test-host".into());
    println!("permissions: {:?}", rf_core::permissions::check());
    println!("monitors: {:?}", rf_core::monitors::list());
    println!("one-time password: {}", engine.one_time_password());
    while let Some(ev) = rx.recv().await {
        println!("event: {ev:?}");
        // Answer chat messages, to try the chat from a viewer.
        if let rf_core::CoreEvent::HostChat { session, text } = &ev {
            engine.host_chat(*session, format!("Ricevuto: {text}")).await;
        }
    }
}

fn tracing_subscriber_init() {
    tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::from_default_env()).init();
}
