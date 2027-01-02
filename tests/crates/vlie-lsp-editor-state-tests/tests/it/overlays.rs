// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Buffers of several connections over one shared file (SPC-0755).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use vlie_core::ContentHash;
use vlie_lsp_editor_state::overlays::Overlays;
use vlie_lsp_protocol::position::Encoding;

use crate::support::document;

const DISK: &str = "class A {}";

fn set(overlays: &mut Overlays, owner: u64, name: &str, text: &str, version: i32) {
    let path = PathBuf::from(name);
    let document = document(&path, version, Encoding::Utf16);
    overlays.set(owner, path, Arc::from(text), document);
}

fn selected(overlays: &Overlays, name: &str) -> Option<String> {
    overlays
        .selected(Path::new(name), ContentHash::of(DISK))
        .map(|text| text.to_string())
}

#[test]
fn a_connection_reads_back_only_its_own_buffer() {
    let mut overlays = Overlays::default();
    set(&mut overlays, 1, "/w/A.java", "one", 1);
    set(&mut overlays, 2, "/w/A.java", "two", 1);
    let owned = |owner, name: &str| overlays.owned(owner, Path::new(name));
    assert_eq!(owned(1, "/w/A.java").as_deref(), Some("one"));
    assert_eq!(owned(2, "/w/A.java").as_deref(), Some("two"));
    assert_eq!(owned(3, "/w/A.java"), None, "no buffer of this connection");
    assert_eq!(owned(1, "/w/B.java"), None, "no buffer of this file");
}

#[test]
fn a_later_edit_replaces_the_connections_text_and_coordinates() {
    let mut overlays = Overlays::default();
    set(&mut overlays, 1, "/w/A.java", "old", 1);
    let path = PathBuf::from("/w/A.java");
    let next = document(&path, 7, Encoding::Utf8);
    overlays.set(1, path.clone(), Arc::from("new"), next);
    let held: Vec<_> = overlays.documents().collect();
    let [(owner, held_path, buffer)] = held.as_slice() else {
        panic!("one connection holds {} buffers", held.len());
    };
    assert_eq!((*owner, *held_path), (1, path.as_path()));
    assert_eq!(&*buffer.text, "new");
    assert_eq!(buffer.hash, ContentHash::of("new"));
    assert_eq!(buffer.document.version, 7);
    assert_eq!(buffer.document.encoding, Encoding::Utf8);
    assert_eq!(buffer.document.uri.0, "file:///w/A.java");
}

/// The workspace has one text for each file: the last change that is not
/// saved, whichever connection made it.
#[test]
fn the_latest_unsaved_buffer_supplies_the_workspace_text() {
    type OverlayCase<'a> = (&'a str, &'a [(u64, &'a str)], Option<&'a str>);
    let cases: [OverlayCase<'_>; 7] = [
        ("no buffer", &[], None),
        ("one saved buffer", &[(1, DISK)], Some(DISK)),
        ("one unsaved buffer", &[(1, "x")], Some("x")),
        ("two unsaved buffers", &[(1, "x"), (2, "y")], Some("y")),
        (
            "the first connection edits again",
            &[(1, "x"), (2, "y"), (1, "z")],
            Some("z"),
        ),
        (
            "a later saved buffer hides no unsaved one",
            &[(1, "x"), (2, DISK)],
            Some("x"),
        ),
        (
            "an edit back to the saved text gives way",
            &[(1, "x"), (2, "y"), (2, DISK)],
            Some("x"),
        ),
    ];
    for (case, edits, expected) in cases {
        let mut overlays = Overlays::default();
        for &(owner, text) in edits {
            set(&mut overlays, owner, "/w/A.java", text, 1);
        }
        assert_eq!(
            selected(&overlays, "/w/A.java").as_deref(),
            expected,
            "{case}"
        );
    }
}

/// Which buffer counts as saved depends on the disk at the time of the read.
#[test]
fn a_save_moves_the_selection_without_an_edit() {
    let mut overlays = Overlays::default();
    set(&mut overlays, 1, "/w/A.java", "first", 1);
    set(&mut overlays, 2, "/w/A.java", "second", 1);
    let path = Path::new("/w/A.java");
    let after_save = |saved: &str| overlays.selected(path, ContentHash::of(saved)).unwrap();
    assert_eq!(&*after_save("second"), "first");
    assert_eq!(&*after_save("first"), "second");
    assert_eq!(
        &*overlays.selected(path, ContentHash::UNKNOWN).unwrap(),
        "second",
        "no buffer equals a file that was not read"
    );
}

#[test]
fn closing_one_connections_buffer_keeps_the_others() {
    let mut overlays = Overlays::default();
    set(&mut overlays, 1, "/w/A.java", "one", 1);
    set(&mut overlays, 2, "/w/A.java", "two", 1);
    set(&mut overlays, 2, "/w/B.java", "other", 1);
    overlays.remove(2, Path::new("/w/A.java"));
    assert_eq!(selected(&overlays, "/w/A.java").as_deref(), Some("one"));
    assert_eq!(selected(&overlays, "/w/B.java").as_deref(), Some("other"));
    overlays.remove(1, Path::new("/w/A.java"));
    assert_eq!(selected(&overlays, "/w/A.java"), None);
    assert!(!overlays.is_empty(), "the other file is still open");
    overlays.remove(2, Path::new("/w/B.java"));
    assert!(overlays.is_empty());
}

/// The sequence tells a reader of the buffers whether they changed, so it
/// moves with each change and only then.
#[test]
fn the_sequence_counts_edits_and_closed_buffers() {
    let mut overlays = Overlays::default();
    assert_eq!(overlays.sequence(), 0);
    set(&mut overlays, 1, "/w/A.java", "same", 1);
    set(&mut overlays, 1, "/w/A.java", "same", 2);
    assert_eq!(overlays.sequence(), 2, "a new version of the same text");
    overlays.remove(2, Path::new("/w/A.java"));
    overlays.remove(1, Path::new("/w/B.java"));
    assert_eq!(overlays.sequence(), 2, "nothing was open there");
    overlays.remove(1, Path::new("/w/A.java"));
    assert_eq!(overlays.sequence(), 3);
    overlays.remove(1, Path::new("/w/A.java"));
    assert_eq!(overlays.sequence(), 3, "the buffer was closed before");
}

/// A buffer closed and opened again is a later change than the edits between.
#[test]
fn a_reopened_buffer_is_newer_than_edits_made_meanwhile() {
    let mut overlays = Overlays::default();
    set(&mut overlays, 1, "/w/A.java", "one", 5);
    overlays.remove(1, Path::new("/w/A.java"));
    set(&mut overlays, 2, "/w/A.java", "two", 1);
    set(&mut overlays, 1, "/w/A.java", "reopened", 1);
    assert_eq!(
        selected(&overlays, "/w/A.java").as_deref(),
        Some("reopened")
    );
}

#[test]
fn a_snapshot_lists_every_buffer_from_the_oldest_change() {
    let mut overlays = Overlays::default();
    set(&mut overlays, 1, "/w/A.java", "a1", 1);
    set(&mut overlays, 2, "/w/B.java", "b2", 1);
    set(&mut overlays, 2, "/w/A.java", "a2", 1);
    set(&mut overlays, 1, "/w/A.java", "a1 again", 2);
    let snapshot: Vec<_> = overlays
        .snapshot()
        .into_iter()
        .map(|(owner, path, text, hash)| {
            assert_eq!(hash, ContentHash::of(&text), "{text}");
            (owner, path, text.to_string())
        })
        .collect();
    assert_eq!(
        snapshot,
        [
            (2, PathBuf::from("/w/B.java"), "b2".to_owned()),
            (2, PathBuf::from("/w/A.java"), "a2".to_owned()),
            (1, PathBuf::from("/w/A.java"), "a1 again".to_owned()),
        ]
    );
}
