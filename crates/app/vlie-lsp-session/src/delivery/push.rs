// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Push delivery runs one open batch followed by finite closed-file ticks.
//! Each runs as a resuming job, which goes on across an internal change,
//! such as new usage counts, on the newer revision; an edit drops it,
//! because the edit's own debounced publish does its work again.

use std::path::PathBuf;

use vlie_core::FileId;
use vlie_ide_diagnostic_reports::DiagnosticScope;

use crate::diagnostics::FileReport;
use crate::executor::{on_each_job, on_job, spawn_resuming_job};
use crate::router::Router;
use crate::server::ServerState;
use crate::uri;
use vlie_lsp_scheduling::revisions::Reruns;

use super::batch;
use vlie_lsp_delivery::push::{ComputedReport, compute, publish_descriptors};
use vlie_lsp_delivery::{Mode, Target, WorkingSetView};

#[derive(Clone)]
pub(super) enum Publish {
    All,
    Opened(FileId),
    WillSave(FileId),
    Selected(std::sync::Arc<rustc_hash::FxHashSet<FileId>>),
}

struct Computed {
    generation: u64,
    reports: Vec<ComputedReport>,
    /// Build-descriptor reports when the snapshot reached `FullSemantic`;
    /// `None` at earlier startup levels so live descriptor publications are
    /// not cleared on an incomplete index (`REQ-9907`).
    descriptors: Option<Vec<(PathBuf, FileReport)>>,
    /// The files whose lists are published as documents, not as build files.
    documents: Vec<PathBuf>,
    scope: Publish,
}

struct Closed {
    generation: u64,
    reports: Vec<ComputedReport>,
}

pub(super) fn publish(state: &mut ServerState, scope: Publish) {
    let admitted = DiagnosticScope::new().with_open(state.open.values().map(|doc| doc.file));
    let mut targets: Vec<_> = state
        .open
        .iter()
        .filter(|(_, doc)| match &scope {
            Publish::All => true,
            Publish::Opened(file) | Publish::WillSave(file) => doc.file == *file,
            Publish::Selected(files) => files.contains(&doc.file),
        })
        .filter_map(|(path, doc)| {
            Some(Target {
                file: doc.file,
                views: state.workspace.vfs.ids_of(doc.file),
                uri: uri::from_path(path),
                version: Some(doc.version),
                demand: admitted.demand(doc.file)?,
            })
        })
        .collect();
    let active = state.delivery.last_active;
    targets.sort_unstable_by_key(|t| (Some(t.file) != active, t.file));
    let batch = batch(state, targets);
    let generation = state.delivery.generation();
    // An open build file's list is its document's, which holds what goes on
    // it, and so is the list of a closed one that is still rechecked.
    let documents: Vec<PathBuf> = state
        .open
        .keys()
        .cloned()
        .chain(state.delivery.retained_paths())
        .collect();
    spawn_resuming_job(state, "publish", Reruns::AFTER_INTERNAL, move |snapshots| {
        let (reports, mut descriptors) = compute(snapshots, &batch)?;
        if let Some(descriptors) = &mut descriptors {
            for path in &documents {
                descriptors.take(path);
            }
        }
        Some(Computed {
            generation,
            reports,
            descriptors: descriptors.map(|d| d.into_reports().collect()),
            documents: documents.clone(),
            scope: scope.clone(),
        })
    });
}

pub(super) fn register(router: &mut Router<ServerState>) {
    // willSave and didSave cover disjoint sets, so both results matter.
    on_each_job::<Computed>(router, |state, computed| {
        if computed.generation != state.delivery.generation() || state.delivery.mode() != Mode::Push
        {
            return;
        }
        publish_computed(state, computed.reports);
        if let Some(descriptors) = computed.descriptors {
            publish_descriptors(
                &mut state.delivery,
                &state.client,
                &state.open,
                &computed.documents,
                descriptors,
            );
        }
        if !matches!(computed.scope, Publish::WillSave(_)) {
            prune_excluded(state);
            state.delivery.queue_closed(&state.open);
            tick(state);
        }
    });
    on_job::<Closed>(router, |state, closed| {
        if closed.generation == state.delivery.generation() && state.delivery.mode() == Mode::Push {
            publish_computed(state, closed.reports);
            tick(state);
        }
    });
}

/// Prune the retained reports whose files left the working set.
pub fn prune_excluded(state: &mut ServerState) {
    let workspace = &state.workspace;
    let working_set = WorkingSetView {
        sets: &workspace.working_sets,
        db: &workspace.db,
        vfs: &workspace.vfs,
    };
    vlie_lsp_delivery::push::prune_excluded(
        &mut state.delivery,
        &state.client,
        &state.open,
        &working_set,
    );
}

/// Start the next bounded closed-file diagnostic recheck batch when work remains.
pub fn tick(state: &mut ServerState) {
    let workspace = &state.workspace;
    let working_set = WorkingSetView {
        sets: &workspace.working_sets,
        db: &workspace.db,
        vfs: &workspace.vfs,
    };
    let targets = state.delivery.closed_targets(&state.open, &working_set);
    if targets.is_empty() {
        return;
    }
    let generation = state.delivery.generation();
    let batch = batch(state, targets);
    spawn_resuming_job(
        state,
        "publish-closed",
        Reruns::AFTER_INTERNAL,
        move |snapshots| {
            let (reports, _) = compute(snapshots, &batch)?;
            Some(Closed {
                generation,
                reports,
            })
        },
    );
}

/// Deliver current reports through the connection's publication history.
pub fn publish_computed(state: &mut ServerState, reports: Vec<ComputedReport>) {
    let workspace = &state.workspace;
    let working_set = WorkingSetView {
        sets: &workspace.working_sets,
        db: &workspace.db,
        vfs: &workspace.vfs,
    };
    vlie_lsp_delivery::push::publish_computed(
        &mut state.delivery,
        &state.client,
        &state.open,
        &working_set,
        reports,
    );
}
