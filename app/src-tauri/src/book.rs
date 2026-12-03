//! Recent connections and the address book (`contacts.json` in the app
//! config directory). Stored only on this computer.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const MAX_RECENT: usize = 30;

#[derive(Serialize, Deserialize, Clone)]
pub struct Contact {
    /// Formatted ID, e.g. `"123 456 789"`.
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub note: String,
    pub added: u64,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Recent {
    pub id: String,
    /// Unix time of the last successful connection.
    pub last: u64,
    pub count: u32,
    /// Computer name and OS reported by the remote device.
    #[serde(default)]
    pub host_name: String,
    #[serde(default)]
    pub host_os: String,
}

#[derive(Serialize, Deserialize, Default, Clone)]
pub struct Book {
    #[serde(default)]
    pub contacts: Vec<Contact>,
    #[serde(default)]
    pub recent: Vec<Recent>,
}

pub struct BookStore {
    path: PathBuf,
    pub data: Book,
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()
}

fn clean(s: &str, max: usize) -> String {
    s.trim().chars().filter(|c| !c.is_control()).take(max).collect()
}

impl BookStore {
    pub fn load(dir: &Path) -> Self {
        let path = dir.join("contacts.json");
        let data = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Self { path, data }
    }

    fn save(&self) {
        let Ok(json) = serde_json::to_vec_pretty(&self.data) else { return };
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

    /// Record a successful connection to `id`.
    pub fn record(&mut self, id: &str, host_name: &str, host_os: &str) {
        let count = match self.data.recent.iter().position(|r| r.id == id) {
            Some(i) => self.data.recent.remove(i).count + 1,
            None => 1,
        };
        self.data.recent.insert(
            0,
            Recent {
                id: id.into(),
                last: now(),
                count,
                host_name: clean(host_name, 80),
                host_os: clean(host_os, 20),
            },
        );
        self.data.recent.truncate(MAX_RECENT);
        self.save();
    }

    /// Add or update a contact.
    pub fn save_contact(&mut self, id: &str, name: &str, note: &str) {
        let name = clean(name, 80);
        let note = clean(note, 300);
        match self.data.contacts.iter_mut().find(|c| c.id == id) {
            Some(c) => {
                c.name = name;
                c.note = note;
            }
            None => self.data.contacts.push(Contact { id: id.into(), name, note, added: now() }),
        }
        self.data.contacts.sort_by_key(|c| c.name.to_lowercase());
        self.save();
    }

    pub fn delete_contact(&mut self, id: &str) {
        self.data.contacts.retain(|c| c.id != id);
        self.save();
    }

    pub fn forget_recent(&mut self, id: &str) {
        self.data.recent.retain(|r| r.id != id);
        self.save();
    }

    pub fn clear_recent(&mut self) {
        self.data.recent.clear();
        self.save();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_and_contacts() {
        let dir = std::env::temp_dir().join(format!("rf-book-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut b = BookStore::load(&dir);
        b.record("111 111 111", "PC-A", "windows");
        b.record("222 222 222", "Mac-B", "macos");
        b.record("111 111 111", "PC-A", "windows");
        assert_eq!(b.data.recent[0].id, "111 111 111");
        assert_eq!(b.data.recent[0].count, 2);
        assert_eq!(b.data.recent.len(), 2);
        b.save_contact("222 222 222", "  Ufficio\n Rossi ", "note");
        b.save_contact("111 111 111", "Amministrazione", "");
        assert_eq!(b.data.contacts[0].name, "Amministrazione");
        assert_eq!(b.data.contacts[1].name, "Ufficio Rossi");
        let reloaded = BookStore::load(&dir);
        assert_eq!(reloaded.data.contacts.len(), 2);
        b.delete_contact("111 111 111");
        b.forget_recent("222 222 222");
        assert_eq!(b.data.contacts.len(), 1);
        assert_eq!(b.data.recent.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
