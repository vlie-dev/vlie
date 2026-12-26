// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Races after a transaction has released its snapshot but before admission.

use std::time::{Duration, Instant};

use super::*;

#[derive(Clone, Copy)]
enum SnapshotChange {
    Change,
    Close,
    Open,
    Disk,
}

/// The first commit holds the actor's admission lock while the second
/// prepares its transaction. The daemon's admission log establishes that
/// preparation completed before the test changes any buffer or disk text.
fn change_after_snapshot(change_kind: SnapshotChange) {
    let world = project();
    world.write("src/C.java", "class C {}\n");
    trust(&world);
    let mut editor = capable(&world);
    let java = world.root().join("src/A.java");
    let kotlin = world.root().join("src/B.kt");
    let third = world.root().join("src/C.java");
    open(&mut editor, &java, SAVED);
    open(&mut editor, &third, "class C {}\n");
    if matches!(change_kind, SnapshotChange::Change | SnapshotChange::Close) {
        open(&mut editor, &kotlin, KOTLIN);
    }
    let mut agent = world.agent();
    let warm = agent.eval(&json!({"script": "workspace.files().total", "no_sync": true}));
    assert_eq!(warm["isError"], false, "{warm}");
    let first = world.start_on_root(&cli_args("tx.replace('src/C.java', 6, 7, 'Z')"));
    let forward = request(&editor);
    assert_document(&forward, &third, 1, "class Z {}\n");
    let event = "a prepared transaction awaits editor admission";
    let before = world.logged(event);
    std::thread::scope(|scope| {
        let second = scope.spawn(move || {
            let answer = agent.eval(&json!({"script": MIXED, "mode": "commit",
                "allow_dirty": true, "no_sync": true}));
            agent.finish();
            answer["structuredContent"].clone()
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        while world.logged(event) == before {
            assert!(
                Instant::now() < deadline,
                "the second transaction reaches admission"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        match change_kind {
            SnapshotChange::Change => change(&mut editor, &kotlin, 2, DISK_CHANGE),
            SnapshotChange::Close => editor.send(&json!({"jsonrpc": "2.0",
            "method": "textDocument/didClose", "params": {
                "textDocument": {"uri": file_uri(&kotlin)}
            }})),
            SnapshotChange::Open => open(&mut editor, &kotlin, KOTLIN),
            SnapshotChange::Disk => fs::write(&kotlin, DISK_CHANGE).unwrap(),
        }
        no_edit(&mut editor, &java);
        change(&mut editor, &third, 2, "class Z {}\n");
        reply(&mut editor, &forward, &json!({"applied": true}));
        status(&output_json(&first.output()), "committed");
        let answer = second.join().unwrap();
        status(&answer, "conflict");
        let reason = answer["tx"]["error"].as_str().unwrap();
        assert!(
            reason.contains("since the snapshot") || reason.contains("changed on disk"),
            "{answer}"
        );
        assert_eq!(fs::read_to_string(&java).unwrap(), SAVED);
        let expected = if matches!(change_kind, SnapshotChange::Disk) {
            DISK_CHANGE
        } else {
            KOTLIN
        };
        assert_eq!(fs::read_to_string(&kotlin).unwrap(), expected);
        no_edit(&mut editor, &java);
    });
}

#[test]
fn editor_transaction_refuses_buffer_changed_after_snapshot() {
    change_after_snapshot(SnapshotChange::Change);
}
#[test]
fn editor_transaction_refuses_buffer_closed_after_snapshot() {
    change_after_snapshot(SnapshotChange::Close);
}
#[test]
fn editor_transaction_refuses_buffer_opened_after_snapshot() {
    change_after_snapshot(SnapshotChange::Open);
}
#[test]
fn editor_transaction_preflights_stale_disk_before_editor_edit() {
    change_after_snapshot(SnapshotChange::Disk);
}
