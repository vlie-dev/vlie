// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Entries that wait for their turn, some of which are given up before it
//! comes.

/// A list of waiting entries that stays within a constant factor of those
/// still wanted, though nothing tells it when an entry is given up.
///
/// It looks for the given-up entries when it has doubled since it last did,
/// so a burst of `n` entries looks at fewer than `2n` in all.
pub struct Waiting<T> {
    entries: Vec<T>,
    /// The length a purge never runs below.
    floor: usize,
    /// The length at which the next purge runs.
    purge_at: usize,
}

/// How many times the floor an allocation may hold before a purge that
/// leaves most of it empty gives it back. A smaller one is kept, so entries
/// that come and go one after the other share one allocation.
const KEPT_FLOORS: usize = 4;

/// The share of an allocation, one in this many, that a purge has to fill
/// for a large allocation to be kept.
const KEPT_SHARE: usize = 4;

impl<T> Waiting<T> {
    /// An empty list that holds `floor` entries before it looks for given-up
    /// ones.
    pub fn new(floor: usize) -> Self {
        Self {
            entries: Vec::new(),
            floor,
            purge_at: floor,
        }
    }

    /// Add `entry` behind the ones that wait, first dropping those for which
    /// `is_wanted` is false when the list has doubled since it last did.
    pub fn push(&mut self, entry: T, is_wanted: impl FnMut(&T) -> bool) {
        if self.entries.len() >= self.purge_at {
            self.entries.retain(is_wanted);
            let (length, capacity) = (self.entries.len(), self.entries.capacity());
            if capacity > self.floor.saturating_mul(KEPT_FLOORS)
                && length.saturating_mul(KEPT_SHARE) < capacity
            {
                self.entries.shrink_to_fit();
            }
            self.purge_at = length.saturating_mul(2).max(self.floor);
        }
        self.entries.push(entry);
    }

    /// Every entry in the order it came, given-up ones since the last purge
    /// included. The list is then empty.
    pub fn take(&mut self) -> Vec<T> {
        self.purge_at = self.floor;
        std::mem::take(&mut self.entries)
    }
}
