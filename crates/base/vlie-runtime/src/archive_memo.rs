// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Bounded process-wide memoization of archive-derived values. A caller holds
//! a slot independently of its registry while it reads or decodes an archive.

use std::hash::Hash;
use std::sync::{Arc, OnceLock};

use hashlink::LinkedHashMap;
use parking_lot::Mutex;
use rustc_hash::FxBuildHasher;

type Slots<K, V> = LinkedHashMap<K, Arc<Slot<V>>, FxBuildHasher>;

struct Slot<V> {
    value: OnceLock<V>,
    /// A failed or transient build leaves the value empty. Waiting
    /// callers may build for their own input without sharing that result.
    build: Mutex<()>,
}

impl<V: Clone> Slot<V> {
    fn get_or_init_if(&self, build: impl FnOnce() -> V, retain: impl FnOnce(&V) -> bool) -> V {
        if let Some(value) = self.value.get() {
            return value.clone();
        }
        let _building = self.build.lock();
        if let Some(value) = self.value.get() {
            return value.clone();
        }
        let value = build();
        if retain(&value) {
            // Every writer holds the build lock, and the slot is empty.
            self.value.get_or_init(|| value.clone());
        }
        value
    }
}

/// The capacity counts retained slots, with an allowance for callers still
/// using a slot. The last caller releases that allowance even on unwind.
pub struct ArchiveMemo<K: Eq + Hash, V> {
    capacity: usize,
    slots: Mutex<Slots<K, V>>,
}

impl<K: Eq + Hash, V> ArchiveMemo<K, V> {
    /// Create an empty memo with a maximum retained slot count.
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            slots: Mutex::new(LinkedHashMap::with_hasher(FxBuildHasher)),
        }
    }

    fn lease(&self, key: K) -> Lease<'_, K, V> {
        let slot = {
            let mut slots = self.slots.lock();
            if let Some(slot) = slots.to_back(&key) {
                slot.clone()
            } else {
                let slot = Arc::new(Slot {
                    value: OnceLock::new(),
                    build: Mutex::new(()),
                });
                slots.insert(key, slot.clone());
                slot
            }
        };
        let lease = Lease {
            slot,
            _cleanup: Cleanup(self),
        };
        self.trim();
        lease
    }

    /// Retrieve the result, building it on a miss.
    pub fn get_or_init(&self, key: K, build: impl FnOnce() -> V) -> V
    where
        V: Clone,
    {
        self.get_or_init_if(key, build, |_| true)
    }

    /// Retrieve the result and publish it only when it belongs to its key.
    /// A transient result goes to its builder alone; a waiting caller
    /// can build using its own input. The registry lock is never held
    /// during the build or the admission decision.
    pub fn get_or_init_if(
        &self,
        key: K,
        build: impl FnOnce() -> V,
        retain: impl FnOnce(&V) -> bool,
    ) -> V
    where
        V: Clone,
    {
        let lease = self.lease(key);
        lease.slot.get_or_init_if(build, retain)
    }

    fn trim(&self) {
        let mut removed = Vec::new();
        let mut slots = self.slots.lock();
        while slots.len() > self.capacity {
            let mut cursor = slots.cursor_front_mut();
            // Only the map holds an idle slot. Skip any active leases.
            while cursor
                .current()
                .is_some_and(|(_, slot)| Arc::strong_count(slot) > 1)
            {
                cursor.move_next();
            }
            let Ok(entry) = cursor.current_entry() else {
                break;
            };
            removed.push(entry.remove_entry());
        }
        drop(slots);
        // Free keys and large indexes outside the registry lock.
        drop(removed);
    }
}

struct Lease<'a, K: Eq + Hash, V> {
    // Fields drop in declaration order. The cleanup must see the slot
    // without the lease's reference, including when multiple callers unwind.
    slot: Arc<Slot<V>>,
    _cleanup: Cleanup<'a, K, V>,
}

struct Cleanup<'a, K: Eq + Hash, V>(&'a ArchiveMemo<K, V>);

impl<K: Eq + Hash, V> Drop for Cleanup<'_, K, V> {
    fn drop(&mut self) {
        self.0.trim();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archive_memo_evicts_the_oldest_idle_slot() {
        #[derive(PartialEq, Eq, Hash)]
        struct Key(u32);

        let memo = ArchiveMemo::new(2);
        let lookup = |id| memo.get_or_init(Key(id), || Arc::new(id));
        let first = lookup(1);
        let second = lookup(2);
        assert!(Arc::ptr_eq(&first, &lookup(1)));
        lookup(3);
        assert!(Arc::ptr_eq(&first, &lookup(1)));
        assert!(!Arc::ptr_eq(&second, &lookup(2)));

        // Make the oldest slot active. Eviction must skip it and
        // remove the next idle entry without cloning either key.
        let pinned = memo.lease(Key(1));
        let idle = lookup(2);
        lookup(3);
        assert!(Arc::ptr_eq(&first, &lookup(1)));
        assert!(!Arc::ptr_eq(&idle, &lookup(2)));
        drop(pinned);
        assert_eq!(memo.slots.lock().len(), 2);
    }

    #[test]
    fn archive_memo_preserves_active_slots_at_capacity() {
        let memo: ArchiveMemo<u32, u32> = ArchiveMemo::new(1);
        let active = memo.lease(1);
        let other = memo.lease(2);
        assert_eq!(memo.slots.lock().len(), 2);
        let same = memo.lease(1);
        assert!(Arc::ptr_eq(&active.slot, &same.slot));
        drop(other);
        assert_eq!(memo.slots.lock().len(), 1);
        assert!(Arc::ptr_eq(&active.slot, &memo.lease(1).slot));
        drop(same);
        drop(active);
        assert_eq!(memo.slots.lock().len(), 1);
    }

    #[test]
    fn archive_memo_shares_concurrent_misses_under_eviction_pressure() {
        use std::sync::Barrier;
        let memo: ArchiveMemo<u32, Arc<u32>> = ArchiveMemo::new(1);
        let started = Barrier::new(2);
        let joined = Barrier::new(2);
        std::thread::scope(|scope| {
            let first = scope.spawn(|| {
                memo.get_or_init(1, || {
                    started.wait();
                    joined.wait();
                    Arc::new(7)
                })
            });
            started.wait();
            let other = memo.lease(2);
            let same = scope.spawn(|| {
                let lease = memo.lease(1);
                joined.wait();
                lease
                    .slot
                    .get_or_init_if(|| panic!("duplicate archive build"), |_| true)
            });
            assert!(Arc::ptr_eq(&first.join().unwrap(), &same.join().unwrap()));
            drop(other);
        });
        assert_eq!(memo.slots.lock().len(), 1);
    }

    #[test]
    fn archive_memo_does_not_share_another_callers_transient_result() {
        let memo = ArchiveMemo::new(1);
        // Another caller still holds its slot after building a transient
        // value. It must not be visible to the next caller of the key.
        let first = memo.lease(1);
        assert_eq!(first.slot.get_or_init_if(|| 2, |_| false), 2);
        assert_eq!(memo.get_or_init_if(1, || 3, |value| *value == 3), 3);
        assert_eq!(memo.get_or_init(1, || 4), 3);
    }

    #[test]
    fn archive_memo_does_not_retain_a_transient_result() {
        let memo = ArchiveMemo::new(1);
        assert_eq!(memo.get_or_init_if(1, || 2, |_| false), 2);
        assert_eq!(memo.get_or_init(1, || 3), 3);
    }

    #[test]
    fn archive_memo_unwind_releases_the_capacity_allowance() {
        let memo = ArchiveMemo::new(1);
        let active = memo.lease(1);
        let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            memo.get_or_init(2, || -> u32 { panic!("archive read unwound") });
        }));
        assert!(failed.is_err());
        assert_eq!(memo.slots.lock().len(), 1);
        assert_eq!(memo.get_or_init(2, || 2), 2);
        drop(active);
        assert_eq!(memo.slots.lock().len(), 1);
    }
}
