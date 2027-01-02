// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Lifecycle initialization, availability progression, and core router registration.

use std::ops::ControlFlow;

use gen_lsp_types::{
    CancelNotification, DidChangeTextDocumentNotification, DidCloseTextDocumentNotification,
    DidOpenTextDocumentNotification, DidSaveTextDocumentNotification, ExitNotification,
    InitializeRequest, InitializedNotification, ProgressNotification, ShutdownRequest,
    WillSaveTextDocumentNotification,
};
use vlie_core::FileId;
use vlie_lsp_delivery::window::ProgressReady;
use vlie_lsp_editor_state::poison::DocumentChange;
use vlie_lsp_workspace_indexing::{ClasspathResult, Scanned};
use vlie_salsa::AvailabilityLevel;

use super::{Index, PeerChanged, RehomeWorkspace, ServerState, release_notice};
use crate::delivery;
use crate::registration;
use crate::router::Router;
use crate::window;

impl ServerState {
    /// Index the workspace roots, as cancellable work-done progress, once
    /// the client has the `initialize` result (REQ-8264, REQ-9826). A
    /// session without a root indexes too, because indexing is what raises
    /// the availability level and loads the platform its documents compile
    /// against.
    fn initialized(&mut self) {
        if self.release_notices
            && let Some(roots) = &self.connection_roots
        {
            self.release_notices = false;
            release_notice::start(self.client.clone(), roots.clone());
        }
        self.syncs.queue_first_syncs(self.roots.clone());
        crate::workspace::request_configuration(self);
        if self.workspace.started {
            self.level_reached();
            return;
        }
        self.workspace.started = true;
        self.workspace.leader = Some(self.connection_id);
        crate::idle::start(self);
        self.workspace.rebuilds.indexing();
        window::start_progress(self, "Indexing", Index);
    }

    /// Advance lexical availability once open editor buffers are parsed.
    pub fn open_files_parsed(&mut self) {
        if self.workspace.db.availability() == AvailabilityLevel::Lexical {
            self.workspace
                .db
                .set_availability(AvailabilityLevel::OpenFilesParsed);
            self.level_reached();
        }
    }

    pub(super) fn level_reached(&mut self) {
        self.workspace
            .diagnostics
            .lock()
            .clear_if_availability_changed(self.workspace.db.availability());
        registration::level_reached(self);
        crate::refresh::request(self, vlie_lsp_delivery::refresh::Cause::LevelReached);
    }

    pub(super) fn schedule_open_diagnostics(&mut self) {
        let open: Vec<FileId> = self.open.values().map(|doc| doc.file).collect();
        if open.is_empty() {
            delivery::indexed_descriptors(self);
            return;
        }
        for file in open {
            delivery::document_changed(self, file);
        }
    }
}

/// Builds an [`crate::edits::EditContext`] for `state`'s client.
pub fn edit_context(state: &ServerState) -> crate::edits::EditContext {
    let negotiated = state.client.filter().negotiated().clone();
    let versions = state
        .open
        .values()
        .flat_map(|doc| {
            state
                .workspace
                .vfs
                .ids_of(doc.file)
                .into_iter()
                .map(move |id| (id, doc.version))
        })
        .collect();
    crate::edits::EditContext::new(negotiated, versions, state.uri_mapper(), state.encoding)
}

/// Computes the shown diagnostics handle for `uri` against `state`.
pub fn shown_of(state: &ServerState, uri: &gen_lsp_types::Uri) -> crate::diagnostics::Shown {
    let views = match crate::document::locate(state, uri) {
        vlie_lsp_editor_state::document::Located::File(file) => {
            crate::delivery::delivered_views(state, file)
        }
        _ => Vec::new(),
    };
    crate::diagnostics::Shown::new(views, state.delivery.rendering, state.uri_mapper())
}

/// Register the core lifecycle, document-sync, and runtime handlers on `router`.
pub fn register_core(router: &mut Router<ServerState>) {
    router.refuse_requests(crate::poison::refusal);
    router
        .event::<PeerChanged>(|state, changed| {
            if changed.level {
                state.level_reached();
            }
            delivery::files_changed(state);
            ControlFlow::Continue(())
        })
        .event::<RehomeWorkspace>(|state, _| {
            state.rehome_workspace();
            ControlFlow::Continue(())
        });
    router
        .request::<InitializeRequest, _>(|state, params| {
            std::future::ready(state.initialize(&params))
        })
        .request::<ShutdownRequest, _>(|state, ()| state.flush_workspace_stores())
        .notification::<InitializedNotification>(|state, _| {
            state.initialized();
            ControlFlow::Continue(())
        })
        // The lifecycle layer ends the loop on `exit` before it gets here.
        .notification::<ExitNotification>(|_, ()| ControlFlow::Break(Ok(())))
        // The concurrency layer consumes `$/cancelRequest` and aborts the
        // request; reaching here means the request had already finished.
        .notification::<CancelNotification>(|_, _| ControlFlow::Continue(()))
        // Work-done and partial-result tokens are the server's to report;
        // a client's progress for its own tokens needs nothing from it.
        .notification::<ProgressNotification>(|_, _| ControlFlow::Continue(()))
        .notification::<DidOpenTextDocumentNotification>(|state, params| {
            let uri = params.text_document.uri.clone();
            state.change_document(&uri, DocumentChange::Open, |state| state.did_open(params));
            ControlFlow::Continue(())
        })
        .notification::<DidChangeTextDocumentNotification>(|state, params| {
            let uri = params.text_document.text_document_identifier.uri.clone();
            if state.change_document_checked(&uri, DocumentChange::Edit, |state| {
                state.did_change(params)
            }) {
                crate::idle::edited(state);
            }
            ControlFlow::Continue(())
        })
        .notification::<DidCloseTextDocumentNotification>(|state, params| {
            let uri = params.text_document.uri.clone();
            state.change_document(&uri, DocumentChange::Close, |state| state.did_close(params));
            ControlFlow::Continue(())
        })
        // The text arrives through `didChange`, so a save changes no text the
        // server holds; it only skips the diagnostic debounce.
        .notification::<DidSaveTextDocumentNotification>(|state, params| {
            if let Some(file) = state.open_file(&params.text_document.uri) {
                delivery::did_save(state, file);
                crate::usages::collect(state);
            }
            ControlFlow::Continue(())
        })
        .notification::<WillSaveTextDocumentNotification>(|state, params| {
            if let Some(file) = state.open_file(&params.text_document.uri) {
                delivery::will_save(state, file);
            }
            ControlFlow::Continue(())
        })
        .event::<ProgressReady<Index>>(|state, ready| {
            state.index(&ready.progress);
            ControlFlow::Continue(())
        });
    crate::executor::on_each_job::<Scanned>(router, ServerState::scanned);
    crate::executor::on_job::<ClasspathResult>(router, ServerState::classpathed);
    crate::watch::register(router);
    crate::disk_sync::register(router);
    crate::sync::register(router);
    crate::staleness::register(router);
    crate::executor::register(router);
    crate::refresh::register(router);
    delivery::register(router);
    crate::usages::register(router);
    crate::idle::register(router);
    window::register(router);
    crate::workspace::register(router);
}
