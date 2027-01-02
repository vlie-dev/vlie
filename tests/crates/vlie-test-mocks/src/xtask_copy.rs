// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Scripted directory copy operations for worktree seeding.

use std::cell::{Ref, RefCell};
use std::path::{Path, PathBuf};

use anyhow::Result;
use vlie_xtask_core::filesystem::{CopyMode, CopyOutcome, CopyTransport};

use crate::xtask_external::ScriptedCalls;

/// A copy transport request.
#[derive(Debug, PartialEq, Eq)]
pub enum CopyRequest {
    /// Verify the destination is absent.
    RequireAbsent(PathBuf),
    /// Clear a partially copied directory.
    RemovePartial(PathBuf),
    /// Copy the source using the supplied method.
    Copy(CopyMode, PathBuf, PathBuf),
}

/// Records copy requests and scripts their results.
pub struct ScriptedCopy(RefCell<ScriptedCalls<CopyRequest, Result<CopyOutcome>>>);

impl ScriptedCopy {
    /// Prepares the outcomes for the transport calls in order.
    pub fn new(outcomes: impl IntoIterator<Item = Result<CopyOutcome>>) -> Self {
        Self(RefCell::new(ScriptedCalls::new(outcomes)))
    }

    /// Requests delivered so far in order.
    pub fn calls(&self) -> Ref<'_, [CopyRequest]> {
        Ref::map(self.0.borrow(), ScriptedCalls::calls)
    }

    fn call(&self, request: CopyRequest) -> Result<CopyOutcome> {
        self.0
            .borrow_mut()
            .call(request)
            .ok_or_else(|| anyhow::anyhow!("no scripted copy response"))?
    }

    fn require_success(&self, request: CopyRequest) -> Result<()> {
        match self.call(request)? {
            CopyOutcome::Success => Ok(()),
            CopyOutcome::Failed(error) => anyhow::bail!("{error}"),
        }
    }
}

impl CopyTransport for ScriptedCopy {
    fn require_absent(&self, destination: &Path) -> Result<()> {
        self.require_success(CopyRequest::RequireAbsent(destination.to_path_buf()))
    }

    fn remove_partial(&self, destination: &Path) -> Result<()> {
        self.require_success(CopyRequest::RemovePartial(destination.to_path_buf()))
    }

    fn copy(&self, mode: CopyMode, source: &Path, destination: &Path) -> Result<CopyOutcome> {
        self.call(CopyRequest::Copy(
            mode,
            source.to_path_buf(),
            destination.to_path_buf(),
        ))
    }
}
