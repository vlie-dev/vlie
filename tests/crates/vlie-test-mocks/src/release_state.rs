// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! An exclusively accessed in-memory release state substitute.

use std::sync::atomic::{AtomicU64, Ordering};

use parking_lot::Mutex;
use vlie_release_check::{ReleaseStateSession, ReleaseStateStore};

#[derive(Default)]
struct State {
    bytes: Option<Vec<u8>>,
    remaining_writes: Option<usize>,
}

impl ReleaseStateSession for State {
    fn read(&self) -> Option<Vec<u8>> {
        self.bytes.clone()
    }

    fn replace(&mut self, bytes: &[u8]) -> Option<()> {
        if let Some(remaining) = &mut self.remaining_writes {
            *remaining = remaining.checked_sub(1)?;
        }
        self.bytes = Some(bytes.to_vec());
        Some(())
    }
}

/// An in-memory release state store with a nonblocking exclusive session.
/// It can represent open and publication failures without disk access.
#[derive(Default)]
pub struct MemoryReleaseStateStore {
    state: Mutex<State>,
    unavailable: bool,
    attempts: AtomicU64,
}

impl MemoryReleaseStateStore {
    /// A store with an existing persisted record, possibly malformed.
    pub fn with_bytes(bytes: &[u8]) -> Self {
        Self {
            state: Mutex::new(State {
                bytes: Some(bytes.to_vec()),
                ..State::default()
            }),
            ..Self::default()
        }
    }

    /// A store which cannot be opened, regardless of its state.
    pub fn unavailable() -> Self {
        Self {
            unavailable: true,
            ..Self::default()
        }
    }

    /// Permit only `count` successful publications before failing writes.
    pub fn rejecting_writes_after(self, count: usize) -> Self {
        self.state.lock().remaining_writes = Some(count);
        self
    }

    /// Observe the most recently published state, outside a session.
    pub fn published(&self) -> Option<Vec<u8>> {
        self.state.lock().bytes.clone()
    }

    /// Number of attempts to acquire a session, successful or not.
    pub fn attempts(&self) -> u64 {
        self.attempts.load(Ordering::Relaxed)
    }
}

impl ReleaseStateStore for MemoryReleaseStateStore {
    fn with_lock<R>(&self, check: impl FnOnce(&mut dyn ReleaseStateSession) -> R) -> Option<R> {
        self.attempts.fetch_add(1, Ordering::Relaxed);
        if self.unavailable {
            return None;
        }
        let mut state = self.state.try_lock()?;
        Some(check(&mut *state))
    }
}
