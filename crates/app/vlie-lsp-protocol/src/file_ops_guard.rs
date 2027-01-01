// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Per-connection file-creation guard preventing duplicate or re-entrant
//! file-creation edits (`REQ-9867`).

use std::path::{Path, PathBuf};

use rustc_hash::{FxHashMap, FxHashSet};

/// Maximum number of in-flight file-creation guards retained per connection.
pub const MAX_IN_FLIGHT: usize = 1024;

/// Per-connection guard preventing duplicate or re-entrant file-creation edits.
#[derive(Debug, Default)]
pub struct FileOpsGuard {
    will_create_in_flight: FxHashSet<PathBuf>,
    did_create_in_flight: FxHashMap<PathBuf, u64>,
    next_seed: u64,
}

impl FileOpsGuard {
    /// Marks `canonical` as having a `willCreateFiles` edit in flight.
    pub fn begin_will_create(&mut self, canonical: PathBuf) -> bool {
        if self.will_create_in_flight.len() >= MAX_IN_FLIGHT {
            return false;
        }
        self.will_create_in_flight.insert(canonical)
    }

    /// Completes a `willCreateFiles` guard for `canonical`, returning whether
    /// one was active.
    pub fn finish_will_create(&mut self, canonical: &Path) -> bool {
        self.will_create_in_flight.remove(canonical)
    }

    /// Marks `canonical` as having a `didCreateFiles` seed in flight and
    /// returns its generation token.
    pub fn begin_did_create(&mut self, canonical: PathBuf) -> Option<u64> {
        if self.did_create_in_flight.len() >= MAX_IN_FLIGHT
            || self.did_create_in_flight.contains_key(&canonical)
        {
            return None;
        }
        self.next_seed += 1;
        self.did_create_in_flight.insert(canonical, self.next_seed);
        Some(self.next_seed)
    }

    /// Releases `didCreateFiles` guards matching each `(path, generation)` pair.
    pub fn finish_did_create(&mut self, seeds: &[(PathBuf, u64)]) {
        for (path, generation) in seeds {
            if self.did_create_in_flight.get(path) == Some(generation) {
                self.did_create_in_flight.remove(path);
            }
        }
    }

    /// Removes any pending creation guards at or beneath a deleted `canonical` path.
    pub fn clear_deleted(&mut self, canonical: &Path) {
        self.will_create_in_flight
            .retain(|path| !path.starts_with(canonical));
        self.did_create_in_flight
            .retain(|path, _| !path.starts_with(canonical));
    }
}

/// Internal event emitted when a `workspace/applyEdit` request seeding newly
/// created files has finished.
pub struct SeedFinished(pub Vec<(PathBuf, u64)>);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creation_guard_preserves_pending_paths_and_generations() {
        let path = PathBuf::from("src/New.java");
        let mut guard = FileOpsGuard::default();
        let first = guard.begin_did_create(path.clone()).unwrap();
        guard.clear_deleted(Path::new("src"));
        let second = guard.begin_did_create(path.clone()).unwrap();
        guard.finish_did_create(&[(path.clone(), first)]);
        assert!(guard.begin_did_create(path.clone()).is_none());
        guard.finish_did_create(&[(path.clone(), second)]);
        assert!(guard.begin_did_create(path.clone()).is_some());

        assert!(guard.begin_will_create(path.clone()));
        for index in 1..MAX_IN_FLIGHT {
            let other = PathBuf::from(format!("New{index}.kt"));
            assert!(guard.begin_will_create(other.clone()));
            assert!(guard.begin_did_create(other).is_some());
        }
        let overflow = PathBuf::from("Overflow.kt");
        assert!(!guard.begin_will_create(overflow.clone()));
        assert!(guard.begin_did_create(overflow).is_none());
        assert!(!guard.begin_will_create(path.clone()));
        assert!(guard.begin_did_create(path).is_none());
    }
}
