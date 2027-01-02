// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which reports the writer applies at once, and what applying them does.

use std::path::{Path, PathBuf};

use vlie_lsp_disk_changes::{
    EventPlan, Membership, is_build_file, operation_result, record_unread,
};
use vlie_test_mocks::lsp::Wire;
use vlie_vfs::ChangeKind::{Created, Deleted, Modified};
use vlie_vfs::{ChangeKind, DiskValidation, RawFileEvent, Vfs};
use vlie_workspace::SourceLayout;

use crate::support::{Workspace, event, told};

/// A plan as the events it applies at once, those it walks, and those it
/// keeps together.
type Plan = [Vec<(PathBuf, ChangeKind)>; 3];

fn plan(membership: &mut Membership, events: &[RawFileEvent]) -> Plan {
    let owned = |events: Vec<RawFileEvent>| {
        events
            .into_iter()
            .map(|event| (event.path, event.kind))
            .collect()
    };
    match membership.plan_events(events.to_vec()) {
        EventPlan::Immediate { events, rescans } => [owned(events), owned(rescans), Vec::new()],
        EventPlan::Stage(events) => [Vec::new(), Vec::new(), owned(events)],
    }
}

/// A file, a directory and two directories that are no trees to walk: one
/// that is gone, and one whose own entry changed.
fn mixed(dir: &Path) -> [RawFileEvent; 4] {
    std::fs::create_dir(dir.join("pkg")).unwrap();
    std::fs::create_dir(dir.join("touched")).unwrap();
    std::fs::write(dir.join("A.java"), "").unwrap();
    [
        event(dir.join("A.java"), Created),
        event(dir.join("pkg"), Created),
        event(dir.join("gone"), Deleted),
        event(dir.join("touched"), Modified),
    ]
}

fn owned(events: &[RawFileEvent]) -> Vec<(PathBuf, ChangeKind)> {
    told(events)
        .into_iter()
        .map(|(path, kind)| (path.to_path_buf(), kind))
        .collect()
}

/// REQ-6049: only a created directory is a tree to walk. The writer reads
/// the files that the rest of the report names.
#[test]
fn only_created_directories_are_left_to_a_walk() {
    let dir = tempfile::tempdir().unwrap();
    let events = mixed(dir.path());
    let [file, tree, gone, touched] = events.clone();
    let mut membership = Membership::default();
    assert_eq!(
        plan(&mut membership, &events),
        [owned(&[file, gone, touched]), owned(&[tree]), Vec::new()]
    );
    assert_eq!(plan(&mut membership, &[]), Plan::default());
}

/// REQ-9868: a file operation shows no half of itself, so a report with a
/// tree to walk stays whole, and one without is applied at once.
#[test]
fn a_file_operation_keeps_a_report_with_a_directory_together() {
    let dir = tempfile::tempdir().unwrap();
    let events = mixed(dir.path());
    let mut membership = Membership::default();
    membership.begin_file_operations();
    assert_eq!(
        plan(&mut membership, &events),
        [Vec::new(), Vec::new(), owned(&events)]
    );
    let files = [events[0].clone(), events[2].clone()];
    assert_eq!(
        plan(&mut membership, &files),
        [owned(&files), Vec::new(), Vec::new()]
    );
}

/// While the tree of a file operation is read, a file that changes joins
/// the batch, or it would be applied before what came first.
#[test]
fn a_report_during_a_staged_file_operation_joins_it() {
    let dir = tempfile::tempdir().unwrap();
    let events = mixed(dir.path());
    let file = [events[0].clone()];
    let mut membership = Membership::default();
    membership.begin_file_operations();
    membership.prepare_rescan(&Vfs::new(), [events[1].clone()]);
    assert_eq!(
        plan(&mut membership, &file),
        [Vec::new(), Vec::new(), owned(&file)]
    );
    assert!(membership.finish_operations(Ok(())));
    assert_eq!(
        plan(&mut membership, &file),
        [owned(&file), Vec::new(), Vec::new()],
        "an ordinary rescan holds no file back"
    );
}

#[test]
fn build_files_and_sources_are_told_apart() {
    for (path, build) in [
        ("/w/app/build.gradle.kts", true),
        ("/w/app/other.gradle", true),
        ("/w/pom.xml", true),
        ("/w/MODULE.bazel", true),
        ("/w/WORKSPACE.bazel", true),
        ("/w/WORKSPACE", true),
        ("/w/app/BUILD.bazel", true),
        ("/w/app/BUILD", true),
        ("/w/tools/defs.bzl", true),
        ("/w/App.java", false),
        ("/w/App.kts", false),
        // Gradle makes this directory at every build (REQ-9824).
        ("/w/.gradle", false),
    ] {
        assert_eq!(is_build_file(Path::new(path)), build, "{path}");
    }
}

/// A request that waits for a file operation can't get a complete result
/// from sources that were not read.
#[test]
fn an_unread_source_fails_the_file_operation() {
    assert_eq!(operation_result(&DiskValidation::default()), Ok(()));
    let validated = DiskValidation {
        unread: vec!["/w/First.java".into(), "/w/Second.java".into()],
        ..DiskValidation::default()
    };
    let message = operation_result(&validated).unwrap_err();
    assert!(message.contains("/w/First.java"), "{message}");
}

/// REQ-9822: what could not be read is logged once for a batch, and the
/// layout keeps every path for the next discovery.
#[tokio::test]
async fn unread_paths_are_logged_and_kept_for_discovery() {
    let (client, mut wire) = Wire::capture();
    let mut layout = SourceLayout::default();
    record_unread(&client, &mut layout, &mut DiskValidation::default());
    let unread = [PathBuf::from("/w/A.kt"), PathBuf::from("/w/B.kt")];
    let mut validated = DiskValidation {
        unread: unread.to_vec(),
        ..DiskValidation::default()
    };
    record_unread(&client, &mut layout, &mut validated);
    assert!(validated.unread.is_empty(), "the layout has them");
    let kept: Vec<_> = layout.unread_paths().collect();
    assert_eq!(kept.len(), 2);
    for path in &unread {
        assert!(kept.contains(&path.as_path()), "{path:?}");
    }
    let message = wire.next().await;
    assert_eq!(message["method"], "window/logMessage");
    assert_eq!(message["params"]["type"], 1, "{message}");
    let text = message["params"]["message"].as_str().unwrap();
    assert!(
        text.contains("2 changed") && text.contains("/w/A.kt"),
        "{text}"
    );
}

/// REQ-8800, REQ-9868: a batch gives a member its new text, takes a deleted
/// one out and lists an arrival at once, and the usage lists follow.
#[test]
fn a_batch_edits_removes_and_places_files() {
    let mut workspace = Workspace::of(&[("A.java", "class A {}"), ("B.java", "class B {}")]);
    assert_eq!(workspace.tracked(), ["A.java", "B.java"]);
    let edited = workspace.write("A.java", "class A { int x; }");
    let removed = workspace.remove("B.java");
    let arrived = workspace.write("C.kt", "class C");
    workspace.report(&[
        event(edited, Modified),
        event(removed, Deleted),
        event(arrived, Created),
    ]);
    assert_eq!(workspace.members(), ["A.java", "C.kt"]);
    assert_eq!(workspace.tracked(), ["A.java", "C.kt"]);
    assert_eq!(workspace.text("A.java").unwrap(), "class A { int x; }");
    assert_eq!(workspace.text("B.java"), None);
    assert_eq!(workspace.text("C.kt").unwrap(), "class C");
    let arrival = workspace.file("C.kt");
    assert!(workspace.membership.waits_for(arrival));
    assert!(!workspace.membership.waits_for(workspace.file("A.java")));
    assert!(workspace.membership.discovery_pending());
}

/// New text of a member changes no membership, so nothing is discovered.
#[test]
fn an_edit_alone_needs_no_discovery() {
    let mut workspace = Workspace::of(&[("A.java", "class A {}")]);
    let edited = workspace.write("A.java", "class A { int x; }");
    workspace.report(&[event(edited, Modified)]);
    assert!(!workspace.membership.discovery_pending());
    assert_eq!(workspace.members(), ["A.java"]);
}

/// An editor's text is authoritative for a file it holds, so the file waits
/// for the close, unlisted and uncounted (REQ-1085).
#[test]
fn an_arrival_an_editor_holds_is_not_placed() {
    let mut workspace = Workspace::of(&[("A.java", "class A {}")]);
    workspace.write("N.java", "class N {}");
    let file = workspace.hold("N.java");
    assert!(workspace.vfs.set_overlay(file, "class N { int edited; }"));
    let changes = vec![vlie_vfs::ValidatedChange {
        file,
        new_content: "class N {}".into(),
        new_hash: workspace.vfs.content_hash(file),
        kind: Created,
        language: vlie_vfs::FileLanguage::Java,
        path: workspace.root.join("N.java").to_str().unwrap().into(),
        durability: vlie_vfs::FileDurability::Medium,
        undecodable: None,
    }];
    let summary = vlie_lsp_disk_changes::apply_validated(
        &mut workspace.db,
        &mut workspace.vfs,
        &mut workspace.usages,
        changes,
    );
    assert_eq!(summary.arrived, [file]);
    assert_eq!(workspace.members(), ["A.java"]);
    assert_eq!(workspace.tracked(), ["A.java"]);
}
