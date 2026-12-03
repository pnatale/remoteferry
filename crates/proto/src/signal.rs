//! Messages between a client (host or viewer) and the rendezvous server.
//!
//! The server never sees session content: everything a viewer and a host say
//! to each other travels inside [`ClientMsg::Relay`] / [`ServerMsg::Relay`] as an
//! opaque, end-to-end encrypted blob (after the PAKE handshake).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ClientMsg {
    /// First message. `pubkey` is the device's Ed25519 public key (base64).
    /// `features` lists optional server messages the client understands
    /// (see [`FEATURE_NOTICES`]); older clients send none.
    Hello {
        version: u32,
        pubkey: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        features: Vec<String>,
    },
    /// Signature (base64) over the challenge nonce, proving key ownership.
    Auth { signature: String },
    /// Viewer asks to open a session with device `target`.
    Connect { target: u32 },
    /// Opaque payload for the other side of `session`.
    Relay { session: u64, payload: String },
    /// Close a session.
    Close { session: u64 },
    Ping,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ServerMsg {
    /// Random nonce (base64) to sign with the device key.
    Challenge { nonce: String },
    /// Authentication succeeded: this is the device's permanent ID.
    Registered { id: u32, ice: IceConfig },
    /// Answer to `Connect`: the session was created and the host notified.
    SessionOpened { session: u64, target: u32 },
    /// Sent to a host: a viewer wants to connect.
    Incoming { session: u64, from: u32 },
    Relay { session: u64, payload: String },
    /// The other side left or the session was closed.
    SessionClosed { session: u64, reason: String },
    Error { code: ErrorCode, message: String },
    Pong,
    /// The server's notices changed: fetch `/api/notices` again. Only sent to
    /// clients that announced [`FEATURE_NOTICES`].
    NoticesChanged,
}

/// Client feature: understands [`ServerMsg::NoticesChanged`].
pub const FEATURE_NOTICES: &str = "notices";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    BadRequest,
    VersionMismatch,
    AuthFailed,
    NotRegistered,
    PeerOffline,
    RateLimited,
    UnknownSession,
    Internal,
}

/// ICE servers handed to clients. TURN credentials are short-lived
/// (coturn "REST API" scheme: `username = expiry:id`, HMAC-SHA1 credential).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct IceConfig {
    pub servers: Vec<IceServer>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct IceServer {
    pub urls: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hello_features_are_optional() {
        // Apps up to 0.1.2 send no `features`.
        let old: ClientMsg = serde_json::from_str(r#"{"t":"hello","version":1,"pubkey":"k"}"#).unwrap();
        assert!(matches!(old, ClientMsg::Hello { features, .. } if features.is_empty()));
        let new = ClientMsg::Hello { version: 1, pubkey: "k".into(), features: vec![FEATURE_NOTICES.into()] };
        assert!(serde_json::to_string(&new).unwrap().contains(r#""features":["notices"]"#));
        assert_eq!(serde_json::to_string(&ServerMsg::NoticesChanged).unwrap(), r#"{"t":"notices_changed"}"#);
    }
}
