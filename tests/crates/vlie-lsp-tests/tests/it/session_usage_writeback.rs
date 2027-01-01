// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use vlie_core::Language;
use vlie_lsp_usage_collection::IndexWrite;
use vlie_salsa::{Durability, VfsChange, Workspace, apply_vfs_changes};
use vlie_vfs::FileLanguage;

#[test]
fn unsaved_declarations_resolve_the_view_in_the_current_storage() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("A.java");
    std::fs::write(&path, "class A { int value() { return 1; } }").unwrap();
    let overlay = "class A { int value() { return 2; } }";
    let mut state = vlie_lsp_tests::state::closed_state();
    let id = state.workspace.vfs.intern_file(&path, FileLanguage::Java);
    state.workspace.vfs.set_overlay(id, overlay);
    let db = &mut state.workspace.db;
    let workspace = Workspace::new(db, Arc::from([id]));
    db.set_workspace_handle(workspace);
    apply_vfs_changes(
        db,
        &[VfsChange::create(
            id,
            overlay.into(),
            Language::Java,
            vlie_core::logical_path(&path),
            Durability::LOW,
        )],
    );
    let write = IndexWrite::new(&state.workspace.usages, &state.roots, &state.workspace.vfs);
    let prepared = write.prepare(&state.workspace.db);
    let unsaved = write.unsaved(&prepared);
    assert_eq!(unsaved.len(), 1);
    assert!(unsaved.declares_as_saved(&state.workspace.db));

    vlie_lsp_session::idle::rebuild(&mut state);
    assert!(unsaved.declares_as_saved(&state.workspace.db));
}
