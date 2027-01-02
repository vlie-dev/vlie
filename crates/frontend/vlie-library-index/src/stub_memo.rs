// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The process-wide memo of decoded class stubs (`SPC-0170`), bounded in two
//! generations for each shard, and the eviction of cold archives from it.

use std::sync::{Arc, OnceLock, Weak};
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use rustc_hash::FxHashMap;
use smol_str::SmolStr;

use vlie_binary_declarations::class_stub::ClassStub;

/// Number of lock shards in the process-global parsed-stub memo (power of two).
pub const STUB_MEMO_SHARDS: usize = 16;

/// Maximum entries per generation in each shard (`16 * 2 * 256 = 8,192` stubs
/// maximum across both active and previous generations).
const STUB_MEMO_SHARD_CAP: usize = 256;

/// A decoded stub, and whether the disk cache holds it or has it queued. A
/// symbol index build leaves the stubs it parses unstored, for the first
/// lookup of a class to store.
#[derive(Clone)]
pub struct Decoded {
    pub stub: Arc<ClassStub>,
    pub stored: bool,
}

/// One shard of the bounded two-generation in-memory stub cache.
#[derive(Default)]
pub struct StubMemoShard {
    current: FxHashMap<[u8; 16], FxHashMap<SmolStr, Decoded>>,
    previous: FxHashMap<[u8; 16], FxHashMap<SmolStr, Decoded>>,
    current_len: usize,
    /// When a stub of each archive in the memo was last read or decoded.
    used: FxHashMap<[u8; 16], Instant>,
}

impl StubMemoShard {
    /// Observe the archive use times retained by the memo.
    pub fn use_times(&self) -> &FxHashMap<[u8; 16], Instant> {
        &self.used
    }

    pub fn get(&mut self, jar_hash: [u8; 16], path_str: &str) -> Option<Decoded> {
        if let Some(decoded) = self
            .current
            .get(&jar_hash)
            .and_then(|entries| entries.get(path_str))
            .cloned()
        {
            self.used.insert(jar_hash, Instant::now());
            return Some(decoded);
        }
        let promoted = self
            .previous
            .get(&jar_hash)
            .and_then(|entries| entries.get(path_str))
            .cloned()?;
        self.insert_with_cap(jar_hash, path_str, promoted.clone(), STUB_MEMO_SHARD_CAP);
        Some(promoted)
    }

    pub fn insert_with_cap(
        &mut self,
        jar_hash: [u8; 16],
        path_str: &str,
        decoded: Decoded,
        cap: usize,
    ) {
        if let Some(held) = self
            .current
            .get_mut(&jar_hash)
            .and_then(|entries| entries.get_mut(path_str))
        {
            held.stored |= decoded.stored;
            self.used.insert(jar_hash, Instant::now());
            return;
        }
        if self.current_len >= cap {
            self.previous = std::mem::take(&mut self.current);
            self.current_len = 0;
            let kept = &self.previous;
            self.used.retain(|jar, _| kept.contains_key(jar));
        }
        self.used.insert(jar_hash, Instant::now());
        self.current
            .entry(jar_hash)
            .or_default()
            .insert(SmolStr::new(path_str), decoded);
        self.current_len += 1;
    }
}

/// Per-key single-flight lock registry that removes each entry as soon as
/// its last [`Flight`] drops, including during unwinding.
pub struct FlightRegistry<K: Eq + std::hash::Hash> {
    entries: Mutex<FxHashMap<K, Weak<Mutex<()>>>>,
}

impl<K: Eq + std::hash::Hash> Default for FlightRegistry<K> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: Eq + std::hash::Hash> FlightRegistry<K> {
    /// Create an empty single-flight registry.
    pub fn new() -> Self {
        Self {
            entries: Mutex::new(FxHashMap::default()),
        }
    }

    /// Number of currently tracked flight keys.
    pub fn len(&self) -> usize {
        self.entries.lock().len()
    }

    /// Whether no flight keys are currently tracked.
    pub fn is_empty(&self) -> bool {
        self.entries.lock().is_empty()
    }

    /// Acquire or share the single-flight lock for `key`.
    pub fn flight(&self, key: K) -> Flight<'_, K>
    where
        K: Clone,
    {
        let lock = {
            let mut held = self.entries.lock();
            let entry = held.entry(key.clone()).or_default();
            entry.upgrade().unwrap_or_else(|| {
                let lock = Arc::new(Mutex::new(()));
                *entry = Arc::downgrade(&lock);
                lock
            })
        };
        Flight {
            lock,
            _registration: Registration {
                entries: &self.entries,
                key,
            },
        }
    }
}

/// Fields drop in declaration order. Release the strong reference before
/// checking the weak entry, including when several callers unwind at once.
pub struct Flight<'a, K: Eq + std::hash::Hash = ([u8; 16], SmolStr)> {
    lock: Arc<Mutex<()>>,
    _registration: Registration<'a, K>,
}

impl<K: Eq + std::hash::Hash> Flight<'_, K> {
    /// Whether two callers share the same in-flight decode lock.
    pub fn shares_lock(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.lock, &other.lock)
    }

    pub fn lock(&self) -> parking_lot::MutexGuard<'_, ()> {
        self.lock.lock()
    }
}

struct Registration<'a, K: Eq + std::hash::Hash> {
    entries: &'a Mutex<FxHashMap<K, Weak<Mutex<()>>>>,
    key: K,
}

impl<K: Eq + std::hash::Hash> Drop for Registration<'_, K> {
    fn drop(&mut self) {
        let mut entries = self.entries.lock();
        // Another caller may have already installed a new lock for this key.
        if entries
            .get(&self.key)
            .is_some_and(|weak| weak.strong_count() == 0)
        {
            entries.remove(&self.key);
        }
    }
}

/// Sharded bounded in-memory memo for decoded [`ClassStub`]s keyed by
/// `(jar_hash, class_path)` — the same immutable content key as the disk cache.
pub struct StubMemo {
    shards: [Mutex<StubMemoShard>; STUB_MEMO_SHARDS],
    flights: [FlightRegistry<([u8; 16], SmolStr)>; STUB_MEMO_SHARDS],
}

impl Default for StubMemo {
    fn default() -> Self {
        Self::new()
    }
}

impl StubMemo {
    pub fn new() -> Self {
        Self {
            shards: std::array::from_fn(|_| Mutex::new(StubMemoShard::default())),
            flights: std::array::from_fn(|_| FlightRegistry::new()),
        }
    }

    pub fn shard_index(jar_hash: &[u8; 16], path_str: &str) -> usize {
        use std::hash::{Hash, Hasher};
        let mut h = rustc_hash::FxHasher::default();
        jar_hash.hash(&mut h);
        path_str.hash(&mut h);
        (h.finish() as usize) & (STUB_MEMO_SHARDS - 1)
    }

    pub fn get(&self, jar_hash: [u8; 16], path_str: &str) -> Option<Decoded> {
        let idx = Self::shard_index(&jar_hash, path_str);
        self.shards[idx].lock().get(jar_hash, path_str)
    }

    /// One lock per class being decoded, held independently of the shard's
    /// bounded memo. Weak entries expire even if a decoder unwinds.
    pub fn flight(&self, jar_hash: [u8; 16], path_str: &str) -> Flight<'_> {
        let idx = Self::shard_index(&jar_hash, path_str);
        self.flights[idx].flight((jar_hash, SmolStr::new(path_str)))
    }

    pub fn insert(&self, jar_hash: [u8; 16], path_str: &str, decoded: Decoded) {
        let idx = Self::shard_index(&jar_hash, path_str);
        self.shards[idx]
            .lock()
            .insert_with_cap(jar_hash, path_str, decoded, STUB_MEMO_SHARD_CAP);
    }

    pub fn size(&self) -> usize {
        self.shards
            .iter()
            .map(|shard| {
                let shard = shard.lock();
                shard.current_len
                    + shard
                        .previous
                        .values()
                        .map(|entries| entries.len())
                        .sum::<usize>()
            })
            .sum()
    }

    pub fn clear(&self) {
        for shard in &self.shards {
            let mut shard = shard.lock();
            let current = std::mem::take(&mut shard.current);
            let previous = std::mem::take(&mut shard.previous);
            shard.current_len = 0;
            shard.used = FxHashMap::default();
            drop(shard);
            drop((current, previous));
        }
    }

    /// Drop every stub of the archives nothing has read for `unused`, and
    /// return how many stubs that was.
    pub fn evict_cold(&self, unused: Duration, now: Instant) -> usize {
        // An archive's classes are spread over the shards, so it is cold only
        // if it is cold in all of them. Every shard stays locked until the
        // cold ones are gone, so no read falls between the two. Nothing else
        // holds two shards, and this takes them in one order.
        let mut shards: Vec<_> = self.shards.iter().map(Mutex::lock).collect();
        let mut used: FxHashMap<[u8; 16], Instant> = FxHashMap::default();
        for shard in &shards {
            for (&jar, &at) in &shard.used {
                let latest = used.entry(jar).or_insert(at);
                *latest = (*latest).max(at);
            }
        }
        used.retain(|_, at| now.saturating_duration_since(*at) >= unused);
        let mut evicted = 0;
        let mut removed = Vec::new();
        for shard in &mut shards {
            let shard = &mut **shard;
            for jar in used.keys() {
                shard.used.remove(jar);
                if let Some(entries) = shard.current.remove(jar) {
                    shard.current_len -= entries.len();
                    evicted += entries.len();
                    removed.push(entries);
                }
                if let Some(entries) = shard.previous.remove(jar) {
                    evicted += entries.len();
                    removed.push(entries);
                }
            }
        }
        drop(shards);
        evicted
    }
}

pub fn stub_memo() -> &'static StubMemo {
    static MEMO: OnceLock<StubMemo> = OnceLock::new();
    MEMO.get_or_init(StubMemo::new)
}

/// Number of entries in the process-wide decoded stub memo.
pub fn stub_memo_size() -> usize {
    stub_memo().size()
}

/// Release decoded stub cache entries while preserving in-flight decodes.
pub fn clear_stub_memo() {
    stub_memo().clear();
}

/// Drop the decoded stubs of the archives nothing has read for `unused`,
/// and return how many stubs that was. A zero duration drops every archive.
pub fn evict_cold_stub_archives(unused: Duration) -> usize {
    stub_memo().evict_cold(unused, Instant::now())
}
