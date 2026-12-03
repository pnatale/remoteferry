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

pub struct DeviceRow {
    pub id: u32,
    pub created: i64,
    pub last_seen: i64,
    /// Reason, when the device is blocked.
    pub blocked: Option<String>,
}

impl Registry {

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
}
