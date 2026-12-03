//! Host side of clipboard sync: watch the local clipboard for new text and
//! write the text that arrives from the viewer.
//!
//! Only plain text travels, up to [`CLIP_MAX_BYTES`]. A watcher exists only
//! while the viewer has clipboard sync turned on.

use std::{sync::mpsc as std_mpsc, time::Duration};
use tokio::sync::mpsc;
use tracing::warn;

/// Largest clipboard text that is synced (fits one data-channel message).
pub const CLIP_MAX_BYTES: usize = 48 * 1024;

const POLL: Duration = Duration::from_millis(500);

/// Stops its thread when dropped.
pub struct ClipWatch {
    set_tx: std_mpsc::Sender<String>,
}

impl ClipWatch {
    /// Start watching. Text copied on this computer from now on arrives on the
    /// returned receiver (what is already on the clipboard is not sent).
    pub fn start() -> (Self, mpsc::Receiver<String>) {
        let (set_tx, set_rx) = std_mpsc::channel::<String>();
        let (changed_tx, changed_rx) = mpsc::channel::<String>(4);
        std::thread::Builder::new()
            .name("rf-clipboard".into())
            .spawn(move || run(set_rx, changed_tx))
            .expect("spawn clipboard thread");
        (Self { set_tx }, changed_rx)
    }

    /// Put text from the viewer on this computer's clipboard.
    pub fn set(&self, text: String) {
        let _ = self.set_tx.send(text);
    }
}

fn run(set_rx: std_mpsc::Receiver<String>, changed_tx: mpsc::Sender<String>) {
    let mut cb = match arboard::Clipboard::new() {
        Ok(c) => c,
        Err(e) => {
            warn!("clipboard unavailable: {e}");
            return;
        }
    };
    // What we last saw or wrote: never echo the viewer's own text back.
    let mut last = cb.get_text().ok();
    loop {
        match set_rx.recv_timeout(POLL) {
            Ok(text) => {
                if text.len() <= CLIP_MAX_BYTES && cb.set_text(text.clone()).is_ok() {
                    last = Some(text);
                }
                continue;
            }
            Err(std_mpsc::RecvTimeoutError::Disconnected) => return,
            Err(std_mpsc::RecvTimeoutError::Timeout) => {}
        }
        if changed_tx.is_closed() {
            return;
        }
        let now = cb.get_text().ok();
        if now.is_some() && now != last {
            last = now.clone();
            let text = now.unwrap_or_default();
            if !text.is_empty() && text.len() <= CLIP_MAX_BYTES {
                let _ = changed_tx.try_send(text);
            }
        }
    }
}
