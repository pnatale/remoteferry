// Hide the console window on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod book;
mod settings;

use rf_core::{permissions, signaling::Status, CoreEvent, Engine, PasswordVerifier};
use serde::Serialize;
use book::{Book, BookStore};
use settings::Store;
use std::{
    collections::HashMap,
    sync::Mutex,
};
use tauri::{
    menu::{Menu, MenuItem},
    tray::TrayIconBuilder,
    AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder, WindowEvent,
};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_opener::OpenerExt;

#[derive(Clone, Serialize)]
struct HostSessionView {
    session: String,
    from: String,
    unattended: bool,
}

#[derive(Clone, Serialize)]
struct OfferView {
    target: String,
    sdp: String,
    host_name: String,
    host_os: String,
    ice: serde_json::Value,
}

struct AppState {
    engine: Engine,
    store: Mutex<Store>,
    book: Mutex<BookStore>,
    host_sessions: Mutex<Vec<HostSessionView>>,
    offers: Mutex<HashMap<String, OfferView>>,
    /// Viewer: files being received from a remote computer, by handle.
    downloads: Mutex<HashMap<u32, Download>>,
    /// Host: sessions that asked for privacy mode (black screens here).
    privacy: Mutex<std::collections::HashSet<String>>,
    /// Viewer: the password last used for each device, in memory only, so a
    /// viewer window can reconnect after the remote computer restarts.
    passwords: Mutex<HashMap<u32, String>>,
    /// Viewer: reconnects in progress, device -> the viewer window's session.
    reconnects: Mutex<HashMap<u32, String>>,
}

struct Download {
    file: std::fs::File,
    part: std::path::PathBuf,
    target: std::path::PathBuf,
}

#[derive(Serialize)]
struct StateView {
    first_run: bool,
    language: String,
    status: String,
    status_detail: Option<String>,
    id: Option<String>,
    one_time_password: String,
    unattended: bool,
    has_permanent_password: bool,
    autostart: bool,
    server_url: String,
    default_server_url: String,
    os: String,
    permissions: permissions::Permissions,
    host_sessions: Vec<HostSessionView>,
    version: String,
    /// Public notices of the connected server (shown in the bell).
    notices_url: Option<String>,
    /// Viewer windows open on this computer (sessions controlling another one).
    viewer_sessions: usize,
    /// False while the app sits in the tray / menu bar.
    main_visible: bool,
}

/// Passwords that are long enough but trivial to guess: only digits, or
/// fewer than 5 different characters (`aaaaaaaaaa`, `abababababab`).
fn is_weak_password(p: &str) -> bool {
    let distinct: std::collections::HashSet<char> = p.chars().collect();
    distinct.len() < 5 || p.chars().all(|c| c.is_ascii_digit())
}

/// `wss://host/ws` -> `https://host/api/notices`.
fn notices_url(server: &str) -> Option<String> {
    let (scheme, rest) = if let Some(r) = server.strip_prefix("wss://") {
        ("https", r)
    } else if let Some(r) = server.strip_prefix("ws://") {
        ("http", r)
    } else {
        return None;
    };
    let host = rest.split('/').next().filter(|h| !h.is_empty())?;
    Some(format!("{scheme}://{host}/api/notices"))
}

// ---------------------------------------------------------------- commands --

#[tauri::command]
fn get_state(app: AppHandle, state: State<AppState>) -> StateView {
    let store = state.store.lock().unwrap();
    let (status, id, detail) = match state.engine.status() {
        Status::Connecting => ("connecting", None, None),
        Status::Online { id, .. } => ("online", Some(rf_core::format_id(id)), None),
        Status::Offline { reason } => ("offline", None, Some(reason)),
    };
    StateView {
        first_run: store.data.language.is_none(),
        language: store.data.language.clone().unwrap_or_else(|| "en".into()),
        status: status.into(),
        status_detail: detail,
        id,
        one_time_password: state.engine.one_time_password(),
        unattended: store.data.unattended,
        has_permanent_password: store.data.permanent_verifier.is_some(),
        autostart: app.autolaunch().is_enabled().unwrap_or(false),
        server_url: store.data.server_url.clone().unwrap_or_default(),
        default_server_url: settings::DEFAULT_SERVER.into(),
        os: std::env::consts::OS.into(),
        permissions: permissions::check(),
        host_sessions: state.host_sessions.lock().unwrap().clone(),
        version: env!("CARGO_PKG_VERSION").into(),
        notices_url: notices_url(&store.server_url()),
        viewer_sessions: app.webview_windows().keys().filter(|l| l.starts_with("viewer-")).count(),
        main_visible: app.get_webview_window("main").and_then(|w| w.is_visible().ok()).unwrap_or(false),
    }
}

// ---- address book ----

fn normalize_id(id: &str) -> Result<String, String> {
    rf_core::parse_id(id).map(rf_core::format_id).ok_or_else(|| "invalid_id".into())
}

#[tauri::command]
fn get_book(state: State<AppState>) -> Book {
    state.book.lock().unwrap().data.clone()
}

#[tauri::command]
fn save_contact(app: AppHandle, state: State<AppState>, id: String, name: String, note: Option<String>) -> Result<(), String> {
    let id = normalize_id(&id)?;
    state.book.lock().unwrap().save_contact(&id, &name, note.as_deref().unwrap_or(""));
    let _ = app.emit("book", ());
    Ok(())
}

#[tauri::command]
fn delete_contact(app: AppHandle, state: State<AppState>, id: String) {
    state.book.lock().unwrap().delete_contact(&id);
    let _ = app.emit("book", ());
}

#[tauri::command]
fn forget_recent(app: AppHandle, state: State<AppState>, id: Option<String>) {
    let mut book = state.book.lock().unwrap();
    match id {
        Some(id) => book.forget_recent(&id),
        None => book.clear_recent(),
    }
    drop(book);
    let _ = app.emit("book", ());
}

/// Opens a RemoteFerry web page (downloads, release notes) in the browser.
#[tauri::command]
fn open_external(app: AppHandle, url: String) -> Result<(), String> {
    const ALLOWED: [&str; 2] = ["https://github.com/pnatale/remoteferry/", "https://remoteferry.com/"];
    if !ALLOWED.iter().any(|p| url.starts_with(p)) {
        return Err("url_not_allowed".into());
    }
    app.opener().open_url(url, None::<&str>).map_err(|e| e.to_string())
}

#[tauri::command]
fn set_language(state: State<AppState>, language: String) -> Result<(), String> {
    if !["en", "it"].contains(&language.as_str()) {
        return Err("unsupported language".into());
    }
    let mut store = state.store.lock().unwrap();
    store.data.language = Some(language);
    store.save();
    Ok(())
}

/// Ask the server which of these IDs are online; the answer arrives as the
/// core event `presence`. False when the server cannot tell.
#[tauri::command]
fn presence(state: State<AppState>, ids: Vec<String>) -> bool {
    let ids: Vec<u32> = ids.iter().filter_map(|i| rf_core::parse_id(i)).collect();
    !ids.is_empty() && state.engine.presence(ids)
}

#[tauri::command]
fn regenerate_password(state: State<AppState>) -> String {
    state.engine.regenerate_one_time()
}

/// Enable/disable unattended access. A new password is optional when one is
/// already set.
#[tauri::command]
async fn set_unattended(
    app: AppHandle,
    state: State<'_, AppState>,
    enabled: bool,
    password: Option<String>,
) -> Result<(), String> {
    let verifier = match password.filter(|p| !p.is_empty()) {
        Some(p) => {
            if p.chars().count() < 10 {
                return Err("password_too_short".into());
            }
            if is_weak_password(&p) {
                return Err("password_too_weak".into());
            }
            // Argon2 is slow on purpose: run it off the UI thread.
            Some(tauri::async_runtime::spawn_blocking(move || PasswordVerifier::new(&p)).await.map_err(|e| e.to_string())?)
        }
        None => None,
    };
    let permanent = {
        let mut store = state.store.lock().unwrap();
        if let Some(v) = verifier {
            store.data.permanent_verifier = Some(v.to_b64());
        }
        if enabled && store.data.permanent_verifier.is_none() {
            return Err("password_required".into());
        }
        store.data.unattended = enabled;
        store.save();
        store.permanent()
    };
    state.engine.set_permanent(permanent);
    // Unattended access only makes sense if the app runs after a reboot.
    if enabled {
        let _ = app.autolaunch().enable();
    }
    Ok(())
}

#[tauri::command]
fn set_autostart(app: AppHandle, enabled: bool) -> Result<(), String> {
    let al = app.autolaunch();
    if enabled { al.enable() } else { al.disable() }.map_err(|e| e.to_string())
}

#[tauri::command]
fn set_server(app: AppHandle, state: State<AppState>, url: String) -> Result<(), String> {
    let url = url.trim().to_string();
    if !url.is_empty() && !(url.starts_with("wss://") || url.starts_with("ws://")) {
        return Err("invalid_server".into());
    }
    {
        let mut store = state.store.lock().unwrap();
        store.data.server_url = if url.is_empty() { None } else { Some(url) };
        store.save();
    }
    app.restart();
}

#[tauri::command]
fn connect(state: State<AppState>, id: String, password: String) -> Result<(), String> {
    let target = rf_core::parse_id(&id).ok_or("invalid_id")?;
    if password.is_empty() {
        return Err("password_required".into());
    }
    state.passwords.lock().unwrap().insert(target, password.clone());
    state.engine.connect(target, password);
    Ok(())
}

/// Viewer window: connect again to the same device with the same password.
/// The answer comes as a `viewer_reconnect` event for `session`.
#[tauri::command]
fn viewer_reconnect(state: State<AppState>, session: String, id: String) -> Result<(), String> {
    let target = rf_core::parse_id(&id).ok_or("invalid_id")?;
    let password = state.passwords.lock().unwrap().get(&target).cloned().ok_or("no_password")?;
    state.reconnects.lock().unwrap().insert(target, session);
    state.engine.connect(target, password);
    Ok(())
}

#[tauri::command]
fn viewer_offer(state: State<AppState>, session: String) -> Option<OfferView> {
    state.offers.lock().unwrap().remove(&session)
}

#[tauri::command]
async fn viewer_answer(state: State<'_, AppState>, session: String, sdp: String) -> Result<(), String> {
    let s: u64 = session.parse().map_err(|_| "bad session")?;
    state.engine.answer(s, sdp).await;
    Ok(())
}

#[tauri::command]
async fn close_session(state: State<'_, AppState>, session: String) -> Result<(), String> {
    let s: u64 = session.parse().map_err(|_| "bad session")?;
    state.engine.close(s).await;
    Ok(())
}

/// Host: chat message to the person controlling this computer.
#[tauri::command]
async fn host_chat(state: State<'_, AppState>, session: String, text: String) -> Result<(), String> {
    let s: u64 = session.parse().map_err(|_| "bad session")?;
    if text.trim().is_empty() {
        return Ok(());
    }
    state.engine.host_chat(s, text).await;
    Ok(())
}

/// Viewer: this computer's clipboard text, for clipboard sync.
#[tauri::command]
fn clipboard_read() -> Option<String> {
    arboard::Clipboard::new().ok()?.get_text().ok()
}

/// Viewer: text copied on the remote computer.
#[tauri::command]
fn clipboard_write(text: String) {
    if let Ok(mut c) = arboard::Clipboard::new() {
        let _ = c.set_text(text);
    }
}

// ---- viewer: files received from the remote computer ----

/// `name.ext`, or `name (2).ext` ... when it already exists.
fn unique_path(path: std::path::PathBuf) -> std::path::PathBuf {
    if !path.exists() {
        return path;
    }
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    (2..10_000)
        .map(|n| path.with_file_name(format!("{stem} ({n}){ext}")))
        .find(|p| !p.exists())
        .unwrap_or(path)
}

/// Start saving a file into Downloads; returns a handle for `dl_chunk`.
#[tauri::command]
fn dl_begin(app: AppHandle, state: State<AppState>, name: String) -> Result<u32, String> {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
    let dir = app.path().download_dir().or_else(|_| app.path().home_dir()).map_err(|e| e.to_string())?;
    let name = rf_core::safe_file_name(&name);
    let handle = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let part = dir.join(format!(".{name}.{handle}.rfpart"));
    let file = std::fs::File::create(&part).map_err(|e| e.to_string())?;
    state.downloads.lock().unwrap().insert(handle, Download { file, part, target: dir.join(name) });
    Ok(handle)
}

/// Raw bytes of a download; the handle travels in the `x-dl` header.
#[tauri::command]
fn dl_chunk(state: State<AppState>, request: tauri::ipc::Request<'_>) -> Result<(), String> {
    use std::io::Write;
    let tauri::ipc::InvokeBody::Raw(data) = request.body() else { return Err("expected bytes".into()) };
    let handle: u32 = request
        .headers()
        .get("x-dl")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse().ok())
        .ok_or("missing handle")?;
    let mut downloads = state.downloads.lock().unwrap();
    let d = downloads.get_mut(&handle).ok_or("unknown handle")?;
    d.file.write_all(data).map_err(|e| e.to_string())
}

/// Finish a download: returns where the file was saved.
#[tauri::command]
fn dl_end(state: State<AppState>, handle: u32) -> Result<String, String> {
    let d = state.downloads.lock().unwrap().remove(&handle).ok_or("unknown handle")?;
    drop(d.file);
    let target = unique_path(d.target);
    std::fs::rename(&d.part, &target).map_err(|e| e.to_string())?;
    Ok(target.to_string_lossy().into_owned())
}

#[tauri::command]
fn dl_abort(state: State<AppState>, handle: u32) {
    if let Some(d) = state.downloads.lock().unwrap().remove(&handle) {
        drop(d.file);
        let _ = std::fs::remove_file(d.part);
    }
}

/// Show a file in Finder / Explorer.
#[tauri::command]
fn reveal_file(app: AppHandle, path: String) -> Result<(), String> {
    app.opener().reveal_item_in_dir(path).map_err(|e| e.to_string())
}

/// A system notification, for news the user should see while the app is in
/// the tray (a new version).
#[tauri::command]
fn notify(app: AppHandle, title: String, body: String) -> Result<(), String> {
    app.notification().builder().title(title).body(body).show().map_err(|e| e.to_string())
}

#[tauri::command]
fn request_permissions() {
    permissions::request();
}

#[tauri::command]
fn quit(app: AppHandle) {
    app.exit(0);
}

// ------------------------------------------------------------------ events --

fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

/// Privacy mode: a black window over every screen. It ignores the mouse, so
/// the remote clicks reach the windows below, and it is left out of the
/// capture (our own windows on macOS, display affinity on Windows), so the
/// viewer still sees the real screen.
fn set_privacy(app: &AppHandle, on: bool) {
    let existing: Vec<_> = app.webview_windows().into_iter().filter(|(l, _)| l.starts_with("privacy-")).collect();
    if !on {
        for (_, w) in existing {
            let _ = w.destroy();
        }
        return;
    }
    if !existing.is_empty() {
        return;
    }
    let lang = app.state::<AppState>().store.lock().unwrap().data.language.clone().unwrap_or_else(|| "en".into());
    for (i, m) in app.available_monitors().unwrap_or_default().iter().enumerate() {
        let scale = m.scale_factor();
        let pos = m.position().to_logical::<f64>(scale);
        let size = m.size().to_logical::<f64>(scale);
        let url = WebviewUrl::App(format!("privacy.html?lang={lang}").into());
        match WebviewWindowBuilder::new(app, format!("privacy-{i}"), url)
            .title("RemoteFerry")
            .decorations(false)
            .resizable(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .content_protected(true)
            .focused(false)
            .shadow(false)
            .visible_on_all_workspaces(true)
            .position(pos.x, pos.y)
            .inner_size(size.width, size.height)
            .build()
        {
            Ok(w) => {
                let _ = w.set_ignore_cursor_events(true);
                #[cfg(target_os = "macos")]
                {
                    // Above the menu bar and the Dock too.
                    let label = format!("privacy-{i}");
                    let handle = app.clone();
                    let _ = app.run_on_main_thread(move || {
                        if let Some(Ok(ns)) = handle.get_webview_window(&label).map(|w| w.ns_window()) {
                            let ns = ns as *mut objc2::runtime::AnyObject;
                            // NSScreenSaverWindowLevel
                            unsafe {
                                let _: () = objc2::msg_send![&*ns, setLevel: 1000isize];
                            }
                        }
                    });
                }
            }
            Err(e) => tracing::warn!("privacy window: {e}"),
        }
    }
}

fn open_viewer(app: &AppHandle, session: &str, title: &str) {
    let label = format!("viewer-{session}");
    let url = WebviewUrl::App(format!("viewer.html?session={session}").into());
    // macOS: a second session opens as a tab of the viewer window already
    // open (the tab can be dragged out to its own window).
    #[cfg(target_os = "macos")]
    let other = app
        .webview_windows()
        .into_iter()
        .filter(|(l, _)| l.starts_with("viewer-") && *l != label)
        .map(|(_, w)| w)
        .find(|w| w.is_visible().unwrap_or(false));
    let builder = WebviewWindowBuilder::new(app, &label, url)
        .title(title)
        .inner_size(1280.0, 800.0)
        // Files dropped on the window go to the page (file transfer), not to Tauri.
        .disable_drag_drop_handler()
        .min_inner_size(640.0, 400.0);
    #[cfg(target_os = "macos")]
    let builder = builder.tabbing_identifier("remoteferry-viewer").visible(other.is_none());
    match builder.build() {
        Ok(_w) => {
            #[cfg(target_os = "macos")]
            if let Some(other) = other {
                let w = _w.clone();
                let _ = app.run_on_main_thread(move || {
                    if let (Ok(host), Ok(tab)) = (other.ns_window(), w.ns_window()) {
                        let (host, tab) = (host as *mut objc2::runtime::AnyObject, tab as *mut objc2::runtime::AnyObject);
                        // SAFETY: both are live NSWindows owned by Tauri, on the main thread.
                        unsafe {
                            // NSWindowAbove = 1
                            let _: () = objc2::msg_send![&*host, addTabbedWindow: &*tab, ordered: 1isize];
                        }
                    }
                    let _ = w.show();
                    let _ = w.set_focus();
                });
            }
        }
        Err(e) => tracing::warn!("cannot open viewer window: {e}"),
    }
}

fn handle_event(app: &AppHandle, ev: CoreEvent) {
    let state = app.state::<AppState>();
    match &ev {
        CoreEvent::HostSessionStarted { session, from, unattended } => {
            state.host_sessions.lock().unwrap().push(HostSessionView {
                session: session.to_string(),
                from: rf_core::format_id(*from),
                unattended: *unattended,
            });
            // Someone in front of the screen must see that they are being controlled.
            if !*unattended {
                show_main(app);
            }
        }
        // A message from the person controlling this computer: make sure it is seen.
        CoreEvent::HostChat { .. } => show_main(app),
        CoreEvent::HostSessionEnded { session, .. } => {
            let s = session.to_string();
            state.host_sessions.lock().unwrap().retain(|h| h.session != s);
            let mut privacy = state.privacy.lock().unwrap();
            if privacy.remove(&s) && privacy.is_empty() {
                set_privacy(app, false);
            }
        }
        CoreEvent::HostPrivacy { session, on } => {
            let mut privacy = state.privacy.lock().unwrap();
            if *on {
                privacy.insert(session.to_string());
            } else {
                privacy.remove(&session.to_string());
            }
            set_privacy(app, !privacy.is_empty());
        }
        CoreEvent::ViewerOffer { session, target, sdp, host_name, host_os, ice } => {
            let s = session.to_string();
            state.offers.lock().unwrap().insert(
                s.clone(),
                OfferView {
                    target: rf_core::format_id(*target),
                    sdp: sdp.clone(),
                    host_name: host_name.clone(),
                    host_os: host_os.clone(),
                    ice: serde_json::to_value(ice).unwrap_or_default(),
                },
            );
            state.book.lock().unwrap().record(&rf_core::format_id(*target), host_name, host_os);
            let _ = app.emit("book", ());
            // A reconnect goes to the window that asked for it.
            let old = state.reconnects.lock().unwrap().remove(target);
            match old {
                Some(old) if app.get_webview_window(&format!("viewer-{old}")).is_some() => {
                    let _ = app.emit("viewer_reconnect", serde_json::json!({ "old": old, "session": s }));
                }
                // The window was closed while it was reconnecting.
                Some(_) => {
                    state.offers.lock().unwrap().remove(&s);
                    let engine = state.engine.clone();
                    let session = *session;
                    tauri::async_runtime::spawn(async move { engine.close(session).await });
                    return;
                }
                None => open_viewer(app, &s, &format!("{} – {}", rf_core::format_id(*target), host_name)),
            }
        }
        CoreEvent::ViewerFailed { target, reason, retry_after_secs } => {
            if let Some(old) = state.reconnects.lock().unwrap().remove(target) {
                // Only the viewer window that is retrying needs to know.
                let _ = app.emit(
                    "viewer_reconnect",
                    serde_json::json!({ "old": old, "reason": reason, "retry_after_secs": retry_after_secs }),
                );
                return;
            }
        }
        _ => {}
    }
    let _ = app.emit("core", &ev);
}

// -------------------------------------------------------------------- main --

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,webrtc=warn,webrtc_ice=warn,webrtc_dtls=warn".into()),
        )
        .init();

    let start_hidden = std::env::args().any(|a| a == "--hidden");

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_main(app)))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_autostart::init(MacosLauncher::LaunchAgent, Some(vec!["--hidden"])))
        .setup(move |app| {
            let handle = app.handle().clone();
            let dir = app.path().app_config_dir()?;
            let store = Store::load(&dir);
            let book = BookStore::load(&dir);
            let key = store.device_key().expect("device key");
            let host_name = hostname::get().map(|h| h.to_string_lossy().into_owned()).unwrap_or_default();
            let (engine, mut events) = tauri::async_runtime::block_on(async {
                Engine::start(store.server_url(), key, store.permanent(), host_name)
            });
            app.manage(AppState {
                engine,
                store: Mutex::new(store),
                book: Mutex::new(book),
                host_sessions: Mutex::new(Vec::new()),
                offers: Mutex::new(HashMap::new()),
                downloads: Mutex::new(HashMap::new()),
                privacy: Mutex::new(Default::default()),
                passwords: Mutex::new(HashMap::new()),
                reconnects: Mutex::new(HashMap::new()),
            });
            tauri::async_runtime::spawn(async move {
                while let Some(ev) = events.recv().await {
                    handle_event(&handle, ev);
                }
            });

            // Tray: the app keeps running (and reachable) when the window is closed.
            let show = MenuItem::with_id(app, "show", "Open RemoteFerry", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show, &quit])?;
            TrayIconBuilder::new()
                .icon(app.default_window_icon().cloned().expect("icon"))
                .tooltip("RemoteFerry")
                .menu(&menu)
                .on_menu_event(|app, e| match e.id.as_ref() {
                    "show" => show_main(app),
                    "quit" => app.exit(0),
                    _ => {}
                })
                .build(app)?;

            if !start_hidden {
                show_main(app.handle());
            }

            // Development aid: RF_TEST_CONNECT="123456789:password[,…]" connects on start.
            #[cfg(debug_assertions)]
            if let Ok(spec) = std::env::var("RF_TEST_CONNECT") {
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    for one in spec.split(',') {
                        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
                        if let Some((id, pw)) = one.split_once(':') {
                            let _ = connect(handle.state::<AppState>(), id.into(), pw.into());
                        }
                    }
                });
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" {
                    api.prevent_close();
                    let _ = window.hide();
                } else if let Some(session) = window.label().strip_prefix("viewer-") {
                    let app = window.app_handle().clone();
                    let session = session.to_string();
                    tauri::async_runtime::spawn(async move {
                        if let Ok(s) = session.parse::<u64>() {
                            app.state::<AppState>().engine.close(s).await;
                        }
                    });
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_state,
            set_language,
            regenerate_password,
            set_unattended,
            set_autostart,
            set_server,
            connect,
            viewer_offer,
            viewer_reconnect,
            viewer_answer,
            close_session,
            request_permissions,
            clipboard_read,
            clipboard_write,
            dl_begin,
            dl_chunk,
            dl_end,
            dl_abort,
            reveal_file,
            get_book,
            save_contact,
            delete_contact,
            forget_recent,
            open_external,
            notify,
            presence,
            host_chat,
            quit
        ])
        .build(tauri::generate_context!())
        .expect("error while building RemoteFerry")
        .run(|app, event| {
            // macOS: clicking the Dock icon reopens the window.
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = event {
                show_main(app);
            }
            let _ = (app, event);
        });
}

#[cfg(test)]
mod tests {
    #[test]
    fn weak_passwords() {
        assert!(super::is_weak_password("1234567890"));
        assert!(super::is_weak_password("aaaaaaaaaaaa"));
        assert!(super::is_weak_password("abababababab"));
        assert!(!super::is_weak_password("Rossi-2026!x"));
    }

    #[test]
    fn notices_url() {
        assert_eq!(super::notices_url("wss://connect.remoteferry.com/ws").as_deref(), Some("https://connect.remoteferry.com/api/notices"));
        assert_eq!(super::notices_url("ws://127.0.0.1:21119/ws").as_deref(), Some("http://127.0.0.1:21119/api/notices"));
        assert_eq!(super::notices_url("https://x"), None);
    }
}
