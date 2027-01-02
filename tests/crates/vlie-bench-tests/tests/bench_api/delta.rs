// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;

use vlie_workspace_git::{DeltaMethod, WorktreeDelta};

fn delta(
    method: DeltaMethod,
    added: &[&str],
    modified: &[&str],
    deleted: &[&str],
) -> WorktreeDelta {
    let paths = |names: &[&str]| names.iter().map(PathBuf::from).collect();
    WorktreeDelta {
        added: paths(added),
        modified: paths(modified),
        deleted: paths(deleted),
        method,
        files_read: 0,
    }
}

#[test]
fn only_an_index_delta_of_exactly_the_changed_files_is_measured() {
    let changed = [PathBuf::from("a"), PathBuf::from("b")];
    use DeltaMethod::{GitIndex, Walk};
    assert!(delta(GitIndex, &[], &["a", "b"], &[]).is_index_modification_of(&changed));
    for (case, found) in [
        ("walked", delta(Walk, &[], &["a", "b"], &[])),
        ("a change missed", delta(GitIndex, &[], &["a"], &[])),
        ("another file", delta(GitIndex, &[], &["a", "b", "c"], &[])),
        ("an addition", delta(GitIndex, &["c"], &["a", "b"], &[])),
        ("a deletion", delta(GitIndex, &[], &["a", "b"], &["c"])),
    ] {
        assert!(!found.is_index_modification_of(&changed), "{case}");
    }
}
