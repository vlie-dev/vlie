// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Private instrumentation of attached editor transactions.

use std::path::Path;
use std::sync::Arc;

use vlied_tests::editor::{Editor, folder};

use super::WorkspaceSession;

mod sharing;

/// REQ-6221: split commits compare each touched connection-owned buffer once.
#[test]
fn editor_transaction_revision_membership_is_indexed_by_connection_and_path() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let file = root.join("A.java");
    std::fs::write(&file, "class A {}\n").unwrap();
    let mut editor = Editor::open(&[&root]);
    editor.edit(&file, "class Edit {}\n");
    editor.has_applied(&root, &file, "class Edit {}\n");
    let actor = editor.endpoint.attached_actor().unwrap();
    let buffer = actor
        .open_buffers()
        .into_iter()
        .find(|buffer| buffer.path == file)
        .unwrap();
    crate::script::transaction::assert_buffer_revision_work(&buffer);
}
