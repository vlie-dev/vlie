// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! An isolated database for trial edits. The owning workspace is never a draft.

use std::ops::Deref;

use crate::VlieDatabase;

/// The private inputs and memos of a speculative analysis.
///
/// Constructed from stable file IDs and owned input data, with fresh Salsa
/// storage. Text and other immutable input allocations can be shared through
/// their `Arc`s. Dropping the draft releases trial inputs and memos, including
/// during unwinding, without writing or cancelling the workspace.
pub struct AnalysisDraft {
    database: VlieDatabase,
}

impl AnalysisDraft {
    /// Copy workspace inputs into independent Salsa storage. Workspace
    /// observers remain attached to the storage they observe.
    pub fn from_workspace(workspace: &VlieDatabase) -> Self {
        Self {
            database: workspace.rebuild_into(VlieDatabase::new()),
        }
    }

    /// The immutable database of the trial state.
    pub fn database(&self) -> &VlieDatabase {
        &self.database
    }

    /// The mutable database of the trial state. This never borrows the
    /// workspace's inputs.
    pub fn database_mut(&mut self) -> &mut VlieDatabase {
        &mut self.database
    }
}

impl Deref for AnalysisDraft {
    type Target = VlieDatabase;

    fn deref(&self) -> &Self::Target {
        self.database()
    }
}
