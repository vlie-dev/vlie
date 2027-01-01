// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use gen_lsp_types::DidOpenTextDocumentParams;
use salsa::Durability;
use vlie_lsp_session::{uri, server::ServerState};

/// If the diagnostic cache is empty when a `didChange` starts, a concurrent
/// workspace pull worker can insert a report of the old text before
/// `before_db_mutation(Update::DocumentEdit)` bumps the generation.
/// `finish_diagnostic_cache_edit` must clear that raced entry so the next pull
/// analyzes the edited text rather than serving the old report.
#[tokio::test]
async fn empty_cache_edit_clears_report_raced_before_generation_bump() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("Race.java");
    std::fs::write(&path, "class Race { int f() { return 1; } }\n").unwrap();

    let mut state = vlie_lsp_tests::state::closed_state();
    vlie_workspace::bootstrap_workspace(
        &mut state.workspace.db,
        &mut state.workspace.vfs,
        tmp.path(),
    );
    state
        .workspace
        .db
        .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
    let file = state.workspace.vfs.lookup(&path).unwrap();
    state.did_open(DidOpenTextDocumentParams {
        text_document: gen_lsp_types::TextDocumentItem {
            uri: uri::from_path(&path),
            language_id: gen_lsp_types::LanguageKind::Java,
            version: 1,
            text: "class Race { int f() { return 1; } }\n".to_owned(),
        },
    });

    let views = state.workspace.vfs.ids_of(file);
    let level = state.workspace.db.availability();
    assert!(state.workspace.diagnostics.lock().is_empty());

    // Step 1: edit starts while cache is empty -> capture returns `None`.
    let pull_gen = state.workspace.diagnostics.lock().generation();
    let before = state.capture_surfaces_for_edit(&views);
    assert!(before.is_none());

    // Step 2: concurrent workspace pull worker inserts old-text report using
    // the pre-edit generation before `before_db_mutation` runs.
    let sf = state.workspace.db.lookup_file(file).unwrap();
    let old_report = vlie_analysis::UnitReport {
        unit: sf,
        diagnostics: Arc::from([]),
        elapsed: std::time::Duration::ZERO,
        partial: false,
        capped: false,
    };
    let (prepared_id, prepared) = vlie_ide_diagnostic_reports::DiagnosticCache::prepare_report(
        &state.workspace.db,
        &old_report,
    );
    assert!(
        state
            .workspace
            .diagnostics
            .lock()
            .insert_prepared_if_generation(pull_gen, prepared_id, prepared, level)
    );
    assert!(
        state
            .workspace
            .diagnostics
            .lock()
            .get(file, level)
            .is_some()
    );

    // Step 3: edit applies `Update::DocumentEdit` and finishes invalidation.
    let edited: Arc<str> = Arc::from("class Race { int f() { return 1 } }\n");
    assert!(state.set_edited_text(file, &edited, Durability::LOW));
    state.finish_diagnostic_cache_edit(&views, before.as_deref());

    assert!(
        state
            .workspace
            .diagnostics
            .lock()
            .get(file, level)
            .is_none(),
        "raced report of pre-edit text must be cleared after edit"
    );
}
