// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Documents whose text an unfinished change left unknown (REQ-9942).

use std::path::{Path, PathBuf};

use vlie_lsp_editor_state::poison::DocumentChange::{self, Close, Edit, Open};
use vlie_lsp_editor_state::poison::Poisoned;

const PATH: &str = "/w/A.java";

/// Admit `change`, and finish it unless it `unwinds`. Returns whether the
/// change was admitted.
fn change(poisoned: &mut Poisoned, change: DocumentChange, unwinds: bool) -> bool {
    let Some(pending) = poisoned.begin(PathBuf::from(PATH), change) else {
        return false;
    };
    if !unwinds {
        poisoned.finish(pending);
    }
    true
}

fn is_poisoned(poisoned: &Poisoned) -> bool {
    poisoned.contains(Path::new(PATH))
}

/// A document whose text an edit that unwound left unknown.
fn after_an_unwound_edit() -> Poisoned {
    let mut poisoned = Poisoned::default();
    assert!(change(&mut poisoned, Edit, true));
    poisoned
}

#[test]
fn the_text_is_unknown_while_a_change_runs() {
    for kind in [Open, Edit, Close] {
        let mut poisoned = Poisoned::default();
        let pending = poisoned.begin(PathBuf::from(PATH), kind).unwrap();
        assert!(is_poisoned(&poisoned), "{kind:?}");
        assert!(!poisoned.is_empty(), "{kind:?}");
        poisoned.finish(pending);
        assert!(!is_poisoned(&poisoned), "{kind:?}");
        assert!(poisoned.is_empty(), "{kind:?}");
    }
}

#[test]
fn a_change_that_never_finishes_leaves_the_text_unknown() {
    for kind in [Open, Edit, Close] {
        let mut poisoned = Poisoned::default();
        assert!(change(&mut poisoned, kind, true), "{kind:?}");
        assert!(is_poisoned(&poisoned), "{kind:?}");
    }
}

/// A ranged edit means nothing against an unknown text, so none is applied,
/// and refusing one doesn't clear the document.
#[test]
fn an_edit_of_an_unknown_text_is_refused() {
    let mut poisoned = after_an_unwound_edit();
    for attempt in 0..2 {
        assert!(!change(&mut poisoned, Edit, false), "attempt {attempt}");
        assert!(is_poisoned(&poisoned), "attempt {attempt}");
    }
}

#[test]
fn a_finished_open_establishes_an_unknown_text_again() {
    let mut poisoned = after_an_unwound_edit();
    assert!(change(&mut poisoned, Open, false));
    assert!(!is_poisoned(&poisoned));
    assert!(change(&mut poisoned, Edit, false), "edits apply again");
}

#[test]
fn an_open_that_unwinds_does_not_clear_an_unknown_text() {
    let mut poisoned = after_an_unwound_edit();
    assert!(change(&mut poisoned, Open, true));
    assert!(is_poisoned(&poisoned));
}

/// A close runs on an unknown text, but only a full open tells what the
/// editor holds.
#[test]
fn closing_an_unknown_text_keeps_it_unknown_until_an_open() {
    let mut poisoned = after_an_unwound_edit();
    assert!(change(&mut poisoned, Close, false), "the close runs");
    assert!(is_poisoned(&poisoned));
    assert!(!change(&mut poisoned, Edit, false));
    assert!(change(&mut poisoned, Open, false));
    assert!(!is_poisoned(&poisoned));
}

#[test]
fn another_documents_changes_neither_see_nor_clear_the_mark() {
    let mut poisoned = after_an_unwound_edit();
    let other = Path::new("/w/B.java");
    assert!(!poisoned.contains(other));
    let edit = poisoned.begin(other.to_path_buf(), Edit);
    poisoned.finish(edit.expect("the other document's text is known"));
    assert!(!poisoned.contains(other));
    assert!(is_poisoned(&poisoned));
}
