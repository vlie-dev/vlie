// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Document edit and save hooks for diagnostic delivery.

use rustc_hash::FxHashSet;
use vlie_core::FileId;

use crate::server::ServerState;

use super::{Publish, configuration_notices, publish, schedule, warm};
use vlie_lsp_delivery::Mode;

/// A document opened: compute its diagnostics at once, bypassing the edit
/// debounce (REQ-8797), and record its declarations for later refresh checks.
/// An open that `mutated` the database cancels every in-flight publish job
/// without a rerun, so push publishes every open document again, and requests
/// [`Cause::FilesChanged`](vlie_lsp_delivery::refresh::Cause::FilesChanged) so pull
/// clients and cross-file features refresh dependent open documents
/// (REQ-9927). An open that leaves the database unchanged publishes the opened
/// document before rechecking closed files with prior diagnostics.
pub fn document_opened(state: &mut ServerState, file: FileId, mutated: bool) {
    state.delivery.remember_opened(&state.workspace.db, file);
    match state.delivery.mode() {
        Mode::Push if mutated => publish(state, Publish::All),
        Mode::Push => publish(state, Publish::Opened(file)),
        // Warming the memo is all a pull client can use before it asks
        // (REQ-9858).
        Mode::Pull => warm(state, file),
    }
    if mutated {
        configuration_notices(state);
        crate::refresh::request(state, vlie_lsp_delivery::refresh::Cause::FilesChanged);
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
    match state.delivery.mode() {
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
    if state.delivery.mode() == Mode::Push {
        let republished = republished_on_save(state, file);
        if !republished.is_empty() {
            publish(state, Publish::Selected(std::sync::Arc::new(republished)));
        }
    }
    crate::refresh::document_changed(state, file);
}

/// The save transition's dependent files on the writer's current revision.
pub fn republished_on_save(state: &mut ServerState, file: FileId) -> FxHashSet<FileId> {
    vlie_lsp_delivery::declarations::republished_on_save(
        &mut state.delivery,
        &state.workspace.db,
        &state.workspace.vfs,
        &state.open,
        file,
    )
}
