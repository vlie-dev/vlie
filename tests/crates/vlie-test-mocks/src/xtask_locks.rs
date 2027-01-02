// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Scripted advisory lock files for development coordination.

use std::cell::{Ref, RefCell};
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use vlie_xtask_core::locks::{LockAccess, LockError, LockMode, LockPort, LockState};

use crate::xtask_external::ScriptedCalls;

/// Records an attempt to open and acquire a lock.
#[derive(Debug, PartialEq, Eq)]
pub struct LockRequest {
    /// File whose lock was requested.
    pub path: PathBuf,
    /// Opening policy.
    pub access: LockAccess,
    /// Waiting policy.
    pub mode: LockMode,
}

/// A guard that records its release when dropped.
pub struct RecordedGuard {
    id: usize,
    released: Rc<RefCell<Vec<usize>>>,
}

impl RecordedGuard {
    /// Identity supplied by the script for this acquired lock.
    pub fn id(&self) -> usize {
        self.id
    }
}

impl Drop for RecordedGuard {
    fn drop(&mut self) {
        self.released.borrow_mut().push(self.id);
    }
}

type LockScript = ScriptedCalls<LockRequest, Result<LockState<usize>, LockError>>;

/// A scripted lock port that records the lifetime of every acquired guard.
#[derive(Clone)]
pub struct ScriptedLocks {
    script: Rc<RefCell<LockScript>>,
    released: Rc<RefCell<Vec<usize>>>,
}

impl ScriptedLocks {
    /// Creates a sequence of lock outcomes. Held guards name their identities.
    pub fn new(outcomes: impl IntoIterator<Item = Result<LockState<usize>, LockError>>) -> Self {
        Self {
            script: Rc::new(RefCell::new(ScriptedCalls::new(outcomes))),
            released: Rc::new(RefCell::new(Vec::new())),
        }
    }

    /// Lock requests received in order.
    pub fn requests(&self) -> Ref<'_, [LockRequest]> {
        Ref::map(self.script.borrow(), ScriptedCalls::calls)
    }

    /// Guard identities that have been released.
    pub fn released(&self) -> Ref<'_, [usize]> {
        Ref::map(self.released.borrow(), Vec::as_slice)
    }
}

impl LockPort for ScriptedLocks {
    type Guard = RecordedGuard;

    fn acquire(
        &self,
        path: &Path,
        access: LockAccess,
        mode: LockMode,
    ) -> Result<LockState<RecordedGuard>, LockError> {
        let outcome = self
            .script
            .borrow_mut()
            .call(LockRequest {
                path: path.to_path_buf(),
                access,
                mode,
            })
            .ok_or_else(|| LockError::Open(io::Error::other("no scripted lock outcome")))??;
        Ok(match outcome {
            LockState::Held(id) => LockState::Held(RecordedGuard {
                id,
                released: Rc::clone(&self.released),
            }),
            LockState::Busy => LockState::Busy,
            LockState::Missing => LockState::Missing,
        })
    }
}
