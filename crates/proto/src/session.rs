//! End-to-end messages between viewer and host.
//!
//! Handshake (plaintext, but useless to an attacker – see `crypto`):
//!
//! ```text
//! viewer -> host   Hello
//! host   -> viewer Salts { temp, perm }             (argon2 salts)
//! viewer -> host   Pake  { temp, perm }             (two SPAKE2 "A" messages)
//! host   -> viewer Pake  { temp, perm } + Confirm   (SPAKE2 "B" messages, key confirmations)
//! viewer -> host   Confirm                          (proves the viewer knows the key)
//! ```
//!
//! Everything after that is a [`Secure`] envelope encrypted with the session key.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Handshake {
    Hello { version: u32 },
    Salts { temp: String, perm: String },
    ViewerPake { temp: String, perm: String },
    HostPake { temp: String, perm: String, confirm_temp: String, confirm_perm: String },
    ViewerConfirm { mac: String },
    /// Authentication refused (wrong password or host locked out).
    Denied { reason: DenyReason, retry_after_secs: u64 },
    /// Encrypted payload (base64 of nonce-counter || ciphertext).
    Secure { data: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DenyReason {
    WrongPassword,
    TooManyAttempts,
    Busy,
    Rejected,
}

/// Messages carried inside the encrypted channel.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum SecureMsg {
    /// Host introduces itself after successful authentication.
    HostInfo { name: String, os: String },
    /// WebRTC offer from the host (non-trickle ICE: candidates included).
    Offer { sdp: String },
    /// WebRTC answer from the viewer.
    Answer { sdp: String },
    Bye,
}
