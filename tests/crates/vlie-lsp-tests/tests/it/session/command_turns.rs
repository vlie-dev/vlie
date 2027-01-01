// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Finite command turns over the shared editor workspace.

use std::sync::Arc;

use salsa::Durability;
use vlie_lsp_editor_state::overlays;
use vlie_lsp_scheduling::session_error::SessionError;
use vlie_lsp_session::guard::Update;
use vlie_lsp_session::session::{Isolation, TextSource};
use vlie_salsa::{VfsChange, apply_vfs_changes};
use vlie_vfs::Vfs;

/// A command and an editor that both follow the user's trust list agree
/// on a folder, trusted or not. A policy the editor sets in its place can
/// differ, and then nothing is shared.
#[tokio::test]
async fn a_command_shares_a_folder_the_users_list_decides() {
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path().canonicalize().unwrap();
    std::fs::write(root.join(".vlie.toml"), "[lint]\n").unwrap();
    let config = vlie_sync_dispatch::load_from(&root).unwrap();
    // No directory is set, as in a server an editor starts.
    let mut state = vlie_lsp_tests::state::closed_state();
    state.roots = vec![root.clone()];
    assert!(state.validate_command_config(&root, &config).is_ok());
    vlie_sync_dispatch::trust_workspace(&root).unwrap();
    assert!(state.is_folder_trusted(&root));
    assert!(state.validate_command_config(&root, &config).is_ok());
    state.client_trust = vlie_sync_dispatch::TrustPolicy::ClientUntrusted;
    assert!(matches!(
        state.validate_command_config(&root, &config),
        Err(SessionError::Configuration)
    ));
    vlie_sync_dispatch::revoke_workspace(&root).unwrap();
}

/// REQ-3988: a usage collection holds no snapshot while it waits on a
/// store. A command that reclaims memos then must not outdate it, because
/// no change follows that would start another.
#[tokio::test]
async fn a_command_wave_keeps_the_revision_background_work_is_of() {
    let mut state = vlie_lsp_tests::state::closed_state();
    let revision = state.workspace.db_mutations;
    let background = state.snapshot_version();
    let snapshot = state.command_wave(revision).unwrap();
    assert_eq!(state.workspace.db_mutations, revision);
    assert_eq!(state.snapshot_version(), background);
    // A live snapshot still holds the next wave up.
    assert!(matches!(
        state.command_wave(revision),
        Err(SessionError::Busy)
    ));
    drop(snapshot);
    assert!(state.command_wave(revision).is_ok());
}

/// If one editor saves its text while another still differs, the command
/// uses the remaining divergent buffer and labels both text selections.
#[tokio::test]
async fn a_saved_buffer_does_not_hide_another_editors_unsaved_text() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("A.java");
    std::fs::write(&path, "class A {}").unwrap();
    let mut state = vlie_lsp_tests::state::closed_state();
    state.roots.push(root.path().to_path_buf());
    let report = vlie_workspace::bootstrap_workspace(
        &mut state.workspace.db,
        &mut state.workspace.vfs,
        root.path(),
    );
    state.workspace.layout = report.layout;
    let file = state.workspace.vfs.lookup(&path).unwrap();
    let canonical = Vfs::canonical_path(&path);
    let first = Arc::<str>::from("class A {");
    let second = Arc::<str>::from("class A { int n; }");
    state.workspace.overlays.set(
        1,
        canonical.clone(),
        first.clone(),
        overlays::Document {
            uri: vlie_lsp_protocol::uri::from_path(&path),
            version: 1,
            encoding: Default::default(),
        },
    );
    state.workspace.overlays.set(
        2,
        canonical.clone(),
        second.clone(),
        overlays::Document {
            uri: vlie_lsp_protocol::uri::from_path(&path),
            version: 1,
            encoding: Default::default(),
        },
    );
    state.workspace.vfs.set_overlay(file, second.clone());
    apply_vfs_changes(
        &mut state.workspace.db,
        &[VfsChange::modify(file, second.clone(), Durability::LOW)],
    );
    std::fs::write(&path, second.as_bytes()).unwrap();
    let revision = state.snapshot_version();
    for (source, expected) in [(TextSource::Overlay, &first), (TextSource::Disk, &second)] {
        state
            .with_workspace(source, None, |view| {
                assert_eq!(view.unsaved, std::slice::from_ref(&canonical));
                assert_eq!(
                    view.db.lookup_file(file).unwrap().content(view.db),
                    expected
                );
            })
            .unwrap();
    }
    assert_eq!(state.workspace.vfs.content(file), second);
    assert_eq!(
        state
            .workspace
            .db
            .lookup_file(file)
            .unwrap()
            .content(&state.workspace.db),
        &second
    );
    assert_eq!(state.snapshot_version(), revision);
    let selected = state
        .command_snapshot(TextSource::Overlay, None, Isolation::Shared)
        .unwrap();
    assert!(selected.private.is_some());
    assert_eq!(
        selected.db.lookup_file(file).unwrap().content(&selected.db),
        &first
    );
    assert_eq!(state.workspace.db.outstanding_snapshots(), 0);
}

/// REQ-0767: a private disk read leaves the overlay and revision untouched
/// even when a command unwinds.
#[tokio::test]
async fn disk_turn_restores_unsaved_inputs_after_failure() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("A.java");
    let saved = "class A {}";
    let buffer = "class A {";
    std::fs::write(&path, saved).unwrap();
    let mut state = vlie_lsp_tests::state::closed_state();
    state.roots.push(root.path().to_path_buf());
    let report = vlie_workspace::bootstrap_workspace(
        &mut state.workspace.db,
        &mut state.workspace.vfs,
        root.path(),
    );
    state.workspace.layout = report.layout;
    let file = state.workspace.vfs.lookup(&path).unwrap();
    state.workspace.vfs.set_overlay(file, buffer);
    apply_vfs_changes(
        &mut state.workspace.db,
        &[VfsChange::modify(file, Arc::from(buffer), Durability::LOW)],
    );
    let revision = state.snapshot_version();
    let result: Result<(), SessionError> = state.with_workspace(TextSource::Disk, None, |view| {
        assert_eq!(view.unsaved, &[Vfs::canonical_path(&path)]);
        assert_eq!(
            view.db.lookup_file(file).unwrap().content(view.db).as_ref(),
            saved
        );
        panic!("command analysis failed");
    });
    assert!(matches!(result, Err(SessionError::Failed)));
    assert_eq!(state.snapshot_version(), revision);
    assert!(state.workspace.vfs.has_overlay(file));
    assert_eq!(
        state
            .workspace
            .db
            .lookup_file(file)
            .unwrap()
            .content(&state.workspace.db)
            .as_ref(),
        buffer
    );
    state
        .with_workspace(TextSource::Overlay, None, |view| {
            assert_eq!(
                view.db.lookup_file(file).unwrap().content(view.db).as_ref(),
                buffer
            );
        })
        .unwrap();
}

/// REQ-1031: `command_snapshot` with `TextSource::Disk` or a severity floor
/// must build independent inputs without writing the editor revision or
/// invalidating its warm queries.
#[tokio::test]
async fn command_snapshot_with_disk_or_floor_isolates_db_across_restore_write() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("A.java");
    let saved = "class A {}";
    let buffer = "class A { int x; }";
    std::fs::write(&path, saved).unwrap();
    let mut state = vlie_lsp_tests::state::closed_state();
    state.roots.push(root.path().to_path_buf());
    let report = vlie_workspace::bootstrap_workspace(
        &mut state.workspace.db,
        &mut state.workspace.vfs,
        root.path(),
    );
    state.workspace.layout = report.layout;
    let file = state.workspace.vfs.lookup(&path).unwrap();
    state.workspace.vfs.set_overlay(file, buffer);
    apply_vfs_changes(
        &mut state.workspace.db,
        &[VfsChange::modify(file, Arc::from(buffer), Durability::LOW)],
    );

    assert!(state.reload_project_configs(|_| true));
    let logs = vlie_lsp_session::idle::test_utils::log_queries(&mut state);
    let source = state.workspace.db.lookup_file(file).unwrap();
    let expected = vlie_parse_queries::queries::full_cst(&state.workspace.db, source);
    vlie_lsp_tests::state::full_parses(&logs);
    let revision = state.snapshot_version();
    let owner_floor = state.workspace.db.diagnostics_configs()[0]
        .1
        .min_severity(&state.workspace.db);

    let snapshot = state
        .command_snapshot(
            TextSource::Disk,
            Some(vlie_diagnostics::Severity::Error),
            Isolation::Shared,
        )
        .expect("disk and severity selection creates a private revision");
    assert_eq!(state.snapshot_version(), revision);
    assert_eq!(
        state.workspace.db.diagnostics_configs()[0]
            .1
            .min_severity(&state.workspace.db),
        owner_floor
    );
    assert_eq!(
        snapshot.db.diagnostics_configs()[0]
            .1
            .min_severity(&snapshot.db),
        Some(vlie_diagnostics::Severity::Error)
    );
    assert_eq!(
        vlie_parse_queries::queries::full_cst(&state.workspace.db, source),
        expected
    );
    assert_eq!(vlie_lsp_tests::state::full_parses(&logs), 0);
    assert_eq!(
        state.workspace.db.outstanding_snapshots(),
        0,
        "returned disk/floor snapshot must not share Salsa storage with the writer db"
    );
    assert_eq!(
        snapshot
            .db
            .lookup_file(file)
            .unwrap()
            .content(&snapshot.db)
            .as_ref(),
        saved
    );
    let editor_snapshot = state.workspace.db.clone();
    state
        .with_workspace(
            TextSource::Disk,
            Some(vlie_diagnostics::Severity::Warning),
            |view| {
                assert_eq!(
                    view.db.lookup_file(file).unwrap().content(view.db).as_ref(),
                    saved
                );
            },
        )
        .unwrap();
    assert_eq!(
        editor_snapshot
            .lookup_file(file)
            .unwrap()
            .content(&editor_snapshot)
            .as_ref(),
        buffer
    );
    drop(editor_snapshot);

    // Subsequent main-loop write succeeds even while `snapshot` is held on the same thread.
    state.before_db_mutation(Update::Document);
    apply_vfs_changes(
        &mut state.workspace.db,
        &[VfsChange::modify(
            file,
            Arc::from("class A { int y; }"),
            Durability::LOW,
        )],
    );
    drop(snapshot);
}
