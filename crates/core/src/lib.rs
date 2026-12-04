//! RemoteFerry client core.
//!
//! A single [`Engine`] per app instance keeps the device registered with the
//! rendezvous server, accepts incoming sessions (host role) and opens outgoing
//! ones (viewer role).
//!
//! Without the default `host` feature (mobile viewers) the crate builds only
//! the viewer role: no capture, encoding or input injection, and incoming
//! sessions are refused.

#[cfg(feature = "host")]
mod audio;
#[cfg(feature = "host")]
mod clipboard;
#[cfg(feature = "host")]
mod encoder;
mod engine;
#[cfg(feature = "host")]
mod files;
#[cfg(feature = "host")]
mod host;
#[cfg(feature = "host")]
pub mod input;
#[cfg(feature = "host")]
mod media;
#[cfg(feature = "host")]
mod rate;
#[cfg(feature = "host")]
pub mod monitors;
#[cfg(feature = "host")]
pub mod permissions;
pub mod rtc;
pub mod signaling;
mod viewer;
mod wire;

pub use engine::{generate_one_time, CoreEvent, Engine};
#[cfg(feature = "host")]
pub use files::safe_name as safe_file_name;
pub use rf_proto::{
    crypto::{DeviceKey, PasswordVerifier},
    format_id, parse_id,
};
