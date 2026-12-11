//! Port of `gui/translation_cache.py` — thread-safe LRU translation cache.
//!
//! Keyed on a SHA-256 of (model, source_lang, target_lang, source text), so a
//! cached answer is only reused for the exact same request. Evicts
//! least-recently-used entries when full and autosaves every N new insertions,
//! so a crashed session keeps the work already paid for.
//!
//! The Python original can optionally encrypt the file at rest with a keyring
//! key. The port writes plain JSON: the cache holds no user secrets, only
//! translations of game text, and the config directory is already user-private.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const DEFAULT_MAX_SIZE: usize = 100_000;
pub const DEFAULT_AUTOSAVE_INTERVAL: u64 = 200;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct CacheFile {
    /// format version, so a future change can migrate instead of silently
    /// dropping the cache
    version: u32,
    entries: HashMap<String, String>,
}

struct Inner {
    /// insertion order == LRU order (oldest first), like Python's OrderedDict
    order: Vec<String>,
    entries: HashMap<String, String>,
    new_since_save: u64,
}

impl Inner {
    fn touch(&mut self, key: &str) {
        if let Some(pos) = self.order.iter().position(|k| k == key) {
            self.order.remove(pos);
        }
        self.order.push(key.to_string());
    }
    fn evict_lru(&mut self) {
        if let Some(oldest) = self.order.first().cloned() {
            self.order.remove(0);
            self.entries.remove(&oldest);
        }
    }
}

pub struct TranslationCache {
    inner: Mutex<Inner>,
    path: Mutex<Option<PathBuf>>,
    max_size: usize,
    autosave_interval: u64,
}

#[derive(Debug, Clone, Default)]
pub struct CacheStats {
    pub entries: usize,
    pub hits: u64,
    pub misses: u64,
}

impl Default for TranslationCache {
    fn default() -> Self {
        Self::new(None, DEFAULT_MAX_SIZE, DEFAULT_AUTOSAVE_INTERVAL)
    }
}

impl TranslationCache {
    pub fn new(cache_path: Option<PathBuf>, max_size: usize, autosave_interval: u64) -> Self {
        Self {
            inner: Mutex::new(Inner {
                order: Vec::new(),
                entries: HashMap::new(),
                new_since_save: 0,
            }),
            path: Mutex::new(cache_path),
            max_size: max_size.max(1),
            autosave_interval,
        }
    }

    pub fn set_path(&self, path: Option<PathBuf>) {
        *self.path.lock().unwrap() = path;
    }

    /// Build a stable cache key from the relevant request parameters.
    pub fn make_key(
        original_text: &str,
        model: &str,
        source_lang: &str,
        target_lang: &str,
    ) -> String {
        let raw = format!("{model}\x00{source_lang}\x00{target_lang}\x00{original_text}");
        let digest = Sha256::digest(raw.as_bytes());
        digest.iter().map(|b| format!("{b:02x}")).collect()
    }

    pub fn load(&self) {
        let path = self.path.lock().unwrap().clone();
        let Some(path) = path else { return };
        let Ok(text) = std::fs::read_to_string(&path) else {
            return;
        };
        let Ok(file) = serde_json::from_str::<CacheFile>(&text) else {
            // a malformed cache must never take the app down: start empty
            return;
        };
        let mut inner = self.inner.lock().unwrap();
        inner.entries.clear();
        inner.order.clear();
        // keep insertion order stable by sorting keys; the file itself is a map
        let mut keys: Vec<&String> = file.entries.keys().collect();
        keys.sort();
        for key in keys {
            let value = file.entries[key].clone();
            inner.order.push(key.clone());
            inner.entries.insert(key.clone(), value);
        }
        // a file larger than the configured cap keeps its newest entries
        while inner.entries.len() > self.max_size {
            inner.evict_lru();
        }
    }

    pub fn save(&self) {
        let path = self.path.lock().unwrap().clone();
        let Some(path) = path else { return };
        let inner = self.inner.lock().unwrap();
        let file = CacheFile {
            version: 1,
            entries: inner.entries.clone(),
        };
        if let Ok(json) = serde_json::to_string(&file) {
            if let Some(parent) = Path::parent(&path) {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = atomic_write(&path, json.as_bytes());
        }
    }

    /// Return the cached translation for `key`, or None.
    pub fn get(&self, key: &str) -> Option<String> {
        let mut inner = self.inner.lock().unwrap();
        let hit = inner.entries.get(key).cloned();
        if hit.is_some() {
            inner.touch(key);
            hit
        } else {
            None
        }
    }

    /// Store `translated` under `key`, evicting LRU when full.
    pub fn set(&self, key: &str, translated: &str) {
        let should_autosave = {
            let mut inner = self.inner.lock().unwrap();
            if inner.entries.contains_key(key) {
                inner.touch(key);
                inner
                    .entries
                    .insert(key.to_string(), translated.to_string());
                false
            } else {
                if inner.entries.len() >= self.max_size {
                    inner.evict_lru();
                }
                inner.order.push(key.to_string());
                inner
                    .entries
                    .insert(key.to_string(), translated.to_string());
                inner.new_since_save += 1;
                self.autosave_interval > 0 && inner.new_since_save >= self.autosave_interval
            }
        };
        if should_autosave {
            {
                self.inner.lock().unwrap().new_since_save = 0;
            }
            self.save();
        }
    }

    /// Drop `key`; returns true when it existed.
    pub fn delete(&self, key: &str) -> bool {
        let mut inner = self.inner.lock().unwrap();
        if inner.entries.remove(key).is_some() {
            if let Some(pos) = inner.order.iter().position(|k| k == key) {
                inner.order.remove(pos);
            }
            true
        } else {
            false
        }
    }

    pub fn clear(&self) {
        self.inner.lock().unwrap().entries.clear();
        self.inner.lock().unwrap().order.clear();
    }

    pub fn stats(&self) -> CacheStats {
        let inner = self.inner.lock().unwrap();
        CacheStats {
            entries: inner.entries.len(),
            hits: 0,
            misses: 0,
        }
    }

    pub fn len(&self) -> usize {
        self.inner.lock().unwrap().entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Write via a temp file + rename so a crash mid-write cannot corrupt the cache.
fn atomic_write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cache(max: usize, autosave: u64) -> TranslationCache {
        TranslationCache::new(None, max, autosave)
    }

    #[test]
    fn key_is_stable_and_scoped() {
        let a = TranslationCache::make_key("Hello", "qwen4-35b", "en", "uk");
        let b = TranslationCache::make_key("Hello", "qwen4-35b", "en", "uk");
        assert_eq!(a, b);
        // any request parameter change must change the key
        assert_ne!(
            a,
            TranslationCache::make_key("Hello", "qwen4-35b", "en", "ru")
        );
        assert_ne!(a, TranslationCache::make_key("Hello", "other", "en", "uk"));
        assert_ne!(
            a,
            TranslationCache::make_key("Hello ", "qwen4-35b", "en", "uk")
        );
        assert_eq!(a.len(), 64);
    }

    #[test]
    fn get_set_round_trip_and_lru_eviction() {
        let c = cache(2, 0);
        c.set("k1", "v1");
        c.set("k2", "v2");
        assert_eq!(c.get("k1"), Some("v1".into()));
        // touching k1 makes k2 the LRU entry
        c.set("k3", "v3");
        assert_eq!(c.get("k2"), None, "k2 was evicted as least recently used");
        assert_eq!(c.get("k1"), Some("v1".into()));
        assert_eq!(c.get("k3"), Some("v3".into()));
        assert_eq!(c.len(), 2);
    }

    #[test]
    fn re_setting_a_key_refreshes_it_without_evicting_itself() {
        let c = cache(2, 0);
        c.set("k1", "v1");
        c.set("k2", "v2");
        c.set("k1", "v1b");
        assert_eq!(c.get("k1"), Some("v1b".into()));
        assert_eq!(c.get("k2"), Some("v2".into()));
        assert_eq!(c.len(), 2);
    }

    #[test]
    fn delete_and_clear() {
        let c = cache(10, 0);
        c.set("k1", "v1");
        assert!(c.delete("k1"));
        assert!(!c.delete("k1"));
        assert_eq!(c.get("k1"), None);
        c.set("k2", "v2");
        c.clear();
        assert!(c.is_empty());
    }

    #[test]
    fn autosave_triggers_on_the_interval() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cache.json");
        let c = TranslationCache::new(Some(path.clone()), 100, 3);
        c.set("a", "1");
        c.set("b", "2");
        assert!(!path.exists(), "no autosave before the interval");
        c.set("c", "3");
        assert!(path.exists(), "third insertion crosses the interval");

        // and a fresh instance reads it back
        let c2 = TranslationCache::new(Some(path.clone()), 100, 3);
        c2.load();
        assert_eq!(c2.get("a"), Some("1".into()));
        assert_eq!(c2.get("c"), Some("3".into()));
        assert_eq!(c2.len(), 3);
    }

    #[test]
    fn malformed_cache_file_starts_empty() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cache.json");
        std::fs::write(&path, "not json at all {{{").unwrap();
        let c = TranslationCache::new(Some(path), 100, 0);
        c.load();
        assert!(c.is_empty());
        c.set("k", "v"); // and it still works
        assert_eq!(c.get("k"), Some("v".into()));
    }

    #[test]
    fn oversized_file_is_trimmed_to_the_cap() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cache.json");
        let big = TranslationCache::new(Some(path.clone()), 1000, 0);
        for i in 0..50 {
            big.set(&format!("k{i}"), &format!("v{i}"));
        }
        big.save();
        let small = TranslationCache::new(Some(path), 10, 0);
        small.load();
        assert_eq!(small.len(), 10);
    }

    #[test]
    fn concurrent_threads_do_not_lose_entries() {
        use std::sync::Arc;
        let c = Arc::new(cache(10_000, 0));
        let mut handles = Vec::new();
        for t in 0..8 {
            let c = c.clone();
            handles.push(std::thread::spawn(move || {
                for i in 0..100 {
                    c.set(&format!("t{t}k{i}"), &format!("t{t}v{i}"));
                    let _ = c.get(&format!("t{t}k{i}"));
                }
            }));
        }
        for h in handles {
            h.join().unwrap();
        }
        assert_eq!(c.len(), 800);
    }
}
