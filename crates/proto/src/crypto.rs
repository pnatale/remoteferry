//! Cryptography.
//!
//! ## Device identity
//! Each installation owns an Ed25519 key pair. The rendezvous server binds the
//! device ID to the public key, so an ID cannot be hijacked by someone else.
//!
//! ## Authentication (password-authenticated key exchange)
//! The password never leaves the viewer, and the host never stores it:
//!
//! 1. The host stores, per password, a random salt and
//!    `verifier = Argon2id(password, salt)`.
//! 2. The viewer gets the salts, computes the same verifier and both sides run
//!    SPAKE2 with it. An eavesdropper – including the rendezvous server – learns
//!    nothing that allows an offline dictionary attack, and a man in the middle
//!    cannot complete the exchange without knowing the password.
//! 3. Both sides prove they derived the same key (HMAC key confirmation).
//!
//! A host has two passwords: the one-time password shown on screen and the
//! optional permanent password for unattended access. The viewer runs SPAKE2
//! against both in parallel and keeps whichever matches.
//!
//! ## Channel
//! The SPAKE2 key is expanded with HKDF-SHA256 into one ChaCha20-Poly1305 key
//! per direction. Nonces are message counters, so replays and reordering are
//! rejected. The WebRTC offer/answer travel inside this channel, which pins the
//! DTLS fingerprints of the media connection to the authenticated session.

use argon2::{Algorithm, Argon2, Params, Version};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use chacha20poly1305::{aead::Aead, ChaCha20Poly1305, Key, KeyInit, Nonce};
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use rand::{rngs::OsRng, RngCore};
use sha2::Sha256;
use spake2::{Ed25519Group, Identity, Password, Spake2};

#[derive(Debug, thiserror::Error)]
pub enum CryptoError {
    #[error("invalid encoding")]
    Encoding,
    #[error("invalid key or signature")]
    BadKey,
    #[error("authentication failed")]
    AuthFailed,
    #[error("decryption failed")]
    Decrypt,
    #[error("message out of order")]
    Replay,
}

pub fn b64(data: &[u8]) -> String {
    B64.encode(data)
}

pub fn unb64(s: &str) -> Result<Vec<u8>, CryptoError> {
    B64.decode(s).map_err(|_| CryptoError::Encoding)
}

pub fn random_bytes<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    OsRng.fill_bytes(&mut b);
    b
}

// ---------------------------------------------------------------- identity --

pub struct DeviceKey(SigningKey);

impl DeviceKey {
    pub fn generate() -> Self {
        Self(SigningKey::generate(&mut OsRng))
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, CryptoError> {
        let arr: [u8; 32] = bytes.try_into().map_err(|_| CryptoError::BadKey)?;
        Ok(Self(SigningKey::from_bytes(&arr)))
    }

    pub fn to_bytes(&self) -> [u8; 32] {
        self.0.to_bytes()
    }

    pub fn public_b64(&self) -> String {
        b64(self.0.verifying_key().as_bytes())
    }

    pub fn sign_b64(&self, msg: &[u8]) -> String {
        b64(&self.0.sign(msg).to_bytes())
    }
}

/// Verify a base64 signature made by the base64 public key. Returns the raw key.
pub fn verify_signature(pubkey_b64: &str, msg: &[u8], sig_b64: &str) -> Result<[u8; 32], CryptoError> {
    let pk: [u8; 32] = unb64(pubkey_b64)?.try_into().map_err(|_| CryptoError::BadKey)?;
    let sig: [u8; 64] = unb64(sig_b64)?.try_into().map_err(|_| CryptoError::BadKey)?;
    let vk = VerifyingKey::from_bytes(&pk).map_err(|_| CryptoError::BadKey)?;
    vk.verify(msg, &Signature::from_bytes(&sig)).map_err(|_| CryptoError::BadKey)?;
    Ok(pk)
}

// ---------------------------------------------------------------- passwords --

/// What a host stores for a password: never the password itself.
#[derive(Clone, PartialEq, Eq)]
pub struct PasswordVerifier {
    pub salt: [u8; 16],
    pub verifier: [u8; 32],
}

impl std::fmt::Debug for PasswordVerifier {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PasswordVerifier(..)")
    }
}

fn argon2() -> Argon2<'static> {
    // OWASP recommended minimum for Argon2id: m=19 MiB, t=2, p=1.
    let params = Params::new(19 * 1024, 2, 1, Some(32)).expect("valid argon2 params");
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
}

pub fn derive_verifier(password: &str, salt: &[u8]) -> [u8; 32] {
    let mut out = [0u8; 32];
    argon2()
        .hash_password_into(password.as_bytes(), salt, &mut out)
        .expect("argon2 hashing");
    out
}

impl PasswordVerifier {
    pub fn new(password: &str) -> Self {
        let salt = random_bytes::<16>();
        Self { salt, verifier: derive_verifier(password, &salt) }
    }

    /// A verifier nobody can match, used when no permanent password is set so
    /// that the handshake looks identical either way.
    pub fn unmatchable() -> Self {
        Self { salt: random_bytes(), verifier: random_bytes() }
    }

    pub fn to_b64(&self) -> String {
        let mut v = self.salt.to_vec();
        v.extend_from_slice(&self.verifier);
        b64(&v)
    }

    pub fn from_b64(s: &str) -> Result<Self, CryptoError> {
        let v = unb64(s)?;
        if v.len() != 48 {
            return Err(CryptoError::Encoding);
        }
        Ok(Self { salt: v[..16].try_into().unwrap(), verifier: v[16..].try_into().unwrap() })
    }
}

// --------------------------------------------------------------------- PAKE --

const VIEWER_IDENTITY: &[u8] = b"remoteferry-viewer";

fn host_identity(host_id: u32) -> Vec<u8> {
    format!("remoteferry-host-{host_id}").into_bytes()
}

fn confirm_mac(key: &[u8], label: &[u8], msg_a: &[u8], msg_b: &[u8]) -> Vec<u8> {
    let mut mac = <Hmac::<Sha256> as Mac>::new_from_slice(key).expect("hmac key");
    mac.update(label);
    mac.update(&(msg_a.len() as u32).to_be_bytes());
    mac.update(msg_a);
    mac.update(msg_b);
    mac.finalize().into_bytes().to_vec()
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

const HOST_CONFIRM: &[u8] = b"remoteferry host confirm v1";
const VIEWER_CONFIRM: &[u8] = b"remoteferry viewer confirm v1";

/// Which of the host's passwords the viewer matched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasswordKind {
    OneTime,
    Permanent,
}

/// Viewer side of the PAKE.
pub struct ViewerPake {
    states: [(Spake2<Ed25519Group>, Vec<u8>); 2],
}

impl ViewerPake {
    /// Start with the password typed by the user and the salts from the host.
    /// Returns the state and the two SPAKE2 messages (one-time, permanent).
    pub fn start(password: &str, host_id: u32, salt_temp: &[u8], salt_perm: &[u8]) -> (Self, [Vec<u8>; 2]) {
        let make = |salt: &[u8]| {
            let v = derive_verifier(password, salt);
            Spake2::<Ed25519Group>::start_a(
                &Password::new(v.as_slice()),
                &Identity::new(VIEWER_IDENTITY),
                &Identity::new(&host_identity(host_id)),
            )
        };
        let (s0, m0) = make(salt_temp);
        let (s1, m1) = make(salt_perm);
        (Self { states: [(s0, m0.clone()), (s1, m1.clone())] }, [m0, m1])
    }

    /// Finish with the host's answer. Returns the session key, which password
    /// matched, and the confirmation MAC to send back.
    pub fn finish(
        self,
        host_msgs: [&[u8]; 2],
        host_confirms: [&[u8]; 2],
    ) -> Result<(SessionKey, PasswordKind, Vec<u8>), CryptoError> {
        let mut found = None;
        for (i, (state, msg_a)) in self.states.into_iter().enumerate() {
            let Ok(key) = state.finish(host_msgs[i]) else { continue };
            let expected = confirm_mac(&key, HOST_CONFIRM, &msg_a, host_msgs[i]);
            if found.is_none() && ct_eq(&expected, host_confirms[i]) {
                let kind = if i == 0 { PasswordKind::OneTime } else { PasswordKind::Permanent };
                let mac = confirm_mac(&key, VIEWER_CONFIRM, &msg_a, host_msgs[i]);
                found = Some((SessionKey(key), kind, mac));
            }
        }
        found.ok_or(CryptoError::AuthFailed)
    }
}

/// Host side of the PAKE, after answering the viewer.
pub struct HostPake {
    candidates: Vec<(SessionKey, PasswordKind, Vec<u8>)>,
}

pub struct HostPakeReply {
    pub msgs: [Vec<u8>; 2],
    pub confirms: [Vec<u8>; 2],
}

impl HostPake {
    pub fn respond(
        host_id: u32,
        temp: &PasswordVerifier,
        perm: &PasswordVerifier,
        viewer_msgs: [&[u8]; 2],
    ) -> (Self, HostPakeReply) {
        let mut candidates = Vec::new();
        let mut msgs: [Vec<u8>; 2] = Default::default();
        let mut confirms: [Vec<u8>; 2] = Default::default();
        for (i, (pv, kind)) in [(temp, PasswordKind::OneTime), (perm, PasswordKind::Permanent)].into_iter().enumerate() {
            let (state, msg_b) = Spake2::<Ed25519Group>::start_b(
                &Password::new(pv.verifier.as_slice()),
                &Identity::new(VIEWER_IDENTITY),
                &Identity::new(&host_identity(host_id)),
            );
            match state.finish(viewer_msgs[i]) {
                Ok(key) => {
                    confirms[i] = confirm_mac(&key, HOST_CONFIRM, viewer_msgs[i], &msg_b);
                    let expect_viewer = confirm_mac(&key, VIEWER_CONFIRM, viewer_msgs[i], &msg_b);
                    candidates.push((SessionKey(key), kind, expect_viewer));
                }
                Err(_) => confirms[i] = random_bytes::<32>().to_vec(),
            }
            msgs[i] = msg_b;
        }
        (Self { candidates }, HostPakeReply { msgs, confirms })
    }

    /// Check the viewer's confirmation. Success means the viewer knows one of
    /// the passwords.
    pub fn verify(self, viewer_mac: &[u8]) -> Result<(SessionKey, PasswordKind), CryptoError> {
        let mut out = None;
        for (key, kind, expected) in self.candidates {
            if out.is_none() && ct_eq(&expected, viewer_mac) {
                out = Some((key, kind));
            }
        }
        out.ok_or(CryptoError::AuthFailed)
    }
}

// ------------------------------------------------------------------ channel --

pub struct SessionKey(Vec<u8>);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Viewer,
    Host,
}

/// Authenticated encryption for the relayed signaling channel.
pub struct SecureChannel {
    send: ChaCha20Poly1305,
    recv: ChaCha20Poly1305,
    send_ctr: u64,
    recv_ctr: u64,
}

impl SecureChannel {
    pub fn new(key: SessionKey, role: Role) -> Self {
        let hk = Hkdf::<Sha256>::new(Some(b"remoteferry channel v1"), &key.0);
        let mut v2h = [0u8; 32];
        let mut h2v = [0u8; 32];
        hk.expand(b"viewer->host", &mut v2h).expect("hkdf");
        hk.expand(b"host->viewer", &mut h2v).expect("hkdf");
        let (s, r) = match role {
            Role::Viewer => (v2h, h2v),
            Role::Host => (h2v, v2h),
        };
        Self {
            send: ChaCha20Poly1305::new(Key::from_slice(&s)),
            recv: ChaCha20Poly1305::new(Key::from_slice(&r)),
            send_ctr: 0,
            recv_ctr: 0,
        }
    }

    fn nonce(ctr: u64) -> [u8; 12] {
        let mut n = [0u8; 12];
        n[4..].copy_from_slice(&ctr.to_be_bytes());
        n
    }

    pub fn seal(&mut self, plaintext: &[u8]) -> String {
        let ctr = self.send_ctr;
        self.send_ctr += 1;
        let ct = self
            .send
            .encrypt(Nonce::from_slice(&Self::nonce(ctr)), plaintext)
            .expect("encryption");
        let mut out = ctr.to_be_bytes().to_vec();
        out.extend_from_slice(&ct);
        b64(&out)
    }

    pub fn open(&mut self, data: &str) -> Result<Vec<u8>, CryptoError> {
        let raw = unb64(data)?;
        if raw.len() < 8 {
            return Err(CryptoError::Encoding);
        }
        let ctr = u64::from_be_bytes(raw[..8].try_into().unwrap());
        if ctr != self.recv_ctr {
            return Err(CryptoError::Replay);
        }
        let pt = self
            .recv
            .decrypt(Nonce::from_slice(&Self::nonce(ctr)), &raw[8..])
            .map_err(|_| CryptoError::Decrypt)?;
        self.recv_ctr += 1;
        Ok(pt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(password_typed: &str, temp: &str, perm: Option<&str>) -> Result<PasswordKind, CryptoError> {
        let host_id = 123456789;
        let t = PasswordVerifier::new(temp);
        let p = perm.map(PasswordVerifier::new).unwrap_or_else(PasswordVerifier::unmatchable);
        let (viewer, vmsgs) = ViewerPake::start(password_typed, host_id, &t.salt, &p.salt);
        let (host, reply) = HostPake::respond(host_id, &t, &p, [&vmsgs[0], &vmsgs[1]]);
        let (vkey, kind, mac) =
            viewer.finish([&reply.msgs[0], &reply.msgs[1]], [&reply.confirms[0], &reply.confirms[1]])?;
        let (hkey, hkind) = host.verify(&mac)?;
        assert_eq!(kind, hkind);
        let mut v = SecureChannel::new(vkey, Role::Viewer);
        let mut h = SecureChannel::new(hkey, Role::Host);
        let sealed = v.seal(b"hello");
        assert_eq!(h.open(&sealed).unwrap(), b"hello");
        assert!(h.open(&sealed).is_err(), "replay must fail");
        let back = h.seal(b"world");
        assert_eq!(v.open(&back).unwrap(), b"world");
        Ok(kind)
    }

    #[test]
    fn one_time_password() {
        assert_eq!(run("ab12cd", "ab12cd", Some("Permanent#1")).unwrap(), PasswordKind::OneTime);
    }

    #[test]
    fn permanent_password() {
        assert_eq!(run("Permanent#1", "ab12cd", Some("Permanent#1")).unwrap(), PasswordKind::Permanent);
    }

    #[test]
    fn wrong_password() {
        assert!(run("nope", "ab12cd", Some("Permanent#1")).is_err());
        assert!(run("nope", "ab12cd", None).is_err());
    }

    #[test]
    fn signatures() {
        let k = DeviceKey::generate();
        let sig = k.sign_b64(b"nonce");
        assert!(verify_signature(&k.public_b64(), b"nonce", &sig).is_ok());
        assert!(verify_signature(&k.public_b64(), b"other", &sig).is_err());
    }
}
