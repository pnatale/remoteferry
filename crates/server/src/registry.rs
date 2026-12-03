//! Persistent mapping between device public keys and 9-digit IDs (SQLite).

use rand::Rng;
use rusqlite::{params, Connection, OptionalExtension};
use std::sync::Mutex;

pub struct Registry {
    db: Mutex<Connection>,
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

impl Registry {
    pub fn open(path: &str) -> rusqlite::Result<Self> {
        let db = Connection::open(path)?;
        db.execute_batch(
            "PRAGMA journal_mode=WAL;
             CREATE TABLE IF NOT EXISTS devices (
                 id        INTEGER PRIMARY KEY,
                 pubkey    BLOB NOT NULL UNIQUE,
                 created   INTEGER NOT NULL,
                 last_seen INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS blocked (
                 id      INTEGER PRIMARY KEY,
                 reason  TEXT NOT NULL DEFAULT '',
                 created INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS notices (
                 id       INTEGER PRIMARY KEY AUTOINCREMENT,
                 created  INTEGER NOT NULL,
                 expires  INTEGER,
                 level    TEXT NOT NULL,
                 title    TEXT NOT NULL,
                 body     TEXT NOT NULL,
                 title_en TEXT NOT NULL DEFAULT '',
                 body_en  TEXT NOT NULL DEFAULT ''
             );",
        )?;
        Ok(Self { db: Mutex::new(db) })
    }

    pub fn is_blocked(&self, id: u32) -> bool {
        self.db
            .lock()
            .unwrap()
            .query_row("SELECT 1 FROM blocked WHERE id = ?1", params![id], |_| Ok(()))
            .optional()
            .ok()
            .flatten()
            .is_some()
    }

    pub fn block(&self, id: u32, reason: &str) -> rusqlite::Result<()> {
        self.db
            .lock()
            .unwrap()
            .execute(
                "INSERT OR REPLACE INTO blocked (id, reason, created) VALUES (?1, ?2, ?3)",
                params![id, reason, now()],
            )
            .map(|_| ())
    }

    pub fn unblock(&self, id: u32) -> rusqlite::Result<()> {
        self.db.lock().unwrap().execute("DELETE FROM blocked WHERE id = ?1", params![id]).map(|_| ())
    }

    /// Registered devices, devices seen in the last 1, 7 and 30 days, blocked devices.
    pub fn counts(&self) -> rusqlite::Result<[i64; 5]> {
        let db = self.db.lock().unwrap();
        let t = now();
        let mut out = [0i64; 5];
        out[0] = db.query_row("SELECT COUNT(*) FROM devices", [], |r| r.get(0))?;
        for (i, days) in [(1, 1), (2, 7), (3, 30)] {
            out[i] = db.query_row(
                "SELECT COUNT(*) FROM devices WHERE last_seen >= ?1",
                params![t - days * 86400],
                |r| r.get(0),
            )?;
        }
        out[4] = db.query_row("SELECT COUNT(*) FROM blocked", [], |r| r.get(0))?;
        Ok(out)
    }

    /// Most recently seen devices, optionally filtered by ID prefix, plus every blocked one.
    pub fn list(&self, prefix: Option<&str>, limit: u32) -> rusqlite::Result<Vec<DeviceRow>> {
        let db = self.db.lock().unwrap();
        let pattern = format!("{}%", prefix.unwrap_or(""));
        let mut stmt = db.prepare(
            "SELECT d.id, d.created, d.last_seen, b.reason
               FROM devices d LEFT JOIN blocked b ON b.id = d.id
              WHERE CAST(d.id AS TEXT) LIKE ?1
              ORDER BY (b.id IS NOT NULL) DESC, d.last_seen DESC
              LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![pattern, limit], |r| {
            Ok(DeviceRow { id: r.get(0)?, created: r.get(1)?, last_seen: r.get(2)?, blocked: r.get(3)? })
        })?;
        rows.collect()
    }
}

/// An announcement shown in the apps' notification bell.
#[derive(serde::Serialize, serde::Deserialize, Clone)]
pub struct Notice {
    #[serde(default)]
    pub id: i64,
    #[serde(default)]
    pub created: i64,
    /// Unix time after which the notice is hidden; `None` = never.
    pub expires: Option<i64>,
    /// `info`, `warning` or `critical`.
    pub level: String,
    pub title: String,
    pub body: String,
    #[serde(default)]
    pub title_en: String,
    #[serde(default)]
    pub body_en: String,
}

impl Registry {
    pub fn add_notice(&self, n: &Notice) -> rusqlite::Result<i64> {
        let db = self.db.lock().unwrap();
        db.execute(
            "INSERT INTO notices (created, expires, level, title, body, title_en, body_en)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![now(), n.expires, n.level, n.title, n.body, n.title_en, n.body_en],
        )?;
        Ok(db.last_insert_rowid())
    }

    pub fn delete_notice(&self, id: i64) -> rusqlite::Result<bool> {
        Ok(self.db.lock().unwrap().execute("DELETE FROM notices WHERE id = ?1", params![id])? > 0)
    }

    /// Newest first; `active_only` hides expired notices.
    pub fn notices(&self, active_only: bool, limit: u32) -> rusqlite::Result<Vec<Notice>> {
        let db = self.db.lock().unwrap();
        let mut stmt = db.prepare(
            "SELECT id, created, expires, level, title, body, title_en, body_en FROM notices
              WHERE (?1 = 0 OR expires IS NULL OR expires > ?2)
              ORDER BY created DESC, id DESC LIMIT ?3",
        )?;
        let rows = stmt.query_map(params![active_only as i32, now(), limit], |r| {
            Ok(Notice {
                id: r.get(0)?,
                created: r.get(1)?,
                expires: r.get(2)?,
                level: r.get(3)?,
                title: r.get(4)?,
                body: r.get(5)?,
                title_en: r.get(6)?,
                body_en: r.get(7)?,
            })
        })?;
        rows.collect()
    }
}

pub struct DeviceRow {
    pub id: u32,
    pub created: i64,
    pub last_seen: i64,
    /// Reason, when the device is blocked.
    pub blocked: Option<String>,
}

impl Registry {

    /// Whether `pubkey` already has an ID.
    pub fn is_known(&self, pubkey: &[u8; 32]) -> bool {
        self.db
            .lock()
            .unwrap()
            .query_row("SELECT 1 FROM devices WHERE pubkey = ?1", params![pubkey.as_slice()], |_| Ok(()))
            .optional()
            .ok()
            .flatten()
            .is_some()
    }

    /// Return the ID bound to `pubkey`, allocating a new random one if needed.
    pub fn id_for(&self, pubkey: &[u8; 32]) -> rusqlite::Result<u32> {
        let db = self.db.lock().unwrap();
        if let Some(id) = db
            .query_row("SELECT id FROM devices WHERE pubkey = ?1", params![pubkey.as_slice()], |r| r.get::<_, u32>(0))
            .optional()?
        {
            db.execute("UPDATE devices SET last_seen = ?1 WHERE id = ?2", params![now(), id])?;
            return Ok(id);
        }
        let mut rng = rand::thread_rng();
        loop {
            let id: u32 = rng.gen_range(100_000_000..1_000_000_000);
            let inserted = db.execute(
                "INSERT OR IGNORE INTO devices (id, pubkey, created, last_seen) VALUES (?1, ?2, ?3, ?3)",
                params![id, pubkey.as_slice(), now()],
            )?;
            if inserted == 1 {
                return Ok(id);
            }
        }
    }

    pub fn touch(&self, id: u32) -> rusqlite::Result<()> {
        self.db
            .lock()
            .unwrap()
            .execute("UPDATE devices SET last_seen = ?1 WHERE id = ?2", params![now(), id])
            .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_ids() {
        let r = Registry::open(":memory:").unwrap();
        let a = r.id_for(&[1; 32]).unwrap();
        let b = r.id_for(&[2; 32]).unwrap();
        assert_ne!(a, b);
        assert_eq!(a, r.id_for(&[1; 32]).unwrap());
        assert!((100_000_000..1_000_000_000).contains(&a));
    }

    #[test]
    fn blocking() {
        let r = Registry::open(":memory:").unwrap();
        let a = r.id_for(&[1; 32]).unwrap();
        assert!(!r.is_blocked(a));
        r.block(a, "abuse").unwrap();
        assert!(r.is_blocked(a));
        assert_eq!(r.counts().unwrap(), [1, 1, 1, 1, 1]);
        let rows = r.list(None, 10).unwrap();
        assert_eq!(rows[0].blocked.as_deref(), Some("abuse"));
        assert_eq!(r.list(Some(&a.to_string()[..3]), 10).unwrap().len(), 1);
        r.unblock(a).unwrap();
        assert!(!r.is_blocked(a));
    }

    #[test]
    fn notices() {
        let r = Registry::open(":memory:").unwrap();
        let n = |title: &str, expires| Notice {
            id: 0, created: 0, expires, level: "info".into(), title: title.into(), body: "b".into(),
            title_en: String::new(), body_en: String::new(),
        };
        let a = r.add_notice(&n("live", None)).unwrap();
        r.add_notice(&n("expired", Some(1))).unwrap();
        assert_eq!(r.notices(true, 10).unwrap().len(), 1);
        assert_eq!(r.notices(false, 10).unwrap().len(), 2);
        assert!(r.delete_notice(a).unwrap());
        assert!(r.notices(true, 10).unwrap().is_empty());
    }
}
