// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The one dispatcher of the refresh requests the server sends (ADR-0461).
//!
//! A refresh asks the client to request a feature again, because something
//! other than the document it shows changed the answer. Each [`Cause`](vlie_lsp_delivery::refresh::Cause)
//! names the features it can stale, and the dispatcher sends one refresh
//! per stale feature to a client that declares the feature's refresh,
//! collecting a burst of causes, such as typing that changes a declaration
//! with each keystroke, into one request each.

use crate::router::Router;
use crate::server::ServerState;
use std::ops::ControlFlow;
use vlie_core::FileId;
use vlie_lsp_delivery::refresh::{self, Cause, Feature, RefreshDue, RefreshView, Requested};

/// Record a cause of refresh at the writer.
pub fn request(state: &mut ServerState, cause: Cause) {
    refresh::request(&mut state.refresh, &state.client, cause);
}

/// Establish an opened document's declaration baseline.
pub fn document_opened(state: &mut ServerState, file: FileId) {
    let view = RefreshView {
        db: &state.workspace.db,
        open: &state.open,
        client: &state.client,
        mode: state.delivery.mode(),
    };
    refresh::document_opened(&mut state.refresh, &view, file);
}

/// Queue declaration comparisons after an edit.
pub fn document_changed(state: &mut ServerState, file: FileId) {
    let view = RefreshView {
        db: &state.workspace.db,
        open: &state.open,
        client: &state.client,
        mode: state.delivery.mode(),
    };
    refresh::document_changed(&mut state.refresh, &view, file);
}

/// Retain a pending declaration change when its document closes.
pub fn document_closed(state: &mut ServerState, file: FileId) {
    let view = RefreshView {
        db: &state.workspace.db,
        open: &state.open,
        client: &state.client,
        mode: state.delivery.mode(),
    };
    refresh::document_closed(&mut state.refresh, &view, file);
}

/// Finish the collection window on the current revision.
pub fn take_due(state: &mut ServerState) -> Vec<Feature> {
    let view = RefreshView {
        db: &state.workspace.db,
        open: &state.open,
        client: &state.client,
        mode: state.delivery.mode(),
    };
    refresh::take_due(&mut state.refresh, &view)
}

fn send(state: &mut ServerState) {
    for feature in take_due(state) {
        if !feature.supported(&state.client, state.delivery.mode()) {
            continue;
        }
        if feature == Feature::LibraryContent {
            refresh_library_content(state);
        } else {
            refresh::send_feature(state.client.clone(), feature);
        }
    }
}

/// The served documents a refresh found changed.
struct LibraryRerendered(Vec<String>);

fn refresh_library_content(state: &mut ServerState) {
    if state.library.is_empty() || !state.client.filter().negotiated().text_document_content {
        return;
    }
    let served = state.library.snapshot();
    let reruns = vlie_lsp_scheduling::revisions::Reruns::ALWAYS;
    crate::executor::spawn_job(state, "library refresh", reruns, move |db| {
        LibraryRerendered(refresh::changed_library_documents(db, &served))
    });
}

/// Register the collection window's end and the causes raised off the state.
pub fn register(router: &mut Router<ServerState>) {
    crate::executor::on_job::<LibraryRerendered>(router, |state, LibraryRerendered(changed)| {
        refresh::ask_to_refetch_library(&state.client, &state.library, changed);
    });
    router.event::<Requested>(|state, Requested(cause)| {
        request(state, cause);
        ControlFlow::Continue(())
    });
    router.event::<RefreshDue>(|state, RefreshDue| {
        send(state);
        ControlFlow::Continue(())
    });
}
