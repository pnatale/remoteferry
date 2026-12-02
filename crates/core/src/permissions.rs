//! OS permissions needed to be controlled (macOS: Screen Recording and
//! Accessibility). On Windows nothing is required.

use serde::Serialize;

#[derive(Debug, Clone, Copy, Serialize)]
pub struct Permissions {
    pub screen_recording: bool,
    pub accessibility: bool,
}

#[cfg(target_os = "macos")]
mod mac {
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        pub fn CGPreflightScreenCaptureAccess() -> bool;
        pub fn CGRequestScreenCaptureAccess() -> bool;
    }
    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        pub fn AXIsProcessTrusted() -> bool;
    }
}

pub fn check() -> Permissions {
    #[cfg(target_os = "macos")]
    unsafe {
        Permissions {
            screen_recording: mac::CGPreflightScreenCaptureAccess(),
            accessibility: mac::AXIsProcessTrusted(),
        }
    }
    #[cfg(not(target_os = "macos"))]
    Permissions { screen_recording: true, accessibility: true }
}

/// Ask the OS for the missing permissions (macOS shows its own dialogs or
/// opens System Settings on the right page).
pub fn request() {
    #[cfg(target_os = "macos")]
    {
        let p = check();
        if !p.screen_recording {
            unsafe { mac::CGRequestScreenCaptureAccess() };
        }
        if !p.accessibility {
            let _ = std::process::Command::new("open")
                .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
                .spawn();
        }
    }
}
