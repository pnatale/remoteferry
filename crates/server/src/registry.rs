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
             );",
        )?;
        Ok(Self { db: Mutex::new(db) })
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
}
