// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Directories read off the writer, and the requests that wait for them.

use std::path::{Path, PathBuf};

use async_lsp::ErrorCode;
use vlie_lsp_disk_changes::rescan::Rescanned;
use vlie_lsp_disk_changes::{EventPlan, Membership};
use vlie_vfs::ChangeKind::{Created, Deleted, Modified};
use vlie_vfs::{ChangeKind, DiskStage, FileDurability, RawFileEvent};

use crate::support::{GENERATION, Workspace, event};

fn rescanned(stage: DiskStage) -> Rescanned {
    Rescanned {
        generation: GENERATION,
        stage: Ok(stage),
    }
}

/// Apply `stage` if the workspace still takes it, and tell which files it
/// changed, by their names.
fn land(workspace: &mut Workspace, stage: DiskStage) -> Option<Vec<(String, ChangeKind)>> {
    let stage = workspace
        .membership
        .accept_rescan(GENERATION, rescanned(stage))?
        .unwrap();
    let validated = workspace
        .vfs
        .apply_disk_stage(stage, |_| FileDurability::Medium);
    let name = |path: &str| {
        let path = Path::new(path).strip_prefix(&workspace.root).unwrap();
        path.to_str().unwrap().to_owned()
    };
    let mut changes: Vec<_> = validated
        .changes
        .iter()
        .map(|change| (name(&change.path), change.kind))
        .collect();
    changes.sort_by(|a, b| a.0.cmp(&b.0));
    Some(changes)
}

/// Plan `events`, all of which the writer can read at once.
fn settle(workspace: &mut Workspace, events: Vec<RawFileEvent>) {
    let count = events.len();
    let EventPlan::Immediate { events, rescans } = workspace.membership.plan_events(events) else {
        panic!("no file operation holds them");
    };
    assert_eq!((events.len(), rescans.len()), (count, 0));
}

/// REQ-8633: a rescan of a directory finds what its watcher missed, edits,
/// arrivals and deletions, and is over once it is taken.
#[test]
fn a_rescan_repairs_what_was_missed() {
    let mut workspace = Workspace::of(&[("A.java", "class A {}"), ("B.java", "class B {}")]);
    workspace.write("A.java", "class A { int x; }");
    workspace.remove("B.java");
    workspace.write("sub/C.kt", "class C");
    let root = workspace.root.clone();
    let plan = workspace
        .membership
        .prepare_rescan(&workspace.vfs, [event(&root, Created)]);
    let late = workspace.vfs.prepare_disk_stage(&[event(&root, Created)]);
    assert_eq!(
        land(&mut workspace, plan.read()).unwrap(),
        [
            ("A.java".to_owned(), Modified),
            ("B.java".to_owned(), Deleted),
            ("sub/C.kt".to_owned(), Created),
        ]
    );
    assert!(land(&mut workspace, late.read()).is_none());
}

/// Each report extends the batch, by path and in the order of arrival, so
/// the latest read covers all that an earlier one was asked for.
#[test]
fn a_later_rescan_covers_the_ones_it_supersedes() {
    let mut workspace = Workspace::of(&[("A.java", "class A {}")]);
    let dirs: Vec<PathBuf> = ["one", "two"]
        .iter()
        .map(|dir| {
            workspace.write(&format!("{dir}/{dir}.kt"), dir);
            workspace.root.join(dir)
        })
        .collect();
    let first = workspace
        .membership
        .prepare_rescan(&workspace.vfs, [event(&dirs[0], Created)])
        .read();
    workspace.write("one/Late.kt", "late");
    let latest = workspace
        .membership
        .prepare_rescan(
            &workspace.vfs,
            [
                event(&dirs[1], Deleted),
                event(&dirs[1], Created),
                event(&dirs[0], Created),
            ],
        )
        .read();
    let mut names: Vec<_> = land(&mut workspace, latest)
        .unwrap()
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    names.sort();
    assert_eq!(names, ["one/Late.kt", "one/one.kt", "two/two.kt"]);
    assert!(
        land(&mut workspace, first).is_none(),
        "the superseded read has nothing left to tell"
    );
}

/// A reload replaced the database, so a read of the earlier one is dropped
/// and the rescan that is under way stays.
#[test]
fn a_rescan_of_another_generation_is_dropped() {
    let mut workspace = Workspace::of(&[]);
    workspace.write("A.java", "class A {}");
    let root = workspace.root.clone();
    let reports = [event(&root, Created)];
    let read = |workspace: &Workspace| workspace.vfs.prepare_disk_stage(&reports).read();
    let stage = read(&workspace);
    assert!(
        land(&mut workspace, stage).is_none(),
        "no rescan is under way"
    );
    workspace
        .membership
        .prepare_rescan(&workspace.vfs, reports.clone());
    for (generation, message) in [(GENERATION - 1, "early"), (GENERATION + 1, "late")] {
        let stale = Rescanned {
            generation,
            stage: Err(message.to_owned()),
        };
        assert!(
            workspace
                .membership
                .accept_rescan(GENERATION, stale)
                .is_none(),
            "{message}"
        );
    }
    let stage = read(&workspace);
    assert_eq!(
        land(&mut workspace, stage).unwrap(),
        [("A.java".to_owned(), Created)]
    );
}

/// A read that failed is passed on and is over, so the next report starts
/// another.
#[test]
fn a_failed_rescan_ends() {
    let workspace = Workspace::of(&[]);
    let mut membership = Membership::default();
    membership.prepare_rescan(&workspace.vfs, [event(&workspace.root, Created)]);
    let failed = Rescanned {
        generation: GENERATION,
        stage: Err("the job ended".to_owned()),
    };
    let taken = membership.accept_rescan(GENERATION, failed).unwrap();
    assert_eq!(taken.err().unwrap(), "the job ended");
    let stage = workspace.vfs.prepare_disk_stage(&[]).read();
    let late = membership.accept_rescan(GENERATION, rescanned(stage));
    assert!(late.is_none());
}

/// REQ-8800: what the writer read after the walk is newer, for a file and
/// for all below a directory, and a file beside them takes the walk's read.
#[test]
fn a_rescan_leaves_what_was_settled_while_it_read() {
    let mut workspace = Workspace::of(&[
        ("A.java", "class A {}"),
        ("B.java", "class B {}"),
        ("sub/C.java", "class C {}"),
    ]);
    for name in ["A.java", "B.java", "sub/C.java"] {
        workspace.write(name, "class Staged {}");
    }
    let root = workspace.root.clone();
    let stage = workspace
        .membership
        .prepare_rescan(&workspace.vfs, [event(&root, Created)])
        .read();
    settle(
        &mut workspace,
        vec![
            event(root.join("A.java"), Modified),
            event(root.join("sub"), Deleted),
        ],
    );
    assert_eq!(
        land(&mut workspace, stage).unwrap(),
        [("B.java".to_owned(), Modified)]
    );
}

/// A rescan that begins after a file was settled reads the file anew, so
/// what was settled before no longer counts.
#[test]
fn a_rescan_reads_what_was_settled_before_it_began() {
    let mut workspace = Workspace::of(&[("A.java", "class A {}")]);
    let root = workspace.root.clone();
    let source = root.join("A.java");
    settle(&mut workspace, vec![event(&source, Modified)]);
    workspace
        .membership
        .prepare_rescan(&workspace.vfs, [event(&root, Created)]);
    settle(&mut workspace, vec![event(&source, Modified)]);
    workspace.write("A.java", "class A { int later; }");
    let stage = workspace
        .membership
        .prepare_rescan(&workspace.vfs, [])
        .read();
    assert_eq!(
        land(&mut workspace, stage).unwrap(),
        [("A.java".to_owned(), Modified)]
    );
}

/// A reload forgets the directories and fails the requests that waited for
/// them, because the batch they need is gone.
#[tokio::test]
async fn a_reload_fails_the_file_operations_it_interrupts() {
    let workspace = Workspace::of(&[]);
    let mut membership = Membership::default();
    membership.begin_file_operations();
    membership.prepare_rescan(&workspace.vfs, [event(&workspace.root, Created)]);
    let wait = membership.wait_for_file_operations().unwrap();
    membership.forget();
    let stage = workspace.vfs.prepare_disk_stage(&[]).read();
    let late = membership.accept_rescan(GENERATION, rescanned(stage));
    assert!(late.is_none());
    assert!(!membership.operations_required());
    assert_eq!(
        wait.ready().await.unwrap_err().code,
        ErrorCode::REQUEST_FAILED
    );
}

/// REQ-9868: every request that waits gets the outcome of its batch, and a
/// request after it waits for nothing.
#[tokio::test]
async fn requests_wait_for_the_outcome_of_their_batch() {
    for failure in [None, Some("could not read /w/A.java")] {
        let mut membership = Membership::default();
        assert!(!membership.operations_required());
        assert!(membership.wait_for_file_operations().is_none());
        assert!(!membership.finish_operations(Ok(())), "nothing waited");
        membership.begin_file_operations();
        let early = membership.wait_for_file_operations().unwrap();
        // Another operation before the first is applied joins its batch.
        membership.begin_file_operations();
        let late = membership.wait_for_file_operations().unwrap();
        assert!(membership.operations_required());
        let result = failure.map_or(Ok(()), |message| Err(message.to_owned()));
        assert!(membership.finish_operations(result));
        assert!(membership.wait_for_file_operations().is_none());
        // A batch that begins now is not the one they waited for.
        membership.begin_file_operations();
        for wait in [early, late] {
            let error = wait.ready().await.err();
            let told = error
                .as_ref()
                .map(|error| (error.code, error.message.as_str()));
            assert_eq!(
                told,
                failure.map(|message| (ErrorCode::REQUEST_FAILED, message))
            );
        }
    }
}

/// A request is not answered as if the batch were applied when it isn't yet,
/// and a workspace that closes meanwhile fails it.
#[tokio::test]
async fn a_closed_workspace_fails_the_requests_that_wait() {
    let mut membership = Membership::default();
    membership.begin_file_operations();
    let mut wait = Box::pin(membership.wait_for_file_operations().unwrap().ready());
    tokio::select! {
        biased;
        settled = &mut wait => panic!("the batch is open: {settled:?}"),
        () = tokio::task::yield_now() => {}
    }
    drop(membership);
    assert_eq!(wait.await.unwrap_err().code, ErrorCode::REQUEST_FAILED);
}
