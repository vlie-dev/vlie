// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The documents whose text an unfinished change left unknown (SPC-0260,
//! REQ-9942).
//!
//! A handler that unwinds while it applies a document change may have applied
//! none, some or all of it, so the server no longer knows that the text it
//! holds is the client's. A document is therefore poisoned before its change
//! starts and cleared only once the change has finished. A panic,
//! cancellation, or rejected malformed edit leaves it poisoned. A
//! `didOpen` whose parameters don't decode cannot clear a poisoned
//! document. While it is poisoned, requests receive `-32801 ContentModified`
//! and its `didChange` is dropped, because a ranged change means nothing
//! against an unknown text. `didClose` still runs, and only a finished
//! `didOpen` clears the document.
//!
//! A document is known here by the path the VFS keys its file by, so every
//! URI that reads the file finds it poisoned.

use std::path::PathBuf;

use async_lsp::{ErrorCode, ResponseError};
use gen_lsp_types::Uri;
use rustc_hash::FxHashSet;
use vlie_vfs::Vfs;

use crate::bridge::Client;
use crate::refresh;
use crate::server::ServerState;

/// The poisoned documents.
#[derive(Debug, Default)]
pub(crate) struct Poisoned(FxHashSet<PathBuf>);

/// A notification that changes a document.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum DocumentChange {
    /// `didOpen`, which carries the whole text.
    Open,
    /// `didChange`.
    Edit,
    /// `didClose`, which returns the document to its text on disk.
    Close,
}

/// The VFS identity of the file `uri` names.
fn identity(uri: &Uri) -> Option<PathBuf> {
    crate::uri::to_path(uri).map(|path| Vfs::canonical_path(&path))
}

/// The error for a request whose document has divergent or unknown text.
pub(crate) fn refusal(state: &mut ServerState, uri: &Uri) -> Option<ResponseError> {
    if state.poisoned.0.is_empty() && state.workspace.overlays.is_empty() {
        return None;
    }
    let path = identity(uri)?;
    if let Some(text) = state.workspace.overlays.owned(state.connection_id, &path)
        && let Some(file) = state.workspace.vfs.lookup(&path)
        && let Some(source) = state.workspace.db.lookup_file(file)
        && text.as_ref() != source.content(&state.workspace.db).as_ref()
    {
        return Some(ResponseError::new(
            ErrorCode::CONTENT_MODIFIED,
            "another editor holds a different unsaved version of the document",
        ));
    }
    state.poisoned.0.contains(&path).then(|| {
        ResponseError::new(
            ErrorCode::CONTENT_MODIFIED,
            "a failed change left the document's text unknown; reopen the document",
        )
    })
}

/// Asks the client for its diagnostics again when a change doesn't finish,
/// because the ones it holds are of no known text.
struct Unfinished {
    client: Client,
    diagnostics: std::sync::Arc<parking_lot::Mutex<vlie_service::diagnostics::DiagnosticCache>>,
    finished: bool,
}

impl Drop for Unfinished {
    fn drop(&mut self) {
        if !self.finished {
            self.diagnostics.lock().clear();
            let _ = self
                .client
                .emit(refresh::Requested(refresh::Cause::DocumentPoisoned));
        }
    }
}

impl ServerState {
    /// Run `apply`, which makes `change` to the document at `uri`, keeping
    /// the document poisoned unless it returns. A `didChange` to a poisoned
    /// document is not run.
    pub(crate) fn change_document(
        &mut self,
        uri: &Uri,
        change: DocumentChange,
        apply: impl FnOnce(&mut Self),
    ) {
        self.change_document_checked(uri, change, |state| {
            apply(state);
            true
        });
    }

    /// Apply a checked document change. A rejected edit leaves the text
    /// unknown just as an unwound edit does and requests fresh diagnostics.
    /// Returns whether the change completed.
    pub(crate) fn change_document_checked(
        &mut self,
        uri: &Uri,
        change: DocumentChange,
        apply: impl FnOnce(&mut Self) -> bool,
    ) -> bool {
        let Some(path) = identity(uri) else {
            return apply(self);
        };
        let was_poisoned = !self.poisoned.0.insert(path.clone());
        if was_poisoned && change == DocumentChange::Edit {
            return false;
        }
        let mut unfinished = Unfinished {
            client: self.client.clone(),
            diagnostics: self.workspace.diagnostics.clone(),
            finished: false,
        };
        if !apply(self) {
            return false;
        }
        #[cfg(test)]
        if let Some(fault) = self.change_fault {
            let text = self
                .open_file(uri)
                .and_then(|file| self.workspace.db.lookup_file(file))
                .map(|source| source.content(&self.workspace.db).clone());
            fault(change, &uri.0, text.as_deref());
        }
        unfinished.finished = true;
        if !(was_poisoned && change == DocumentChange::Close) {
            self.poisoned.0.remove(&path);
        }
        true
    }
}

#[cfg(test)]
mod tests;
