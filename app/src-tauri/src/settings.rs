//! Persistent settings (`settings.json` in the app config directory).

use base64::{engine::general_purpose::STANDARD as B64, Engine};
use rf_core::{DeviceKey, PasswordVerifier};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Rendezvous server used when none is configured. Override at build time with
/// `RF_DEFAULT_SERVER=wss://your-server/ws`.
pub const DEFAULT_SERVER: &str = match option_env!("RF_DEFAULT_SERVER") {
    // An empty value (an unset CI variable) means "use the default".
    Some(s) if !s.is_empty() => s,
    _ => "wss://connect.remoteferry.com/ws",
};

#[derive(Serialize, Deserialize, Default)]
pub struct Settings {
    /// `"en"` or `"it"`; `None` until chosen on first run.
    pub language: Option<String>,
    pub server_url: Option<String>,
    /// Ed25519 private key (base64). Identifies this device.
    pub device_key: Option<String>,
    /// Argon2id verifier of the unattended-access password (never the password).
    pub permanent_verifier: Option<String>,
    #[serde(default)]
    pub unattended: bool,
}

pub struct Store {
    path: PathBuf,
    pub data: Settings,
}

impl Store {
    pub fn load(dir: &Path) -> Self {
        let _ = std::fs::create_dir_all(dir);
        let path = dir.join("settings.json");
        let data = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let mut store = Self { path, data };
        if store.device_key().is_none() {
            store.data.device_key = Some(B64.encode(DeviceKey::generate().to_bytes()));
            store.save();
        }
        store
    }

    pub fn save(&self) {
        let json = serde_json::to_vec_pretty(&self.data).expect("serialize settings");
        let tmp = self.path.with_extension("json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
            }
            let _ = std::fs::rename(&tmp, &self.path);
        }
    }

    pub fn device_key(&self) -> Option<DeviceKey> {
        let raw = B64.decode(self.data.device_key.as_deref()?).ok()?;
        DeviceKey::from_bytes(&raw).ok()
    }

    pub fn server_url(&self) -> String {
        std::env::var("RF_SERVER")
            .ok()
            .or_else(|| self.data.server_url.clone())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_SERVER.to_string())
    }

    /// The permanent password verifier, only when unattended access is on.
    pub fn permanent(&self) -> Option<PasswordVerifier> {
        if !self.data.unattended {
            return None;
        }
        PasswordVerifier::from_b64(self.data.permanent_verifier.as_deref()?).ok()
    }
}
