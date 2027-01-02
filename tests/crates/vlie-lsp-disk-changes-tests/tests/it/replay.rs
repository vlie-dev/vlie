// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Rereading what was reported while the workspace was indexed (REQ-8633).

use salsa::Setter as _;
use vlie_lsp_disk_changes::replay::validate_replay;
use vlie_salsa::{Db as _, VlieDatabase};
use vlie_vfs::ChangeKind::{Created, Deleted, Modified};
use vlie_vfs::{ChangeKind, FileDurability, RawFileEvent};

use crate::support::{Workspace, event};

/// What replaying `events` changes, by name, kind and text.
fn replay(workspace: &mut Workspace, events: &[RawFileEvent]) -> Vec<(String, ChangeKind, String)> {
    let validated = validate_replay(&workspace.db, &mut workspace.vfs, events);
    assert!(validated.unread.is_empty(), "{:?}", validated.unread);
    let root = vlie_path(&workspace.root);
    validated
        .changes
        .iter()
        .map(|change| {
            let name = change.path.strip_prefix(&root).unwrap();
            assert_eq!(change.durability, FileDurability::Medium, "{name}");
            (name.to_owned(), change.kind, change.new_content.to_string())
        })
        .collect()
}

/// The prefix of a logical path below `root`.
fn vlie_path(root: &std::path::Path) -> String {
    format!("{}/", root.to_str().unwrap())
}

fn change(name: &str, kind: ChangeKind, text: &str) -> (String, ChangeKind, String) {
    (name.to_owned(), kind, text.to_owned())
}

/// A report whose text the scan had read already changes nothing, and one
/// the scan was too early for changes its file.
#[test]
fn a_member_changes_only_with_its_text() {
    let mut workspace = Workspace::of(&[("A.java", "class A {}"), ("B.java", "class B {}")]);
    let same = workspace.root.join("A.java");
    let edited = workspace.write("B.java", "class B { int x; }");
    assert_eq!(
        replay(
            &mut workspace,
            &[event(same, Created), event(edited, Created)]
        ),
        [change("B.java", Modified, "class B { int x; }")]
    );
}

#[test]
fn a_file_the_scan_missed_arrives_and_one_that_went_leaves() {
    let mut workspace = Workspace::of(&[("A.java", "class A {}")]);
    let added = workspace.write("N.kt", "class N");
    let gone = workspace.remove("A.java");
    assert_eq!(
        replay(
            &mut workspace,
            &[event(added, Modified), event(gone, Modified)]
        ),
        [
            change("N.kt", Created, "class N"),
            change("A.java", Deleted, "")
        ]
    );
}

/// The VFS can hold the text of a file whose input the scan didn't install.
/// The reread finds no difference, and the file is missing all the same.
#[test]
fn a_file_without_an_input_is_brought_back() {
    let mut workspace = Workspace::of(&[("A.java", "class A {}")]);
    let held = workspace.write("N.java", "class N {}");
    workspace.hold("N.java");
    let twice = [event(&held, Modified), event(&held, Created)];
    assert_eq!(
        replay(&mut workspace, &twice),
        [change("N.java", Created, "class N {}")],
        "it is brought back once"
    );
}

/// An input alone is no membership: an editor can have given it one.
#[test]
fn a_file_the_workspace_does_not_list_is_brought_back() {
    let mut workspace = Workspace::of(&[("A.java", "class A {}"), ("B.java", "class B {}")]);
    let kept = workspace.file("A.java");
    let list = workspace.db.workspace().unwrap();
    list.set_files(&mut workspace.db).to([kept].into());
    let unlisted = workspace.root.join("B.java");
    assert!(workspace.text("B.java").is_some());
    assert_eq!(
        replay(&mut workspace, &[event(&unlisted, Modified)]),
        [change("B.java", Created, "class B {}")]
    );
    // New text of such a file is an arrival too, whatever the VFS held.
    workspace.write("B.java", "class B { int x; }");
    assert_eq!(
        replay(&mut workspace, &[event(&unlisted, Modified)]),
        [change("B.java", Created, "class B { int x; }")]
    );
}

/// A deletion stays one, for a file that is missing from the list too, and
/// one that is repeated says nothing.
#[test]
fn a_deletion_brings_nothing_back() {
    let mut workspace = Workspace::of(&[("A.java", "class A {}")]);
    workspace.write("N.java", "class N {}");
    workspace.hold("N.java");
    let gone = workspace.remove("N.java");
    assert_eq!(
        replay(&mut workspace, &[event(&gone, Deleted)]),
        [change("N.java", Deleted, "")]
    );
    assert_eq!(replay(&mut workspace, &[event(&gone, Deleted)]), []);
    assert_eq!(replay(&mut workspace, &[event(&gone, Modified)]), []);
}

/// REQ-1085: what an editor holds has the editor's text. The close asks for
/// the disk's.
#[test]
fn a_file_an_editor_holds_is_left_alone() {
    let mut workspace = Workspace::of(&[("A.java", "class A {}")]);
    let open = workspace.write("N.java", "class N {}");
    let file = workspace.hold("N.java");
    workspace.vfs.set_overlay(file, "class N { int edited; }");
    assert_eq!(replay(&mut workspace, &[event(open, Modified)]), []);
}

/// A path outside what the folders index is no source, held or not.
#[test]
fn an_excluded_or_unknown_path_is_passed_over() {
    let mut workspace = Workspace::of(&[("A.java", "class A {}")]);
    let text = workspace.write("notes.txt", "notes");
    let excluded = workspace.write(".git/N.java", "class N {}");
    workspace.hold(".git/N.java");
    let reader = workspace.vfs.disk_reader();
    assert!(!reader.admits_path(&excluded), "the case is of its kind");
    let dir = workspace.root.clone();
    assert_eq!(
        replay(
            &mut workspace,
            &[
                event(text, Created),
                event(excluded, Created),
                event(dir, Modified)
            ]
        ),
        []
    );
}

/// Before the first scan lands there is no list, so an input is all a file
/// can have.
#[test]
fn without_a_workspace_only_the_input_counts() {
    let mut workspace = Workspace::of(&[("A.java", "class A {}")]);
    let source = workspace.root.join("A.java");
    workspace.db = VlieDatabase::new();
    assert_eq!(
        replay(&mut workspace, &[event(source, Modified)]),
        [change("A.java", Created, "class A {}")]
    );
}

/// A file that can't be read is named for a retry and brings no text of an
/// earlier read back.
#[cfg(unix)]
#[test]
fn an_unreadable_file_is_reported_and_not_brought_back() {
    use std::os::unix::fs::PermissionsExt;
    let mut workspace = Workspace::of(&[]);
    let path = workspace.write("N.java", "class N {}");
    workspace.hold("N.java");
    std::fs::set_permissions(&path, PermissionsExt::from_mode(0o000)).unwrap();
    // Root reads every file, so there is no failure to see.
    if std::fs::read(&path).is_ok() {
        return;
    }
    let validated = validate_replay(&workspace.db, &mut workspace.vfs, &[event(&path, Modified)]);
    assert_eq!(validated.unread, [path]);
    assert!(validated.changes.is_empty());
}

/// A file that several compilations read has an input for each. It is there
/// only when all of them are, or one compilation would miss it.
#[test]
fn a_file_one_compilation_misses_is_brought_back() {
    let mut workspace = Workspace::of(&[("A.java", "class A {}")]);
    let source = workspace.root.join("A.java");
    assert_eq!(replay(&mut workspace, &[event(&source, Modified)]), []);
    let file = workspace.file("A.java");
    workspace.vfs.add_view(file);
    assert_eq!(
        replay(&mut workspace, &[event(&source, Modified)]),
        [change("A.java", Created, "class A {}")]
    );
}
