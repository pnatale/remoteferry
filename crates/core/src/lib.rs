//! RemoteFerry client core.
//!
//! A single [`Engine`] per app instance keeps the device registered with the
//! rendezvous server, accepts incoming sessions (host role) and opens outgoing
//! ones (viewer role).

mod audio;
mod clipboard;
mod engine;
mod files;
mod host;
pub mod input;
mod media;
mod rate;
pub mod monitors;
pub mod permissions;
mod rtc;
pub mod signaling;
mod viewer;

pub use engine::{generate_one_time, CoreEvent, Engine};
pub use files::safe_name as safe_file_name;
pub use rf_proto::{
    crypto::{DeviceKey, PasswordVerifier},
    format_id, parse_id,
};
