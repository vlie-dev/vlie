// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Pull diagnostics for clients that declare them and push for the rest (SPC-0262).
//!
//! Both modes use the analysis driver. Push debounces edits by 200 ms
//! (REQ-8803), computes on a snapshot off the main loop, and hands the
//! reports back as a loopback event, so the main loop alone checks each
//! report's document version (REQ-1302) and publishes only what changed
//! (REQ-8805). Pull answers each request from a snapshot, with a `resultId`
//! and `unchanged` when the client already has the result (REQ-9855,
//! REQ-9856).

pub mod configuration;
pub mod documents;
pub mod push;

pub use self::configuration::configuration_notices;
pub use self::documents::{did_save, document_changed, document_opened, will_save};
use self::push::{Publish, publish};
use crate::router::Router;
use crate::server::ServerState;
use crate::uri;
use gen_lsp_types::Uri;
use std::collections::BTreeSet;
use std::ops::ControlFlow;
use std::sync::Arc;
use vlie_core::FileId;
use vlie_lsp_delivery::{Batch, DebounceElapsed, Mode, Target, sources};
use vlie_lsp_protocol::diagnostics::file_diagnostics;
use vlie_salsa::VlieDatabase;

/// The views delivery analyzes for the file `file`: all of them while a
/// document has it open or it is in the working set, and none otherwise, so
/// the bodies of a closed file outside the set are never analyzed
/// (REQ-9907).
pub fn delivered_views(state: &ServerState, file: FileId) -> Vec<FileId> {
    if state.open.values().any(|doc| doc.file == file) || state.file_in_working_set(file) {
        state.workspace.vfs.ids_of(file)
    } else {
        Vec::new()
    }
}

/// The `.vlie.toml` configuration changed, which can change any file's
/// diagnostics: push republishes the open documents, and the dispatcher
/// asks a pull client to pull again, with the refreshes of a configuration
/// change (REQ-9857, REQ-9950).
pub fn configuration_changed(state: &mut ServerState) {
    configuration_notices(state);
    if state.delivery.mode() == Mode::Push {
        state.delivery.invalidate();
        publish(state, Publish::All);
    }
    crate::refresh::request(
        state,
        vlie_lsp_delivery::refresh::Cause::ConfigurationChanged,
    );
}

/// A file the client doesn't show was created, deleted or changed on disk,
/// which can change any open document's diagnostics: push publishes the
/// open documents once the debounce collects the burst of changes, and the
/// dispatcher sends the refreshes of a file change.
pub fn files_changed(state: &mut ServerState) {
    configuration_notices(state);
    if state.delivery.mode() == Mode::Push {
        schedule(state);
    }
    crate::refresh::request(state, vlie_lsp_delivery::refresh::Cause::FilesChanged);
}

/// Workspace indexing finished with no open documents: in push mode, publish
/// current build-descriptor diagnostics and clear any retired descriptor
/// publications (`REQ-9907`).
pub fn indexed_descriptors(state: &mut ServerState) {
    if state.delivery.mode() == Mode::Push {
        publish(state, Publish::All);
    }
}

/// The files `stale` are now the ones stale models show on (REQ-1132):
/// publish or pull them again when that changed.
pub fn staleness_changed(state: &mut ServerState, stale: BTreeSet<std::path::PathBuf>) {
    if stale != *state.delivery.stale {
        state.delivery.stale = Arc::new(stale);
        files_changed(state);
    }
}

/// Reconcile the connection's retained reports after file ID renumbering.
pub fn renumber(state: &mut ServerState, renumbered: &[(FileId, FileId)]) {
    state.refresh.forget_declarations();
    vlie_lsp_delivery::renumber(&mut state.delivery, &state.client, renumbered);
}

/// The editor closed a document; clear its retained diagnostics and plan any
/// following refresh or push delivery.
pub fn document_closed(state: &mut ServerState, file: FileId, uri: Uri) {
    crate::refresh::document_closed(state, file);
    let in_working_set = state.file_in_working_set(file);
    if !in_working_set {
        state.delivery.withdraw();
        if state.delivery.mode() == Mode::Pull {
            crate::refresh::request(state, vlie_lsp_delivery::refresh::Cause::LeftWorkingSet);
        }
    }
    let is_build =
        uri::to_path(&uri).is_some_and(|path| vlie_lsp_disk_changes::is_build_file(&path));
    let path = state.workspace.vfs.file_path(file);
    let republish =
        state
            .delivery
            .close_document(&state.client, file, uri, in_working_set, is_build, path);
    if state.delivery.mode() == Mode::Push {
        if republish {
            schedule(state);
        }
        if !in_working_set {
            publish(state, Publish::All);
        }
    }
}

/// Reset the connection's diagnostic debounce.
pub fn schedule(state: &mut ServerState) {
    vlie_lsp_delivery::schedule(&mut state.delivery, &state.client);
}

/// The worker count a session selected from initialization and project settings.
pub fn analysis_jobs(state: &ServerState) -> vlie_analysis::Jobs {
    vlie_analysis::resolve_jobs(
        state.requested_jobs,
        state
            .project_config()
            .and_then(|config| config.analysis.jobs),
    )
    .0
}

/// Prepare the concrete inputs of a delivery batch on the writer.
pub fn batch(state: &ServerState, targets: Vec<Target>) -> Batch {
    Batch::new(
        &state.delivery,
        targets,
        analysis_jobs(state),
        state.background.clone(),
        state.uri_mapper(),
        state.workspace.working_sets.module_selection(),
    )
}

/// Compute `file`'s diagnostics off the main loop so the pull that follows
/// reads them from the database; the result itself is dropped.
fn warm(state: &mut ServerState, file: FileId) {
    // The pull that follows an edit computes the file itself.
    let reruns = vlie_lsp_scheduling::revisions::Reruns::AFTER_INTERNAL;
    // Each run takes the views delivery admits when it starts, which a
    // close before then can leave empty.
    crate::executor::spawn_prepared(state, "warm", reruns, move |state| {
        let views = delivered_views(state, file);
        let rendering = state.delivery.rendering;
        let uris = state.uri_mapper();
        move |snapshot: &VlieDatabase| {
            if let Some(sources) = sources(snapshot, &views) {
                file_diagnostics(snapshot, &sources, rendering, &uris);
            }
            Warmed
        }
    });
}

/// A warmed file, whose diagnostics the database now holds.
struct Warmed;

/// Register the delivery handlers and events.
pub fn register(router: &mut Router<ServerState>) {
    configuration::register(router);
    router.event::<DebounceElapsed>(|state, DebounceElapsed(generation)| {
        let (usage, push) = state.delivery.debounce_due(generation);
        if usage {
            if push {
                publish(state, Publish::All);
            }
            crate::usages::edits_paused(state);
        }
        ControlFlow::Continue(())
    });
    push::register(router);
}
