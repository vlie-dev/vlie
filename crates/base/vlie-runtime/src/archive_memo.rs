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

    /// Hold a memo slot while using it, preventing eviction.
    pub fn lease(&self, key: K) -> Lease<'_, K, V> {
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
        lease.get_or_init_if(build, retain)
    }

    /// Current number of slots, including active slots.
    pub fn slot_count(&self) -> usize {
        self.slots.lock().len()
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

/// An active memo slot that releases its capacity allowance on drop.
pub struct Lease<'a, K: Eq + Hash, V> {
    // Fields drop in declaration order. The cleanup must see the slot
    // without the lease's reference, including when multiple callers unwind.
    slot: Arc<Slot<V>>,
    _cleanup: Cleanup<'a, K, V>,
}

impl<K: Eq + Hash, V> Lease<'_, K, V> {
    /// Whether this lease and another own the same memo slot.
    pub fn shares_slot_with(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.slot, &other.slot)
    }

    /// Build or retrieve the value held by this lease.
    pub fn get_or_init_if(&self, build: impl FnOnce() -> V, retain: impl FnOnce(&V) -> bool) -> V
    where
        V: Clone,
    {
        self.slot.get_or_init_if(build, retain)
    }
}

struct Cleanup<'a, K: Eq + Hash, V>(&'a ArchiveMemo<K, V>);

impl<K: Eq + Hash, V> Drop for Cleanup<'_, K, V> {
    fn drop(&mut self) {
        self.0.trim();
    }
}
