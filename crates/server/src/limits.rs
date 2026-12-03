//! Sliding-window rate limiter.

use std::{
    collections::{HashMap, VecDeque},
    hash::Hash,
    sync::Mutex,
    time::{Duration, Instant},
};

pub struct RateLimiter<K> {
    max: usize,
    window: Duration,
    hits: Mutex<HashMap<K, VecDeque<Instant>>>,
}

impl<K: Eq + Hash + Copy> RateLimiter<K> {
    pub fn new(max: usize, window: Duration) -> Self {
        Self { max, window, hits: Mutex::new(HashMap::new()) }
    }

    /// Record a hit; returns `false` if the key is over its budget.
    pub fn check(&self, key: K) -> bool {
        let now = Instant::now();
        let mut hits = self.hits.lock().unwrap();
        let q = hits.entry(key).or_default();
        while q.front().is_some_and(|t| now.duration_since(*t) > self.window) {
            q.pop_front();
        }
        if q.len() >= self.max {
            return false;
        }
        q.push_back(now);
        true
    }

    /// `true` if the key has used its whole budget (does not record a hit).
    pub fn is_full(&self, key: K) -> bool {
        let now = Instant::now();
        let hits = self.hits.lock().unwrap();
        hits.get(&key)
            .map(|q| q.iter().filter(|t| now.duration_since(**t) <= self.window).count() >= self.max)
            .unwrap_or(false)
    }

    pub fn cleanup(&self) {
        let now = Instant::now();
        self.hits
            .lock()
            .unwrap()
            .retain(|_, q| q.back().is_some_and(|t| now.duration_since(*t) <= self.window));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits() {
        let l = RateLimiter::new(2, Duration::from_secs(60));
        assert!(l.check(1));
        assert!(l.check(1));
        assert!(!l.check(1));
        assert!(l.check(2));
    }
}
