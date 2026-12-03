//! Remote input injection.
//!
//! Keys travel as W3C `KeyboardEvent.code` values (physical key positions), so
//! the host's own keyboard layout decides which character is typed – exactly as
//! if the key had been pressed locally. On Windows keys are injected as scan
//! codes, on macOS as virtual key codes, both of which are layout independent.

use crate::monitors::MonitorInfo;
use enigo::{Axis, Button, Coordinate, Direction, Enigo, Mouse, Settings};
use serde::Deserialize;
use std::sync::mpsc;
use tracing::warn;

/// Events sent by the viewer over the WebRTC data channel.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "t")]
pub enum InputEvent {
    /// Mouse move, coordinates normalized to the active monitor (0..1).
    #[serde(rename = "mm")]
    MouseMove { x: f64, y: f64 },
    /// Mouse button: 0 left, 1 middle, 2 right (DOM numbering).
    #[serde(rename = "mb")]
    MouseButton { b: u8, d: bool },
    /// Wheel, in notches (positive = down / right).
    #[serde(rename = "wh")]
    Wheel { dx: i32, dy: i32 },
    /// Key press (`d = true`) or release, by `KeyboardEvent.code`.
    #[serde(rename = "k")]
    Key { c: String, d: bool },
    /// Text typed as characters (phone keyboards, accented letters, emoji),
    /// independent of the host's keyboard layout.
    #[serde(rename = "tx")]
    Text { s: String },
}

/// Longest text a single `tx` event may carry, in characters.
pub const TEXT_MAX_CHARS: usize = 2000;

enum Cmd {
    Event(InputEvent),
    SetMonitor(MonitorInfo),
    ReleaseAll,
}

/// Injects input on a dedicated thread (the OS APIs are not all `Send`).
pub struct Injector {
    tx: mpsc::Sender<Cmd>,
}

impl Injector {
    pub fn new(monitor: MonitorInfo) -> Self {
        let (tx, rx) = mpsc::channel::<Cmd>();
        std::thread::Builder::new()
            .name("rf-input".into())
            .spawn(move || run(rx, monitor))
            .expect("spawn input thread");
        Self { tx }
    }

    pub fn send(&self, ev: InputEvent) {
        let _ = self.tx.send(Cmd::Event(ev));
    }

    pub fn set_monitor(&self, m: MonitorInfo) {
        let _ = self.tx.send(Cmd::SetMonitor(m));
    }
}

impl Drop for Injector {
    fn drop(&mut self) {
        // Never leave a key or button stuck down on the host.
        let _ = self.tx.send(Cmd::ReleaseAll);
    }
}

fn run(rx: mpsc::Receiver<Cmd>, mut monitor: MonitorInfo) {
    let mut enigo = match Enigo::new(&Settings::default()) {
        Ok(e) => e,
        Err(e) => {
            warn!("input injection unavailable: {e}");
            return;
        }
    };
    let mut pressed_keys: Vec<String> = Vec::new();
    let mut pressed_buttons: Vec<u8> = Vec::new();

    let release_all = |enigo: &mut Enigo, keys: &mut Vec<String>, buttons: &mut Vec<u8>| {
        for k in keys.drain(..) {
            key(enigo, &k, false);
        }
        for b in buttons.drain(..) {
            if let Some(btn) = button(b) {
                let _ = enigo.button(btn, Direction::Release);
            }
        }
    };

    while let Ok(cmd) = rx.recv() {
        match cmd {
            Cmd::SetMonitor(m) => monitor = m,
            Cmd::ReleaseAll => release_all(&mut enigo, &mut pressed_keys, &mut pressed_buttons),
            Cmd::Event(ev) => match ev {
                InputEvent::MouseMove { x, y } => {
                    let x = x.clamp(0.0, 1.0);
                    let y = y.clamp(0.0, 1.0);
                    let ax = monitor.x + (x * (monitor.width.saturating_sub(1)) as f64).round() as i32;
                    let ay = monitor.y + (y * (monitor.height.saturating_sub(1)) as f64).round() as i32;
                    let _ = enigo.move_mouse(ax, ay, Coordinate::Abs);
                }
                InputEvent::MouseButton { b, d } => {
                    if let Some(btn) = button(b) {
                        let dir = if d { Direction::Press } else { Direction::Release };
                        if enigo.button(btn, dir).is_ok() {
                            if d {
                                pressed_buttons.push(b);
                            } else {
                                pressed_buttons.retain(|x| *x != b);
                            }
                        }
                    }
                }
                InputEvent::Wheel { dx, dy } => {
                    if dy != 0 {
                        let _ = enigo.scroll(dy.clamp(-20, 20), Axis::Vertical);
                    }
                    if dx != 0 {
                        let _ = enigo.scroll(dx.clamp(-20, 20), Axis::Horizontal);
                    }
                }
                InputEvent::Text { s } => {
                    use enigo::Keyboard;
                    let s: String = s.chars().take(TEXT_MAX_CHARS).collect();
                    if !s.is_empty() {
                        if let Err(e) = enigo.text(&s) {
                            warn!("text input: {e}");
                        }
                    }
                }
                InputEvent::Key { c, d } => {
                    if key(&mut enigo, &c, d) {
                        if d {
                            if !pressed_keys.contains(&c) {
                                pressed_keys.push(c);
                            }
                        } else {
                            pressed_keys.retain(|x| *x != c);
                        }
                    }
                }
            },
        }
    }
    release_all(&mut enigo, &mut pressed_keys, &mut pressed_buttons);
}

fn button(b: u8) -> Option<Button> {
    match b {
        0 => Some(Button::Left),
        1 => Some(Button::Middle),
        2 => Some(Button::Right),
        3 => Some(Button::Back),
        4 => Some(Button::Forward),
        _ => None,
    }
}

/// Inject a key; returns `false` for unknown codes.
#[cfg(target_os = "macos")]
fn key(enigo: &mut Enigo, code: &str, down: bool) -> bool {
    use enigo::Keyboard;
    let Some(kc) = keymap::mac(code) else { return false };
    let dir = if down { Direction::Press } else { Direction::Release };
    enigo.raw(kc, dir).is_ok()
}

#[cfg(target_os = "windows")]
fn key(_enigo: &mut Enigo, code: &str, down: bool) -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP,
        KEYEVENTF_SCANCODE,
    };
    let Some(sc) = keymap::win_scan(code) else { return false };
    let mut flags = KEYEVENTF_SCANCODE;
    if sc & 0xE000 == 0xE000 {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    if !down {
        flags |= KEYEVENTF_KEYUP;
    }
    let input = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT { wVk: 0, wScan: sc & 0xFF, dwFlags: flags, time: 0, dwExtraInfo: 0 },
        },
    };
    unsafe { SendInput(1, &input, std::mem::size_of::<INPUT>() as i32) == 1 }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn key(_enigo: &mut Enigo, _code: &str, _down: bool) -> bool {
    false
}

#[allow(dead_code)]
pub mod keymap {
    /// `KeyboardEvent.code` -> (Windows set-1 scan code, 0xE0xx = extended; macOS kVK).
    const TABLE: &[(&str, u16, u16)] = &[
        ("KeyA", 0x1E, 0x00), ("KeyB", 0x30, 0x0B), ("KeyC", 0x2E, 0x08), ("KeyD", 0x20, 0x02),
        ("KeyE", 0x12, 0x0E), ("KeyF", 0x21, 0x03), ("KeyG", 0x22, 0x05), ("KeyH", 0x23, 0x04),
        ("KeyI", 0x17, 0x22), ("KeyJ", 0x24, 0x26), ("KeyK", 0x25, 0x28), ("KeyL", 0x26, 0x25),
        ("KeyM", 0x32, 0x2E), ("KeyN", 0x31, 0x2D), ("KeyO", 0x18, 0x1F), ("KeyP", 0x19, 0x23),
        ("KeyQ", 0x10, 0x0C), ("KeyR", 0x13, 0x0F), ("KeyS", 0x1F, 0x01), ("KeyT", 0x14, 0x11),
        ("KeyU", 0x16, 0x20), ("KeyV", 0x2F, 0x09), ("KeyW", 0x11, 0x0D), ("KeyX", 0x2D, 0x07),
        ("KeyY", 0x15, 0x10), ("KeyZ", 0x2C, 0x06),
        ("Digit1", 0x02, 0x12), ("Digit2", 0x03, 0x13), ("Digit3", 0x04, 0x14), ("Digit4", 0x05, 0x15),
        ("Digit5", 0x06, 0x17), ("Digit6", 0x07, 0x16), ("Digit7", 0x08, 0x1A), ("Digit8", 0x09, 0x1C),
        ("Digit9", 0x0A, 0x19), ("Digit0", 0x0B, 0x1D),
        ("Escape", 0x01, 0x35), ("Minus", 0x0C, 0x1B), ("Equal", 0x0D, 0x18), ("Backspace", 0x0E, 0x33),
        ("Tab", 0x0F, 0x30), ("BracketLeft", 0x1A, 0x21), ("BracketRight", 0x1B, 0x1E), ("Enter", 0x1C, 0x24),
        ("Semicolon", 0x27, 0x29), ("Quote", 0x28, 0x27), ("Backquote", 0x29, 0x32), ("Backslash", 0x2B, 0x2A),
        ("Comma", 0x33, 0x2B), ("Period", 0x34, 0x2F), ("Slash", 0x35, 0x2C), ("IntlBackslash", 0x56, 0x0A),
        ("Space", 0x39, 0x31), ("CapsLock", 0x3A, 0x39),
        ("ShiftLeft", 0x2A, 0x38), ("ShiftRight", 0x36, 0x3C), ("ControlLeft", 0x1D, 0x3B),
        ("ControlRight", 0xE01D, 0x3E), ("AltLeft", 0x38, 0x3A), ("AltRight", 0xE038, 0x3D),
        ("MetaLeft", 0xE05B, 0x37), ("MetaRight", 0xE05C, 0x36), ("ContextMenu", 0xE05D, 0x6E),
        ("F1", 0x3B, 0x7A), ("F2", 0x3C, 0x78), ("F3", 0x3D, 0x63), ("F4", 0x3E, 0x76), ("F5", 0x3F, 0x60),
        ("F6", 0x40, 0x61), ("F7", 0x41, 0x62), ("F8", 0x42, 0x64), ("F9", 0x43, 0x65), ("F10", 0x44, 0x6D),
        ("F11", 0x57, 0x67), ("F12", 0x58, 0x6F),
        ("ArrowUp", 0xE048, 0x7E), ("ArrowDown", 0xE050, 0x7D), ("ArrowLeft", 0xE04B, 0x7B),
        ("ArrowRight", 0xE04D, 0x7C), ("Home", 0xE047, 0x73), ("End", 0xE04F, 0x77),
        ("PageUp", 0xE049, 0x74), ("PageDown", 0xE051, 0x79), ("Insert", 0xE052, 0x72),
        ("Delete", 0xE053, 0x75), ("PrintScreen", 0xE037, 0x69), ("ScrollLock", 0x46, 0x6B),
        ("NumLock", 0x45, 0x47),
        ("Numpad0", 0x52, 0x52), ("Numpad1", 0x4F, 0x53), ("Numpad2", 0x50, 0x54), ("Numpad3", 0x51, 0x55),
        ("Numpad4", 0x4B, 0x56), ("Numpad5", 0x4C, 0x57), ("Numpad6", 0x4D, 0x58), ("Numpad7", 0x47, 0x59),
        ("Numpad8", 0x48, 0x5B), ("Numpad9", 0x49, 0x5C), ("NumpadDecimal", 0x53, 0x41),
        ("NumpadMultiply", 0x37, 0x43), ("NumpadAdd", 0x4E, 0x45), ("NumpadSubtract", 0x4A, 0x4E),
        ("NumpadDivide", 0xE035, 0x4B), ("NumpadEnter", 0xE01C, 0x4C), ("NumpadEqual", 0x59, 0x51),
    ];

    fn find(code: &str) -> Option<&'static (&'static str, u16, u16)> {
        TABLE.iter().find(|(c, _, _)| *c == code)
    }

    pub fn win_scan(code: &str) -> Option<u16> {
        find(code).map(|e| e.1)
    }

    pub fn mac(code: &str) -> Option<u16> {
        find(code).map(|e| e.2)
    }

    #[cfg(test)]
    #[test]
    fn unique_codes() {
        for (i, a) in TABLE.iter().enumerate() {
            for b in &TABLE[i + 1..] {
                assert_ne!(a.0, b.0);
                assert_ne!(a.1, b.1, "{} / {}", a.0, b.0);
                assert_ne!(a.2, b.2, "{} / {}", a.0, b.0);
            }
        }
    }
}
