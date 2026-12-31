// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The documents whose text an unfinished change left unknown (SPC-0260,
//! REQ-9942).
//!
//! A handler that unwinds while it applies a document change may have applied
//! none, some or all of it, so the server no longer knows that the text it
//! holds is the client's. A document is therefore poisoned before its change
//! starts and cleared only once the change has finished: a panic, a
//! cancellation leave it poisoned, and a `didOpen` whose parameters don't
//! decode cannot clear a poisoned document. While it is, its requests are answered `-32801 ContentModified`
//! and its `didChange` is dropped, because a ranged change means nothing
//! against an unknown text. `didClose` still runs, and only a finished
//! `didOpen` clears the document.
//!
//! A document is known here by the path the VFS keys its file by, so every
//! URI that reads the file finds it poisoned.

use std::path::PathBuf;

use async_lsp::{AnyRequest, ErrorCode, ResponseError};
use gen_lsp_types::Uri;
use rustc_hash::FxHashSet;
use serde_json::Value;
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

/// Where a request's parameters name a document: the document itself, the
/// hierarchy item it expands, the document the item it resolves was computed
/// on, and the one a command's argument was.
const DOCUMENT_URIS: [&str; 4] = [
    "/textDocument/uri",
    "/item/uri",
    "/data/uri",
    "/arguments/0/uri",
];

/// The VFS identity of the file `uri` names.
fn identity(uri: &str) -> Option<PathBuf> {
    crate::uri::to_path(&Uri(uri.to_owned())).map(|path| Vfs::canonical_path(&path))
}

impl Poisoned {
    /// Whether a request with `params` names a poisoned document.
    fn covers(&self, params: &Value) -> bool {
        // An identity reads the file system, so none is taken while nothing
        // is poisoned.
        !self.0.is_empty()
            && DOCUMENT_URIS
                .into_iter()
                .filter_map(|at| params.pointer(at)?.as_str())
                .filter_map(identity)
                .any(|path| self.0.contains(&path))
    }
}

/// The error for `request` when it names a poisoned document.
pub(crate) fn refusal(state: &mut ServerState, request: &AnyRequest) -> Option<ResponseError> {
    for path in DOCUMENT_URIS
        .into_iter()
        .filter_map(|at| request.params.pointer(at)?.as_str())
        .filter_map(identity)
    {
        if let Some(file) = state.workspace.vfs.lookup(&path)
            && let Some(source) = state.workspace.db.lookup_file(file)
            && state.workspace.overlays.conflicts(
                state.connection_id,
                &path,
                source.content(&state.workspace.db),
            )
        {
            return Some(ResponseError::new(
                ErrorCode::CONTENT_MODIFIED,
                "another editor holds a different unsaved version of the document",
            ));
        }
    }
    state.poisoned.covers(&request.params).then(|| {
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
        let Some(path) = identity(&uri.0) else {
            apply(self);
            return;
        };
        let was_poisoned = !self.poisoned.0.insert(path.clone());
        if was_poisoned && change == DocumentChange::Edit {
            return;
        }
        let mut unfinished = Unfinished {
            client: self.client.clone(),
            diagnostics: self.workspace.diagnostics.clone(),
            finished: false,
        };
        apply(self);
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
    }
}

#[cfg(test)]
mod tests;
