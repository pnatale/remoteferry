//! Display enumeration.

use serde::Serialize;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct MonitorInfo {
    pub index: usize,
    pub name: String,
    /// Position and size in the OS global coordinate space used for input
    /// (points on macOS, physical pixels on Windows).
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub primary: bool,
}

/// All monitors, primary first.
pub fn list() -> Vec<MonitorInfo> {
    let Ok(monitors) = xcap::Monitor::all() else { return Vec::new() };
    let mut out: Vec<MonitorInfo> = monitors
        .iter()
        .map(|m| MonitorInfo {
            index: 0,
            name: m.friendly_name().or_else(|_| m.name()).unwrap_or_default(),
            x: m.x().unwrap_or(0),
            y: m.y().unwrap_or(0),
            width: m.width().unwrap_or(0),
            height: m.height().unwrap_or(0),
            primary: m.is_primary().unwrap_or(false),
        })
        .collect();
    out.sort_by_key(|m| (!m.primary, m.x, m.y));
    for (i, m) in out.iter_mut().enumerate() {
        m.index = i;
    }
    out
}

/// The xcap monitor matching a [`MonitorInfo`].
pub fn find(info: &MonitorInfo) -> Option<xcap::Monitor> {
    xcap::Monitor::all().ok()?.into_iter().find(|m| {
        m.x().ok() == Some(info.x) && m.y().ok() == Some(info.y) && m.width().ok() == Some(info.width)
    })
}
