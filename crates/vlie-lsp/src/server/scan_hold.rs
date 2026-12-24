// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A stop for the source scan, so a test decides what happens during it.

use std::sync::Arc;

/// A hold a test places on the source scan, once it has read the workspace.
#[derive(Clone, Debug, Default)]
pub struct ScanHold(Arc<(parking_lot::Mutex<HoldState>, parking_lot::Condvar)>);

#[derive(Debug, Default)]
struct HoldState {
    held: bool,
    released: bool,
}

impl ScanHold {
    /// A hold no scan has reached.
    pub fn new() -> Self {
        Self::default()
    }

    /// Block the calling scan until [`ScanHold::release`].
    pub(super) fn hold(&self) {
        let (state, changed) = &*self.0;
        let mut state = state.lock();
        state.held = true;
        changed.notify_all();
        while !state.released {
            changed.wait(&mut state);
        }
    }

    /// Wait until a scan has read the workspace and is held.
    pub fn wait_until_held(&self) {
        let (state, changed) = &*self.0;
        let mut state = state.lock();
        while !state.held {
            changed.wait(&mut state);
        }
    }

    /// Let the held scan, and every later one, go on.
    pub fn release(&self) {
        let (state, changed) = &*self.0;
        state.lock().released = true;
        changed.notify_all();
    }
}
