//! Shared protocol types and cryptography for RemoteFerry.
//!
//! * [`signal`]  – messages exchanged with the rendezvous (signaling) server.
//! * [`session`] – end-to-end messages exchanged between viewer and host,
//!   relayed (opaquely) by the server.
//! * [`crypto`]  – device identity, password-authenticated key exchange
//!   (Argon2id + SPAKE2) and the authenticated encrypted channel.

pub mod crypto;
pub mod session;
pub mod signal;

/// Protocol version. Peers with a different major version refuse to talk.
pub const PROTOCOL_VERSION: u32 = 1;

/// Format a 9-digit device ID as `123 456 789`.
pub fn format_id(id: u32) -> String {
    let s = format!("{id:09}");
    format!("{} {} {}", &s[0..3], &s[3..6], &s[6..9])
}

/// Parse a device ID typed by a user (spaces and dashes are ignored).
pub fn parse_id(input: &str) -> Option<u32> {
    let digits: String = input.chars().filter(|c| !c.is_whitespace() && *c != '-').collect();
    if digits.len() != 9 || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn id_roundtrip() {
        assert_eq!(format_id(123456789), "123 456 789");
        assert_eq!(parse_id("123 456-789"), Some(123456789));
        assert_eq!(parse_id("12345678"), None);
        assert_eq!(parse_id("12345678a"), None);
    }
}
