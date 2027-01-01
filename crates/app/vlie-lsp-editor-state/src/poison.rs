// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Editor document change admission and unknown-text tracking.

use rustc_hash::FxHashSet;
use std::path::{Path, PathBuf};

/// The poisoned documents.
#[derive(Debug, Default)]
pub struct Poisoned(FxHashSet<PathBuf>);

/// A notification that changes a document.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum DocumentChange {
    /// `didOpen`, which carries the whole text.
    Open,
    /// `didChange`.
    Edit,
    /// `didClose`, which returns the document to its text on disk.
    Close,
}

/// A change admitted while the document's text is marked unknown.
pub struct PendingChange {
    path: PathBuf,
    change: DocumentChange,
    was_poisoned: bool,
}

impl Poisoned {
    /// Whether no document currently has unknown text.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Whether this canonical path's text is unknown.
    pub fn contains(&self, path: &Path) -> bool {
        self.0.contains(path)
    }

    /// Admit a change, marking its text unknown until it is finished.
    /// A ranged edit to an already poisoned document is refused.
    pub fn begin(&mut self, path: PathBuf, change: DocumentChange) -> Option<PendingChange> {
        let was_poisoned = !self.0.insert(path.clone());
        if was_poisoned && change == DocumentChange::Edit {
            return None;
        }
        Some(PendingChange {
            path,
            change,
            was_poisoned,
        })
    }

    /// Finish an admitted change. Closing an already poisoned document
    /// leaves it poisoned until a full open establishes its text.
    pub fn finish(&mut self, pending: PendingChange) {
        let PendingChange {
            path,
            change,
            was_poisoned,
        } = pending;
        if !(was_poisoned && change == DocumentChange::Close) {
            self.0.remove(&path);
        }
    }
}
