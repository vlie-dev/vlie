// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};
use vlie_lsp_protocol::file_ops_guard::FileOpsGuard;

/// The most paths a guard holds, for each of the two notifications.
const MAX_IN_FLIGHT: usize = 1024;

#[test]
fn creation_guard_preserves_pending_paths_and_generations() {
    let path = PathBuf::from("src/New.java");
    let mut guard = FileOpsGuard::default();
    let first = guard.begin_did_create(path.clone()).unwrap();
    guard.clear_deleted(Path::new("src"));
    let second = guard.begin_did_create(path.clone()).unwrap();
    guard.finish_did_create(&[(path.clone(), first)]);
    assert!(guard.begin_did_create(path.clone()).is_none());
    guard.finish_did_create(&[(path.clone(), second)]);
    assert!(guard.begin_did_create(path.clone()).is_some());

    assert!(guard.begin_will_create(path.clone()));
    for index in 1..MAX_IN_FLIGHT {
        let other = PathBuf::from(format!("New{index}.kt"));
        assert!(guard.begin_will_create(other.clone()));
        assert!(guard.begin_did_create(other).is_some());
    }
    let overflow = PathBuf::from("Overflow.kt");
    assert!(!guard.begin_will_create(overflow.clone()));
    assert!(guard.begin_did_create(overflow).is_none());
    assert!(!guard.begin_will_create(path.clone()));
    assert!(guard.begin_did_create(path).is_none());
}

/// A finished creation frees its place at the limit, and only its own guard's.
#[test]
fn a_finished_creation_makes_room_at_the_limit() {
    let path = |index: usize| PathBuf::from(format!("New{index}.kt"));
    let mut guard = FileOpsGuard::default();
    let seeds: Vec<_> = (0..MAX_IN_FLIGHT)
        .map(|index| {
            assert!(guard.begin_will_create(path(index)), "{index}");
            (path(index), guard.begin_did_create(path(index)).unwrap())
        })
        .collect();
    let next = path(MAX_IN_FLIGHT);
    assert!(guard.finish_will_create(&path(0)));
    assert!(guard.begin_did_create(next.clone()).is_none());
    assert!(guard.begin_will_create(next.clone()));
    assert!(!guard.begin_will_create(path(0)));

    guard.finish_did_create(&seeds[..2]);
    assert!(guard.begin_did_create(next).is_some());
    assert!(guard.begin_did_create(path(0)).is_some());
    assert!(guard.begin_did_create(path(1)).is_none());
}

/// The client asks about a path once until the answer is done. The answer to a
/// path nobody asked about finishes nothing.
#[test]
fn a_will_create_guard_holds_until_it_finishes() {
    let (path, other) = (Path::new("src/New.java"), Path::new("src/Other.java"));
    let mut guard = FileOpsGuard::default();
    assert!(!guard.finish_will_create(path));
    assert!(guard.begin_will_create(path.into()));
    assert!(!guard.begin_will_create(path.into()));
    assert!(!guard.finish_will_create(other));
    assert!(guard.finish_will_create(path));
    assert!(!guard.finish_will_create(path));
    assert!(guard.begin_will_create(path.into()));
}

/// The two notifications guard one path apart: the edit before a creation and
/// the seed after it are both due.
#[test]
fn the_two_guards_of_a_path_are_independent() {
    let path = PathBuf::from("src/New.java");
    let mut guard = FileOpsGuard::default();
    assert!(guard.begin_will_create(path.clone()));
    let seed = guard.begin_did_create(path.clone()).unwrap();
    assert!(guard.finish_will_create(&path));
    assert!(guard.begin_did_create(path.clone()).is_none());
    assert!(guard.begin_will_create(path.clone()));
    guard.finish_did_create(&[(path.clone(), seed)]);
    assert!(!guard.begin_will_create(path));
}

/// A deleted path takes what is at or beneath it. A name that only begins
/// alike isn't beneath it.
#[test]
fn a_deletion_clears_the_paths_beneath_it() {
    for (path, cleared) in [
        ("src/a", true),
        ("src/a/New.java", true),
        ("src/a/b/New.kt", true),
        ("src/ab/New.java", false),
        ("src/a.java", false),
        ("src", false),
    ] {
        let mut guard = FileOpsGuard::default();
        assert!(guard.begin_will_create(path.into()));
        assert!(guard.begin_did_create(path.into()).is_some());
        guard.clear_deleted(Path::new("src/a"));
        assert_eq!(guard.begin_will_create(path.into()), cleared, "{path}");
        let seeded = guard.begin_did_create(path.into());
        assert_eq!(seeded.is_some(), cleared, "{path}");
    }
}

/// One answer finishes many seeds, and a seed of another path or generation
/// stays.
#[test]
fn seeds_finish_by_path_and_generation() {
    let [a, b, c] = ["A.java", "B.java", "C.java"].map(PathBuf::from);
    let mut guard = FileOpsGuard::default();
    let first = guard.begin_did_create(a.clone()).unwrap();
    let second = guard.begin_did_create(b.clone()).unwrap();
    let third = guard.begin_did_create(c.clone()).unwrap();
    assert!(first != second && second != third && first != third);
    guard.finish_did_create(&[]);
    guard.finish_did_create(&[
        (a.clone(), first),
        (b.clone(), first),
        (PathBuf::from("D.java"), 9),
        (c.clone(), third),
    ]);
    assert!(guard.begin_did_create(a).is_some());
    assert!(guard.begin_did_create(b).is_none());
    assert!(guard.begin_did_create(c).is_some());
}
