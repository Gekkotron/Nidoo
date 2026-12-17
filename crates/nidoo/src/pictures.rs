//! The latest picture of each camera or image entity, kept in memory.
//!
//! The store is capped by the bytes it holds: past [`MAX_TOTAL_BYTES`] the least recently used
//! pictures are dropped (a read counts as a use), so a flood of entities cannot grow it
//! without bound.

use std::collections::HashMap;
use std::sync::Mutex;

use bytes::Bytes;

/// The most a picture may weigh, received or fetched.
pub const MAX_PICTURE_BYTES: usize = 5 * 1024 * 1024;

/// The most the store holds in all; the least recently used pictures go first.
pub const MAX_TOTAL_BYTES: usize = 64 * 1024 * 1024;

/// What the hub knows about an entity's picture.
#[derive(Clone, Debug)]
pub enum Picture {
    Bytes { content_type: String, body: Bytes },
    Url(String),
}

impl Picture {
    /// What the picture costs the store.
    fn weight(&self) -> usize {
        match self {
            Picture::Bytes { content_type, body } => body.len() + content_type.len(),
            Picture::Url(url) => url.len(),
        }
    }
}

#[derive(Debug)]
struct Entry {
    picture: Picture,
    /// The logical time of the last put or get; the smallest is evicted first.
    used: u64,
}

#[derive(Debug, Default)]
struct Inner {
    entries: HashMap<String, Entry>,
    bytes: usize,
    clock: u64,
}

#[derive(Debug)]
pub struct Pictures {
    inner: Mutex<Inner>,
    cap: usize,
}

impl Default for Pictures {
    fn default() -> Self {
        Self::with_cap(MAX_TOTAL_BYTES)
    }
}

impl Pictures {
    pub fn new() -> Self {
        Self::default()
    }

    /// A store holding at most `cap` bytes.
    pub fn with_cap(cap: usize) -> Self {
        Self {
            inner: Mutex::new(Inner::default()),
            cap,
        }
    }

    pub fn put(&self, id: &str, picture: Picture) {
        let mut inner = self.lock();
        inner.clock += 1;
        let used = inner.clock;
        inner.bytes += picture.weight();
        if let Some(old) = inner.entries.insert(id.to_owned(), Entry { picture, used }) {
            inner.bytes -= old.picture.weight();
        }
        while inner.bytes > self.cap {
            let Some(oldest) = inner
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.used)
                .map(|(id, _)| id.clone())
            else {
                break;
            };
            if let Some(gone) = inner.entries.remove(&oldest) {
                inner.bytes -= gone.picture.weight();
            }
        }
    }

    pub fn get(&self, id: &str) -> Option<Picture> {
        let mut inner = self.lock();
        inner.clock += 1;
        let used = inner.clock;
        let entry = inner.entries.get_mut(id)?;
        entry.used = used;
        Some(entry.picture.clone())
    }

    pub fn clear(&self, id: &str) {
        let mut inner = self.lock();
        if let Some(gone) = inner.entries.remove(id) {
            inner.bytes -= gone.picture.weight();
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pic(len: usize) -> Picture {
        Picture::Bytes {
            content_type: String::new(),
            body: Bytes::from(vec![0u8; len]),
        }
    }

    #[test]
    fn evicts_the_least_recently_put_over_the_cap() {
        let store = Pictures::with_cap(250);
        store.put("a", pic(100));
        store.put("b", pic(100));
        store.put("c", pic(100));
        assert!(store.get("a").is_none());
        assert!(store.get("b").is_some());
        assert!(store.get("c").is_some());
    }

    #[test]
    fn a_read_keeps_a_picture_alive() {
        let store = Pictures::with_cap(250);
        store.put("a", pic(100));
        store.put("b", pic(100));
        assert!(store.get("a").is_some());
        store.put("c", pic(100));
        assert!(store.get("a").is_some());
        assert!(store.get("b").is_none());
    }

    #[test]
    fn replacing_and_clearing_free_their_bytes() {
        let store = Pictures::with_cap(250);
        store.put("a", pic(200));
        store.put("a", pic(100));
        store.put("b", pic(100));
        assert!(store.get("a").is_some() && store.get("b").is_some());
        store.clear("a");
        store.put("c", pic(100));
        assert!(store.get("b").is_some() && store.get("c").is_some());
    }

    #[test]
    fn an_urls_cost_counts_too() {
        let store = Pictures::with_cap(10);
        store.put("a", Picture::Url("http://x/aaaaaaaa".into()));
        store.put("b", Picture::Url("http://x/bbbbbbbb".into()));
        assert!(store.get("a").is_none() && store.get("b").is_none());
    }
}
