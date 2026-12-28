// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Compact immutable maps and sets keyed by a 32-bit index.

/// A copyable integer-backed key usable in [`SparseMap`] and [`SparseSet`].
pub trait SparseKey: Copy + Eq {
    /// Returns the sortable 32-bit key representation.
    fn key_u32(self) -> u32;
}

impl<T> SparseKey for la_arena::Idx<T> {
    #[inline]
    fn key_u32(self) -> u32 {
        self.into_raw().into_u32()
    }
}

impl SparseKey for u32 {
    #[inline]
    fn key_u32(self) -> u32 {
        self
    }
}

/// Exact-fit, sorted key-value slice keyed by [`SparseKey`].
///
/// Replaces dense `ArenaMap<ExprId, Option<V>>` vectors and `FxHashMap`s on
/// long-lived `InferenceResult` memos: occupies 16 bytes inline, allocates
/// zero bytes when empty, stores no `None` slots, and has deterministic
/// `PartialEq` for Salsa backdating.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SparseMap<K, V> {
    entries: Box<[(K, V)]>,
}

impl<K, V> Default for SparseMap<K, V> {
    fn default() -> Self {
        Self::empty()
    }
}

impl<K, V> SparseMap<K, V> {
    /// Returns an empty map with no heap allocation.
    #[inline]
    pub fn empty() -> Self {
        Self {
            entries: Box::new([]),
        }
    }

    /// Returns the number of stored entries.
    #[inline]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when the map holds no entries.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Iterates over all `(key, value)` pairs in ascending key order.
    #[inline]
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (K, &V)>
    where
        K: Copy,
    {
        self.entries.iter().map(|(k, v)| (*k, v))
    }

    /// Iterates over all stored values in ascending key order.
    #[inline]
    pub fn values(&self) -> impl ExactSizeIterator<Item = &V> {
        self.entries.iter().map(|(_, v)| v)
    }

    /// Returns the underlying sorted `(key, value)` slice.
    #[inline]
    pub fn as_slice(&self) -> &[(K, V)] {
        &self.entries
    }
}

impl<K: SparseKey, V> SparseMap<K, V> {
    /// Builds a sorted, deduplicated map (keeping the last value for duplicate
    /// keys) from an arbitrary vector of entries.
    pub fn from_entries(mut entries: Vec<(K, V)>) -> Self {
        if entries.is_empty() {
            return Self::empty();
        }
        entries.sort_by_key(|(k, _)| k.key_u32());
        let mut write = 0;
        for read in 0..entries.len() {
            if write > 0 && entries[write - 1].0.key_u32() == entries[read].0.key_u32() {
                entries.swap(write - 1, read);
            } else {
                if write != read {
                    entries.swap(write, read);
                }
                write += 1;
            }
        }
        entries.truncate(write);
        Self {
            entries: entries.into_boxed_slice(),
        }
    }

    /// Looks up `key` by binary search.
    #[inline]
    pub fn get(&self, key: K) -> Option<&V> {
        let needle = key.key_u32();
        self.entries
            .binary_search_by_key(&needle, |(k, _)| k.key_u32())
            .ok()
            .map(|idx| &self.entries[idx].1)
    }

    /// Returns `true` if `key` is present.
    #[inline]
    pub fn contains_key(&self, key: K) -> bool {
        let needle = key.key_u32();
        self.entries
            .binary_search_by_key(&needle, |(k, _)| k.key_u32())
            .is_ok()
    }
}

/// Exact-fit, sorted set of [`SparseKey`] values.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SparseSet<K> {
    keys: Box<[K]>,
}

impl<K> Default for SparseSet<K> {
    fn default() -> Self {
        Self::empty()
    }
}

impl<K> SparseSet<K> {
    /// Returns an empty set with no heap allocation.
    #[inline]
    pub fn empty() -> Self {
        Self { keys: Box::new([]) }
    }

    /// Returns the number of stored keys.
    #[inline]
    pub fn len(&self) -> usize {
        self.keys.len()
    }

    /// Returns `true` when the set holds no keys.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// Iterates over all stored keys in ascending order.
    #[inline]
    pub fn iter(&self) -> impl ExactSizeIterator<Item = K> + '_
    where
        K: Copy,
    {
        self.keys.iter().copied()
    }

    /// Returns the underlying sorted slice of keys.
    #[inline]
    pub fn as_slice(&self) -> &[K] {
        &self.keys
    }
}

impl<K: SparseKey> SparseSet<K> {
    /// Builds a sorted, deduplicated set from an arbitrary vector of keys.
    pub fn from_keys(mut keys: Vec<K>) -> Self {
        if keys.is_empty() {
            return Self::empty();
        }
        keys.sort_by_key(|k| k.key_u32());
        keys.dedup_by_key(|k| k.key_u32());
        Self {
            keys: keys.into_boxed_slice(),
        }
    }

    /// Returns `true` if `key` is in the set.
    #[inline]
    pub fn contains(&self, key: K) -> bool {
        let needle = key.key_u32();
        self.keys
            .binary_search_by_key(&needle, |k| k.key_u32())
            .is_ok()
    }
}
