// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Finite workspace admission and cancellation outcomes.

use std::path::PathBuf;

/// A finite workspace turn did not produce an answer.
#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    #[error("the editor workspace closed")]
    Closed,
    #[error("the workspace call was cancelled")]
    Cancelled,
    #[error("the editor workspace has no complete semantic index")]
    Unavailable,
    #[error("the command configuration or trust differs from the editor workspace")]
    Configuration,
    #[error("the editor workspace has other folders besides the command's")]
    OtherFolders,
    #[error("the analysis revision changed during the command")]
    RevisionChanged,
    #[error("the workspace writer is waiting for active snapshots")]
    Busy,
    #[error("the workspace index is being refreshed")]
    Refreshing,
    #[error("the workspace call failed internally")]
    Failed,
    #[error("could not read {path}: {error}")]
    Disk {
        path: PathBuf,
        #[source]
        error: std::io::Error,
    },
}

impl SessionError {
    /// Whether the command should retry admission on the current revision.
    pub fn can_retry(&self) -> bool {
        matches!(self, Self::Refreshing | Self::RevisionChanged)
    }

    /// Whether a finite call may safely use a command-only disk revision.
    pub fn can_fallback(&self) -> bool {
        matches!(
            self,
            Self::Closed | Self::Unavailable | Self::Configuration | Self::OtherFolders
        )
    }
}

