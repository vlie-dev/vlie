// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Document edit and save hooks for diagnostic delivery.

use rustc_hash::FxHashSet;
use vlie_core::FileId;

use crate::server::ServerState;

use super::{Mode, Publish, configuration_notices, publish, schedule, warm};

/// A document opened: compute its diagnostics at once, bypassing the edit
/// debounce (REQ-8797), and record its declarations for later refresh checks.
/// An open that `mutated` the database cancels every in-flight publish job
/// without a rerun, so push publishes every open document again, and requests
/// [`Cause::FilesChanged`](crate::refresh::Cause::FilesChanged) so pull
/// clients and cross-file features refresh dependent open documents
/// (REQ-9927). An open that leaves the database unchanged publishes the opened
/// document before rechecking closed files with prior diagnostics.
pub fn document_opened(state: &mut ServerState, file: FileId, mutated: bool) {
    state.delivery.last_active = Some(file);
    if state.delivery.mode == Mode::Push
        && let Some(hash) = declaration_hash(state, file)
    {
        state.delivery.saved_declarations.insert(file, hash);
    }
    match state.delivery.mode {
        Mode::Push if mutated => publish(state, Publish::All),
        Mode::Push => publish(state, Publish::Opened(file)),
        // Warming the memo is all a pull client can use before it asks
        // (REQ-9858).
        Mode::Pull => warm(state, file),
    }
    if mutated {
        configuration_notices(state);
        crate::refresh::request(state, crate::refresh::Cause::FilesChanged);
    }
    crate::refresh::document_opened(state, file);
}

/// A document changed: the debounce starts again, for push to publish and
/// for fresh usage counts once edits pause (REQ-3988). An edit that changes
/// declarations can change other files, so it asks a pull client to pull
/// again through the refresh dispatcher (REQ-9857).
pub fn document_changed(state: &mut ServerState, file: FileId) {
    state.delivery.last_active = Some(file);
    state.workspace.usages.edited();
    schedule(state);
    crate::refresh::document_changed(state, file);
}

/// `willSave` computes the saved document at once (REQ-9832).
pub fn will_save(state: &mut ServerState, file: FileId) {
    state.delivery.last_active = Some(file);
    match state.delivery.mode {
        Mode::Push => publish(state, Publish::WillSave(file)),
        // Warming the memo is all a pull client can use before it asks.
        Mode::Pull => warm(state, file),
    }
}

/// `didSave` recomputes the other open documents that depend on the saved
/// one, without the debounce (REQ-9830): in push mode, the open documents
/// whose compilation sees the saved file's, and only when the save changed
/// the saved file's declarations since the others were last published
/// against them, because an edit inside a body changes no other file's
/// diagnostics.
pub fn did_save(state: &mut ServerState, file: FileId) {
    state.delivery.last_active = Some(file);
    if state.delivery.mode == Mode::Push {
        let republished = republished_on_save(state, file);
        if !republished.is_empty() {
            publish(state, Publish::Selected(std::sync::Arc::new(republished)));
        }
    }
    crate::refresh::document_changed(state, file);
}

/// The other open documents a save of `file` republishes, as [`did_save`]
/// decides them, recording `file`'s declaration hash as the one they are
/// published against: none when the hash is the one recorded last.
fn republished_on_save(state: &mut ServerState, file: FileId) -> FxHashSet<FileId> {
    let Some(hash) = declaration_hash(state, file) else {
        return FxHashSet::default();
    };
    if state.delivery.saved_declarations.insert(file, hash) == Some(hash) {
        return FxHashSet::default();
    }
    let mut republished = dependents(state, file);
    republished.remove(&file);
    republished
}

/// The declaration hash of the open document `file`, or `None` when the
/// database doesn't hold it.
fn declaration_hash(
    state: &ServerState,
    file: FileId,
) -> Option<vlie_ide_invalidation::DeclarationHash> {
    let source = state.workspace.db.lookup_file(file)?;
    Some(vlie_ide_invalidation::file_declaration_hash(
        &state.workspace.db,
        source,
    ))
}

/// The open documents whose diagnostics can read `file`'s declarations: a
/// document any of whose compilation views is one of `file`'s views'
/// compilations, or depends on one. A view of no compilation reads as its
/// module's `main`, or the whole workspace where the module has none, and
/// every document can read a `file` of no compilation.
fn dependents(state: &ServerState, file: FileId) -> FxHashSet<FileId> {
    let saved = state.workspace.vfs.ids_of(file);
    state
        .open
        .values()
        .map(|doc| doc.file)
        .filter(|&other| {
            state.workspace.vfs.ids_of(other).iter().any(|&from| {
                saved.iter().any(|&declaring| {
                    vlie_declaration_index::compilation_sees(&state.workspace.db, from, declaring)
                })
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::uri;

    fn open(state: &mut ServerState, path: &str, text: &str) -> FileId {
        state.did_open(gen_lsp_types::DidOpenTextDocumentParams {
            text_document: gen_lsp_types::TextDocumentItem {
                uri: uri::from_path(std::path::Path::new(path)),
                language_id: gen_lsp_types::LanguageKind::Java,
                version: 1,
                text: text.to_owned(),
            },
        });
        state
            .open_document(std::path::Path::new(path))
            .unwrap()
            .file
    }

    fn edit(state: &mut ServerState, path: &str, text: &str) {
        let path = std::path::Path::new(path);
        let version = state.open_document(path).unwrap().version + 1;
        state.did_change(gen_lsp_types::DidChangeTextDocumentParams {
            text_document: gen_lsp_types::VersionedTextDocumentIdentifier {
                text_document_identifier: gen_lsp_types::TextDocumentIdentifier {
                    uri: uri::from_path(path),
                },
                version,
            },
            content_changes: vec![gen_lsp_types::TextDocumentContentChangeEvent::TextDocumentContentChangeWholeDocument(
                gen_lsp_types::TextDocumentContentChangeWholeDocument {
                    text: text.to_owned(),
                },
            )],
        });
    }

    /// REQ-9830: a save that changes only a body republishes no other open
    /// document, and one that changes a declaration republishes every
    /// document that can read it.
    #[tokio::test]
    async fn a_save_republishes_others_only_when_declarations_change() {
        let mut state = ServerState::for_test();
        let a = open(
            &mut state,
            "/w/A.java",
            "class A { int f() { return 1; } }\n",
        );
        let b = open(
            &mut state,
            "/w/B.java",
            "class B { int g() { return new A().f(); } }\n",
        );
        edit(
            &mut state,
            "/w/A.java",
            "class A { int f() { return 2; } }\n",
        );
        assert!(republished_on_save(&mut state, a).is_empty());
        edit(
            &mut state,
            "/w/A.java",
            "class A { long f() { return 2; } }\n",
        );
        assert_eq!(
            republished_on_save(&mut state, a),
            FxHashSet::from_iter([b])
        );
        // The others were published against that save's declarations.
        assert!(republished_on_save(&mut state, a).is_empty());

        edit(&mut state, "/w/A.java", "class A {}");
        let current = declaration_hash(&state, a).unwrap();
        state.delivery.saved_declarations.insert(a, current);
        edit(
            &mut state,
            "/w/A.java",
            "class A { long f() { return 2; } }\n",
        );
        assert_eq!(
            republished_on_save(&mut state, a),
            FxHashSet::from_iter([b])
        );
    }
}
