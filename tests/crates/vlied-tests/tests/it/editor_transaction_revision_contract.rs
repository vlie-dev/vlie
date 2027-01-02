// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Private instrumentation of attached editor transactions.

use std::path::Path;
use std::sync::Arc;

use vlied_tests::editor::{Editor, folder};

use vlie_lsp_editor_state::versioned_edits::OpenBuffer;
use vlied_engine::WorkspaceSession;
use vlied_script_commands::script::transaction::{changed_buffer, inverse_edits};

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
    assert_buffer_revision_work(&buffer);
}

fn assert_buffer_revision_work(buffer: &OpenBuffer) {
    let pinned: Vec<_> = (0..128)
        .map(|id| {
            let mut candidate = buffer.clone();
            candidate.path = buffer.path.with_file_name(format!("F{id}.java"));
            candidate
        })
        .collect();
    let mut current = pinned.clone();
    let pinned_refs: Vec<_> = pinned.iter().collect();
    let (changed, lookups) = crate::count_trace_target(
        "vlied_script_commands::transaction::revision_lookup",
        || changed_buffer(&pinned_refs, &current.iter().collect::<Vec<_>>()),
    );
    assert!(changed.is_none());
    assert_eq!(lookups, pinned.len() * 2);
    current[5].version += 1;
    assert_eq!(
        changed_buffer(&pinned_refs, &current.iter().collect::<Vec<_>>())
            .unwrap()
            .path,
        pinned[5].path
    );
    current[5] = pinned[5].clone();
    current[19].text = "changed".into();
    assert_eq!(
        changed_buffer(&pinned_refs, &current.iter().collect::<Vec<_>>())
            .unwrap()
            .path,
        pinned[19].path
    );
    current[19] = pinned[19].clone();
    current.remove(22);
    assert_eq!(
        changed_buffer(&pinned_refs, &current.iter().collect::<Vec<_>>())
            .unwrap()
            .path,
        pinned[22].path
    );
    current.insert(22, pinned[22].clone());
    let mut other_connection = pinned[0].clone();
    other_connection.owner += 1;
    current.push(other_connection);
    assert_eq!(
        changed_buffer(&pinned_refs, &current.iter().collect::<Vec<_>>())
            .unwrap()
            .owner,
        pinned[0].owner + 1
    );
    let applied: Vec<_> = pinned
        .iter()
        .map(|buffer| (buffer.clone(), "applied".to_owned()))
        .collect();
    let mut published = pinned.clone();
    for buffer in &mut published {
        buffer.version += 1;
        buffer.text = "applied".into();
    }
    published[3].version -= 1;
    published[4].text = "user change".into();
    published[5].owner += 1;
    let (inverse, inv_lookups) = crate::count_trace_target(
        "vlied_script_commands::transaction::revision_lookup",
        || inverse_edits(&applied.iter().collect::<Vec<_>>(), &published),
    );
    assert_eq!(inv_lookups, pinned.len());
    assert_eq!(inverse.len(), pinned.len() - 3);
    for (buffer, text) in inverse {
        assert_eq!(text, pinned[0].text.as_ref());
        assert!(![&pinned[3].path, &pinned[4].path, &pinned[5].path].contains(&&buffer.path));
    }
}
