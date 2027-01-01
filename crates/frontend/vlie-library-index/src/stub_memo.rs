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
const STUB_MEMO_SHARDS: usize = 16;

/// Maximum entries per generation in each shard (`16 * 2 * 256 = 8,192` stubs
/// maximum across both active and previous generations).
const STUB_MEMO_SHARD_CAP: usize = 256;

/// A decoded stub, and whether the disk cache holds it or has it queued. A
/// symbol index build leaves the stubs it parses unstored, for the first
/// lookup of a class to store.
#[derive(Clone)]
pub(crate) struct Decoded {
    pub(crate) stub: Arc<ClassStub>,
    pub(crate) stored: bool,
}

/// One shard of the bounded two-generation in-memory stub cache.
#[derive(Default)]
struct StubMemoShard {
    current: FxHashMap<[u8; 16], FxHashMap<SmolStr, Decoded>>,
    previous: FxHashMap<[u8; 16], FxHashMap<SmolStr, Decoded>>,
    current_len: usize,
    /// When a stub of each archive in the memo was last read or decoded.
    used: FxHashMap<[u8; 16], Instant>,
    flights: FxHashMap<([u8; 16], SmolStr), Weak<Mutex<()>>>,
}

impl StubMemoShard {
    fn get(&mut self, jar_hash: [u8; 16], path_str: &str) -> Option<Decoded> {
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

    fn insert_with_cap(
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

/// Fields drop in declaration order. Release the strong reference before
/// checking the weak entry, including when several callers unwind at once.
pub(crate) struct Flight<'a> {
    lock: Arc<Mutex<()>>,
    _registration: Registration<'a>,
}

impl Flight<'_> {
    pub(crate) fn lock(&self) -> parking_lot::MutexGuard<'_, ()> {
        self.lock.lock()
    }
}

struct Registration<'a> {
    shard: &'a Mutex<StubMemoShard>,
    key: ([u8; 16], SmolStr),
}

impl Drop for Registration<'_> {
    fn drop(&mut self) {
        let mut shard = self.shard.lock();
        // Another caller may have already installed a new lock for this key.
        if shard
            .flights
            .get(&self.key)
            .is_some_and(|weak| weak.strong_count() == 0)
        {
            shard.flights.remove(&self.key);
        }
    }
}

/// Sharded bounded in-memory memo for decoded [`ClassStub`]s keyed by
/// `(jar_hash, class_path)` — the same immutable content key as the disk cache.
pub(crate) struct StubMemo {
    shards: [Mutex<StubMemoShard>; STUB_MEMO_SHARDS],
}

impl StubMemo {
    fn new() -> Self {
        Self {
            shards: std::array::from_fn(|_| Mutex::new(StubMemoShard::default())),
        }
    }

    fn shard_index(jar_hash: &[u8; 16], path_str: &str) -> usize {
        use std::hash::{Hash, Hasher};
        let mut h = rustc_hash::FxHasher::default();
        jar_hash.hash(&mut h);
        path_str.hash(&mut h);
        (h.finish() as usize) & (STUB_MEMO_SHARDS - 1)
    }

    pub(crate) fn get(&self, jar_hash: [u8; 16], path_str: &str) -> Option<Decoded> {
        let idx = Self::shard_index(&jar_hash, path_str);
        self.shards[idx].lock().get(jar_hash, path_str)
    }

    /// One lock per class being decoded, held independently of the shard's
    /// bounded memo. Weak entries expire even if a decoder unwinds.
    pub(crate) fn flight(&self, jar_hash: [u8; 16], path_str: &str) -> Flight<'_> {
        let shard = &self.shards[Self::shard_index(&jar_hash, path_str)];
        let key = (jar_hash, SmolStr::new(path_str));
        let lock = {
            let mut held = shard.lock();
            let entry = held.flights.entry(key.clone()).or_default();
            entry.upgrade().unwrap_or_else(|| {
                let lock = Arc::new(Mutex::new(()));
                *entry = Arc::downgrade(&lock);
                lock
            })
        };
        Flight {
            lock,
            _registration: Registration { shard, key },
        }
    }

    pub(crate) fn insert(&self, jar_hash: [u8; 16], path_str: &str, decoded: Decoded) {
        let idx = Self::shard_index(&jar_hash, path_str);
        self.shards[idx]
            .lock()
            .insert_with_cap(jar_hash, path_str, decoded, STUB_MEMO_SHARD_CAP);
    }

    fn size(&self) -> usize {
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

    fn clear(&self) {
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
    fn evict_cold(&self, unused: Duration, now: Instant) -> usize {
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

pub(crate) fn stub_memo() -> &'static StubMemo {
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

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;
    use crate::queries::load_class_stub_cached;
    use crate::queries::tests::{jar_of_classes, minimal_class};

    fn decoded(stub: Arc<ClassStub>) -> Decoded {
        Decoded { stub, stored: true }
    }

    /// The memo learns that a stub it holds unstored was stored, and
    /// remembers it when the stub changes generation or comes in again.
    #[test]
    fn a_stored_stub_stays_stored() {
        let mut shard = StubMemoShard::default();
        let jar = [7; 16];
        let stub = Arc::new(ClassStub::new(SmolStr::new("a")));
        let unstored = Decoded {
            stub: stub.clone(),
            stored: false,
        };
        shard.insert_with_cap(jar, "a.class", unstored.clone(), 1);
        assert!(!shard.get(jar, "a.class").unwrap().stored);
        shard.insert_with_cap(jar, "a.class", decoded(stub.clone()), 1);
        shard.insert_with_cap(jar, "a.class", unstored, 1);
        shard.insert_with_cap(jar, "b.class", decoded(stub), 1);
        assert!(shard.get(jar, "a.class").unwrap().stored);
    }

    #[test]
    fn only_cold_archives_leave_the_stub_memo() {
        let dir = TempDir::new().unwrap();
        let names = ["memo/cold/A", "memo/cold/B", "memo/cold/C"];
        let classes: Vec<_> = names.iter().map(|name| minimal_class(name)).collect();
        let class_paths = names.map(|name| format!("{name}.class"));
        let entries: Vec<_> = class_paths
            .iter()
            .zip(&classes)
            .map(|(path, class)| (path.as_str(), class.as_slice()))
            .collect();
        let (path, hash) = jar_of_classes(dir.path(), &entries);
        let path = path.to_string_lossy();
        // A memo of its own, which no test beside this one reads or clears.
        let memo = StubMemo::new();
        for class_path in &class_paths {
            let stub = load_class_stub_cached(&path, hash, class_path).unwrap();
            memo.insert(hash, class_path, decoded(stub));
        }
        let hour = Duration::from_secs(3600);
        let now = Instant::now();
        assert_eq!(memo.evict_cold(hour, now), 0);
        assert_eq!(memo.size(), 3);
        // A read an hour later keeps the whole archive.
        let idx = StubMemo::shard_index(&hash, "memo/cold/A.class");
        memo.shards[idx].lock().used.insert(hash, now + hour);
        assert_eq!(memo.evict_cold(hour, now + hour), 0);
        assert_eq!(memo.evict_cold(hour, now + hour + hour), 3);
        assert_eq!(memo.size(), 0);
    }

    /// The bounded two-generation stub memo promotes warm entries from the
    /// previous generation and evicts entries older than two generations once
    /// capacity is exceeded (ADR-0874).
    #[test]
    fn stub_memo_shard_promotes_previous_generation_and_bounds_entries() {
        let mut shard = StubMemoShard::default();
        let jar = [7u8; 16];
        let stub = |name: &str| decoded(Arc::new(ClassStub::new(SmolStr::new(name))));

        shard.insert_with_cap(jar, "a.class", stub("a"), 2);
        shard.insert_with_cap(jar, "b.class", stub("b"), 2);
        // Third insert rotates {a, b} into `previous` and places c in `current`.
        shard.insert_with_cap(jar, "c.class", stub("c"), 2);
        assert!(shard.get(jar, "a.class").is_some(), "a promoted to current");
        // Now `current` holds {c, a} (len 2). Next insert rotates {c, a} into
        // `previous`, dropping `b` which was never touched.
        shard.insert_with_cap(jar, "d.class", stub("d"), 2);
        assert!(shard.get(jar, "b.class").is_none(), "unpromoted b evicted");
        assert!(
            shard.get(jar, "c.class").is_some(),
            "c survives in previous"
        );
        assert!(shard.get(jar, "d.class").is_some(), "d present in current");
    }

    #[test]
    fn stub_memo_compaction_preserves_flights_and_clears_both_generations() {
        let memo = StubMemo::new();
        let jar = [7; 16];
        let path = "A.class";
        let index = StubMemo::shard_index(&jar, path);
        let flight = memo.flight(jar, path);
        {
            let mut shard = memo.shards[index].lock();
            for name in ["A.class", "B.class", "C.class"] {
                let stub = decoded(Arc::new(ClassStub::new(SmolStr::new(name))));
                shard.insert_with_cap(jar, name, stub, 2);
            }
        }
        assert_eq!(memo.size(), 3);
        memo.clear();
        assert_eq!(memo.size(), 0);
        assert!(memo.get(jar, path).is_none());
        assert!(Arc::ptr_eq(&flight.lock, &memo.flight(jar, path).lock));
        drop(flight);
        assert!(memo.shards[index].lock().flights.is_empty());
    }

    #[test]
    fn a_read_time_leaves_with_the_last_entry_of_its_archive() {
        let mut shard = StubMemoShard::default();
        let stub = || decoded(Arc::new(ClassStub::new(SmolStr::new("a"))));
        for jar in 0..10u8 {
            shard.insert_with_cap([jar; 16], "a.class", stub(), 1);
        }
        let mut timed: Vec<_> = shard.used.keys().map(|jar| jar[0]).collect();
        timed.sort_unstable();
        assert_eq!(timed, [8, 9], "the current and the previous generation");
    }

    /// A read of a shard the eviction has yet to reach keeps the archive's
    /// entries in the shards it looked at before.
    #[test]
    fn a_read_during_an_eviction_keeps_the_whole_archive() {
        let memo = StubMemo::new();
        let jar = [7; 16];
        let last = STUB_MEMO_SHARDS - 1;
        let in_shard = |idx| {
            (0..)
                .map(|n| format!("A{n}.class"))
                .find(|path| StubMemo::shard_index(&jar, path) == idx)
                .unwrap()
        };
        let (first_path, last_path) = (in_shard(0), in_shard(last));
        for path in [&first_path, &last_path] {
            let stub = decoded(Arc::new(ClassStub::new(SmolStr::new(path))));
            memo.insert(jar, path, stub);
        }
        let hour = Duration::from_secs(3600);
        let now = Instant::now() + hour;
        std::thread::scope(|scope| {
            let mut reading = memo.shards[last].lock();
            let eviction = scope.spawn(|| memo.evict_cold(hour, now));
            // The eviction holds the first shard while it waits for the last.
            while memo.shards[0].try_lock().is_some() {
                std::thread::yield_now();
            }
            reading.used.insert(jar, now);
            drop(reading);
            assert_eq!(eviction.join().unwrap(), 0);
        });
        assert_eq!(memo.size(), 2);
    }
}
