// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a discovery of the folders does to the files that wait for it.

use vlie_lsp_disk_changes::Membership;
use vlie_lsp_disk_changes::membership::{Discovered, reconcile};
use vlie_salsa::VlieDatabase;
use vlie_vfs::ChangeKind::{Created, Deleted};
use vlie_vfs::{FileId, Vfs};
use vlie_workspace::Discovery;

use crate::support::{GENERATION, Workspace, event};

/// Arrivals wait across discoveries that deliver nothing, and a reload that
/// replaces the database forgets them with it.
#[test]
fn arrivals_wait_until_a_discovery_or_a_reload() {
    let (first, second, third) = (FileId::new(1), FileId::new(2), FileId::new(3));
    let mut membership = Membership::default();
    assert!(!membership.discovery_pending());
    membership.begin_discovery([first]);
    membership.begin_discovery([second]);
    assert!(membership.discovery_pending());
    membership.cancel_discovery();
    assert!(!membership.discovery_pending());
    // A finite refresh walks by itself and starts no discovery.
    membership.add_arrivals([third]);
    assert!(!membership.discovery_pending());
    for file in [first, second, third] {
        assert!(membership.waits_for(file), "{file:?}");
    }
    assert!(!membership.waits_for(FileId::new(4)));
    membership.begin_discovery([]);
    membership.forget();
    assert!(!membership.discovery_pending());
    for file in [first, second, third] {
        assert!(!membership.waits_for(file), "{file:?}");
    }
}

/// A snapshot for a finite check must not be taken between the halves of a
/// file operation either.
#[test]
fn pending_file_operations_count_as_an_unsettled_membership() {
    let mut membership = Membership::default();
    membership.begin_file_operations();
    assert!(membership.discovery_pending());
    membership.cancel_discovery();
    assert!(membership.discovery_pending(), "the operation is not done");
    assert!(membership.finish_operations(Ok(())));
    assert!(!membership.discovery_pending());
}

/// A discovery puts an arrival where a fresh load does, ahead of the file
/// that was listed before it, and nothing waits for it afterwards.
#[test]
fn a_discovery_confirms_an_arrival_in_its_place() {
    let mut workspace = Workspace::of(&[("Z.java", "class Z {}")]);
    let added = workspace.write("A.java", "class A {}");
    workspace.report(&[event(&added, Created)]);
    assert_eq!(workspace.members(), ["Z.java", "A.java"]);
    let outcome = workspace.discover();
    assert!(outcome.changed && outcome.notify_files_changed);
    assert!(outcome.unread.is_empty());
    assert_eq!(workspace.members(), ["A.java", "Z.java"]);
    assert!(!workspace.membership.waits_for(workspace.file("A.java")));
    assert!(!workspace.membership.discovery_pending());
}

/// A walk that finds what the workspace lists changes nothing, so nothing
/// is computed or sent again.
#[test]
fn a_discovery_of_an_unchanged_folder_changes_nothing() {
    let mut workspace = Workspace::of(&[("A.java", "class A {}"), ("B.kt", "class B")]);
    workspace.membership.begin_discovery([]);
    let outcome = workspace.discover();
    assert!(!outcome.changed && !outcome.notify_files_changed);
    assert_eq!(workspace.members(), ["A.java", "B.kt"]);
    assert_eq!(workspace.tracked(), ["A.java", "B.kt"]);
    assert!(!workspace.membership.discovery_pending());
}

/// A discovery finds files nothing reported, and misses those that went.
#[test]
fn a_discovery_repairs_changes_no_one_reported() {
    let mut workspace = Workspace::of(&[("A.java", "class A {}"), ("B.java", "class B {}")]);
    workspace.remove("A.java");
    workspace.write("sub/C.java", "class C {}");
    assert!(workspace.discover().notify_files_changed);
    assert_eq!(workspace.members(), ["B.java", "sub/C.java"]);
    assert_eq!(workspace.tracked(), ["B.java", "sub/C.java"]);
    assert_eq!(workspace.text("sub/C.java").unwrap(), "class C {}");
    assert_eq!(workspace.text("A.java"), None);
}

/// REQ-7029: a fresh load keeps the first of two files of one text, so an
/// arrival that copies a member leaves again.
#[test]
fn a_copy_of_a_member_is_rejected() {
    let mut workspace = Workspace::of(&[("A.java", "class Same {}")]);
    let copy = workspace.write("Z.java", "class Same {}");
    workspace.report(&[event(&copy, Created)]);
    let file = workspace.file("Z.java");
    assert_eq!(workspace.tracked(), ["A.java", "Z.java"]);
    assert!(workspace.discover().notify_files_changed);
    assert_eq!(workspace.members(), ["A.java"]);
    assert_eq!(workspace.tracked(), ["A.java"]);
    assert!(!workspace.membership.waits_for(file));
}

/// The copy the workspace leaves out is no member, so its departure alters
/// only the record that the other displaces one: the database changes, and
/// no result does.
#[test]
fn the_end_of_an_unlisted_copy_notifies_no_one() {
    let mut workspace = Workspace::of(&[("A.java", "class Same {}"), ("Z.java", "class Same {}")]);
    assert_eq!(workspace.members(), ["A.java"]);
    workspace.remove("Z.java");
    let outcome = workspace.discover();
    assert!(outcome.changed);
    assert!(!outcome.notify_files_changed);
    assert!(!workspace.discover().changed, "the record is current");
}

/// An editor holds an arrival the discovery leaves out, so it waits for the
/// discovery that follows the close.
#[test]
fn an_open_arrival_waits_for_another_discovery() {
    let mut workspace = Workspace::of(&[("A.java", "class Same {}")]);
    let copy = workspace.write("Z.java", "class Same {}");
    workspace.report(&[event(&copy, Created)]);
    let file = workspace.file("Z.java");
    workspace.vfs.set_overlay(file, "class Same {}");
    workspace.discover();
    assert!(workspace.membership.waits_for(file));
    assert!(workspace.tracked().contains(&"Z.java".to_owned()));
    workspace.vfs.remove_overlay(file).unwrap();
    workspace.discover();
    assert!(!workspace.membership.waits_for(file));
    assert_eq!(workspace.members(), ["A.java"]);
    assert_eq!(workspace.tracked(), ["A.java"]);
}

/// REQ-9862: a walk that began before a reload is of another database. It
/// takes none of the files that wait for the walk of this one.
#[test]
fn a_discovery_of_another_generation_is_dropped() {
    let mut workspace = Workspace::of(&[("A.java", "class A {}")]);
    let added = workspace.write("B.java", "class B {}");
    workspace.report(&[event(&added, Created)]);
    workspace.remove("A.java");
    for generation in [GENERATION - 1, GENERATION + 1] {
        let discovery = workspace.discovery();
        let reconciled = reconcile(
            &mut workspace.membership,
            &mut workspace.db,
            &mut workspace.vfs,
            GENERATION,
            Discovered {
                generation,
                discovery,
            },
        );
        assert!(reconciled.is_none(), "{generation}");
        assert!(workspace.membership.discovery_pending());
        assert!(workspace.membership.waits_for(workspace.file("B.java")));
    }
    assert_eq!(workspace.members(), ["A.java", "B.java"]);
    workspace.discover();
    assert_eq!(workspace.members(), ["B.java"]);
}

/// The layout of the latest walk replaces what earlier ones could not read.
#[test]
fn a_discovery_installs_its_own_layout() {
    let mut workspace = Workspace::of(&[("A.java", "class A {}")]);
    let retry = workspace.root.join("Later.java");
    workspace.layout.record_unread([retry]);
    workspace.discover();
    assert_eq!(workspace.layout.unread_paths().count(), 0);
}

/// REQ-8266: a directory that can't be read is no evidence that its files
/// are gone. They stay, and the directory is named for a retry.
#[cfg(unix)]
#[test]
fn an_unreadable_directory_keeps_its_files_and_is_reported() {
    use std::os::unix::fs::PermissionsExt;
    let mut workspace = Workspace::of(&[("A.java", "class A {}"), ("sub/B.java", "class B {}")]);
    let sub = workspace.root.join("sub");
    let mode = |mode| std::fs::set_permissions(&sub, PermissionsExt::from_mode(mode)).unwrap();
    mode(0o000);
    // Root reads every directory, so there is no failure to see.
    let readable = std::fs::read_dir(&sub).is_ok();
    let outcome = workspace.discover();
    mode(0o755);
    assert_eq!(workspace.members(), ["A.java", "sub/B.java"]);
    if !readable {
        assert_eq!(outcome.unread, [sub]);
        assert!(!outcome.notify_files_changed);
    }
}

/// A discovery can end before any folder was indexed, such as after a scan
/// the client cancelled.
#[test]
fn a_database_without_a_workspace_places_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::write(root.join("A.java"), "class A {}").unwrap();
    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let discovery = Discovery::of(&[root], &vfs.disk_reader());
    let mut membership = Membership::default();
    membership.begin_discovery([]);
    let reconciled = reconcile(
        &mut membership,
        &mut db,
        &mut vfs,
        GENERATION,
        Discovered {
            generation: GENERATION,
            discovery,
        },
    )
    .unwrap();
    assert!(!reconciled.changed());
    assert!(!membership.discovery_pending());
}

/// A deletion brings back the copy the deleted file displaced, which only a
/// walk can find.
#[test]
fn a_displaced_copy_returns_when_its_keeper_goes() {
    let mut workspace = Workspace::of(&[("A.java", "class Same {}"), ("Z.java", "class Same {}")]);
    let removed = workspace.remove("A.java");
    workspace.report(&[event(removed, Deleted)]);
    assert!(workspace.members().is_empty());
    assert!(workspace.membership.discovery_pending());
    assert!(workspace.discover().notify_files_changed);
    assert_eq!(workspace.members(), ["Z.java"]);
    assert_eq!(workspace.tracked(), ["Z.java"]);
}
