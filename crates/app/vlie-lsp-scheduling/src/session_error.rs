// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Finite workspace admission and cancellation outcomes.

use std::path::PathBuf;

/// A finite workspace turn did not produce an answer.
#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    /// The workspace writer or its connection has ended.
    #[error("the editor workspace closed")]
    Closed,
    /// The caller gave the call up.
    #[error("the workspace call was cancelled")]
    Cancelled,
    /// The workspace never reached full semantic availability.
    #[error("the editor workspace has no complete semantic index")]
    Unavailable,
    /// The command reads other settings than the editor's workspace.
    #[error("the command configuration or trust differs from the editor workspace")]
    Configuration,
    /// The command names fewer folders than the editor has open.
    #[error("the editor workspace has other folders besides the command's")]
    OtherFolders,
    /// A write landed between the command's turns.
    #[error("the analysis revision changed during the command")]
    RevisionChanged,
    /// Live snapshots would hold up the write the command needs.
    #[error("the workspace writer is waiting for active snapshots")]
    Busy,
    /// A scan is replacing the index the command needs.
    #[error("the workspace index is being refreshed")]
    Refreshing,
    /// The command's turn panicked.
    #[error("the workspace call failed internally")]
    Failed,
    /// A file the command needs could not be read.
    #[error("could not read {path}: {error}")]
    Disk {
        /// The file.
        path: PathBuf,
        /// Why it could not be read.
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
