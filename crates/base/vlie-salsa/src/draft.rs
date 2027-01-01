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
    /// Copy workspace inputs into independent Salsa storage.
    pub fn from_workspace(workspace: &VlieDatabase) -> Self {
        #[cfg(feature = "test-utils")]
        let database = observations::empty_database();
        #[cfg(not(feature = "test-utils"))]
        let database = VlieDatabase::new();
        Self {
            database: workspace.rebuild_into(database),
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

#[cfg(feature = "test-utils")]
mod observations {
    use std::cell::RefCell;
    use std::sync::Arc;

    use parking_lot::Mutex;

    use super::VlieDatabase;

    type QueryLog = Arc<Mutex<Option<Vec<String>>>>;

    thread_local! {
        static DRAFT_LOGS: RefCell<Option<Vec<QueryLog>>> = const { RefCell::new(None) };
    }

    pub(super) fn empty_database() -> VlieDatabase {
        DRAFT_LOGS.with(|logs| {
            let mut logs = logs.borrow_mut();
            if let Some(logs) = logs.as_mut() {
                let queries = Arc::new(Mutex::new(Some(Vec::new())));
                logs.push(queries.clone());
                VlieDatabase::with_logs(queries)
            } else {
                VlieDatabase::new()
            }
        })
    }

    /// Run `work` and record query executions in each draft created on this
    /// thread. Each draft's worker handles contribute to its own query log.
    pub fn observe_draft_queries<R>(work: impl FnOnce() -> R) -> (R, Vec<Vec<String>>) {
        struct Restore(Option<Vec<QueryLog>>);
        impl Drop for Restore {
            fn drop(&mut self) {
                DRAFT_LOGS.with(|logs| *logs.borrow_mut() = self.0.take());
            }
        }
        let _restore = Restore(DRAFT_LOGS.replace(Some(Vec::new())));
        let result = work();
        let queries = DRAFT_LOGS
            .take()
            .unwrap_or_default()
            .into_iter()
            .map(|log| log.lock().take().unwrap_or_default())
            .collect();
        (result, queries)
    }
}

#[cfg(feature = "test-utils")]
pub use observations::observe_draft_queries;
