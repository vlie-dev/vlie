// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which of a repository's stores stay when its checkouts open more of them.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use vlie_store::{Checkout, Store, StoreError, StoreOptions, Table};

use crate::support::peer::{hold, lock_file};
use crate::support::{format_dir, payload, small};

/// The stores of one repository and the checkouts that open them.
struct Group {
    root: tempfile::TempDir,
}

impl Group {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        for name in ["main", "linked"] {
            std::fs::create_dir(root.path().join(name)).unwrap();
        }
        Self { root }
    }

    fn checkout(&self, name: &str) -> Checkout {
        Checkout::new(&self.root.path().join(name))
    }

    fn dir(&self) -> PathBuf {
        self.root
            .path()
            .join(&"0123456789abcdefABCDEF".repeat(3)[..64])
    }

    fn path(&self, salt: u64) -> PathBuf {
        self.dir().join(format!("{salt:016x}"))
    }

    fn open(&self, salt: u64, checkout: &str) -> Arc<Store> {
        let lease = small().open_worktree(&self.path(salt), &self.checkout(checkout));
        Arc::clone(lease.unwrap().store())
    }

    /// Open and close the store `salt` for `checkout`.
    fn visit(&self, salt: u64, checkout: &str) {
        drop(self.open(salt, checkout));
    }

    /// The salts of the stores that are left.
    fn left(&self) -> Vec<u64> {
        let salts = (0..16).filter(|salt| self.path(*salt).exists());
        salts.collect()
    }

    fn record(&self, salt: u64, checkout: &str) -> PathBuf {
        let id = u128::from_be_bytes(self.checkout(checkout).id());
        self.path(salt).join(format!("opened-{id:032x}"))
    }
}

/// A checkout keeps the four stores it opened last. Opening one again makes it
/// the latest.
#[test]
fn a_checkout_keeps_the_four_stores_it_opened_last() {
    let group = Group::new();
    for salt in 0..4 {
        group.visit(salt, "main");
    }
    assert_eq!(group.left(), [0, 1, 2, 3]);
    group.visit(0, "main");
    assert_eq!(group.left(), [0, 1, 2, 3]);
    group.visit(4, "main");
    assert_eq!(group.left(), [0, 2, 3, 4]);
    group.visit(5, "main");
    assert_eq!(group.left(), [0, 3, 4, 5]);
}

/// Worktrees on different project models keep their own stores, however many
/// the others open, until the worktree is gone.
#[test]
fn a_checkout_never_evicts_the_recent_store_of_another() {
    let group = Group::new();
    group.visit(0, "linked");
    for salt in 1..=6 {
        group.visit(salt, "main");
    }
    assert_eq!(group.left(), [0, 3, 4, 5, 6]);

    std::fs::remove_dir(group.root.path().join("linked")).unwrap();
    group.visit(7, "main");
    assert_eq!(
        group.left(),
        [4, 5, 6, 7],
        "a deleted worktree keeps no store"
    );
}

/// What a checkout keeps depends on its own openings alone. Four later ones of
/// a sibling never push out its older stores, whether the sibling is still
/// there or gone, and reopening one of its four keeps the other three.
#[test]
fn overlapping_histories_keep_each_live_checkouts_latest_stores() {
    let group = Group::new();
    for salt in 0..4 {
        group.visit(salt, "main");
    }
    // The sibling shares one store and opens four of its own after it.
    for salt in 3..8 {
        group.visit(salt, "linked");
    }
    assert_eq!(group.left(), [0, 1, 2, 3, 4, 5, 6, 7]);
    group.visit(3, "main");
    assert_eq!(group.left(), [0, 1, 2, 3, 4, 5, 6, 7]);

    std::fs::remove_dir(group.root.path().join("linked")).unwrap();
    group.visit(3, "main");
    assert_eq!(
        group.left(),
        [0, 1, 2, 3],
        "the sibling's stores go with it"
    );
    group.visit(8, "main");
    assert_eq!(group.left(), [1, 2, 3, 8]);
}

/// A store that someone has open stays, whoever opened how many since, and
/// goes with the next opening after it is closed.
#[test]
fn a_store_in_use_stays_until_it_is_closed() {
    let group = Group::new();
    let open = group.open(0, "main");
    open.write(|w| w.put_raw(Table::Stubs, b"k", b"v")).unwrap();
    group.visit(1, "main");
    // A peer's opening holds this lock.
    let peer = lock_file(&format_dir(&group.path(1)), "recovery.lock");
    peer.lock_shared().unwrap();
    for salt in 2..7 {
        group.visit(salt, "main");
    }
    assert_eq!(group.left(), [0, 1, 3, 4, 5, 6]);
    assert!(
        group.record(0, "main").exists(),
        "it keeps its place in the order"
    );
    assert_eq!(payload(&open, Table::Stubs, b"k"), Some(b"v".to_vec()));
    open.write(|w| w.put_raw(Table::Stubs, b"k", b"w")).unwrap();

    drop((open, peer));
    group.visit(7, "main");
    assert_eq!(group.left(), [4, 5, 6, 7]);
}

/// An opening is recorded with its place in the order of all openings and the
/// directory of its checkout. A clock plays no part.
#[test]
fn an_opening_is_recorded_with_its_order_and_its_checkout() {
    let group = Group::new();
    let record = |salt, checkout| std::fs::read(group.record(salt, checkout)).unwrap();
    let expected = |order: u64, checkout| {
        let root = group.root.path().join(checkout);
        [
            format!("{order}\n").as_bytes(),
            root.as_os_str().as_encoded_bytes(),
        ]
        .concat()
    };
    group.visit(0, "main");
    group.visit(1, "linked");
    assert_eq!(record(0, "main"), expected(1, "main"));
    assert_eq!(record(1, "linked"), expected(2, "linked"));
    group.visit(1, "main");
    group.visit(0, "main");
    assert_eq!(record(0, "main"), expected(4, "main"));
    assert_eq!(record(1, "main"), expected(3, "main"));
    assert_eq!(record(1, "linked"), expected(2, "linked"));
}

/// A record that can't be read, or whose name isn't that of a record, counts
/// as no opening, so the store goes as one nobody opened.
#[test]
fn a_damaged_record_counts_as_no_opening() {
    let root = |group: &Group| group.root.path().to_str().unwrap().to_owned();
    for damage in [
        (|root| format!("x\n{root}")) as fn(String) -> String,
        |root| format!("1 {root}"),
        |root| format!("\n{root}"),
        |root| format!("-1\n{root}"),
        |_| String::new(),
    ] {
        let group = Group::new();
        group.visit(0, "main");
        std::fs::write(group.record(0, "main"), damage(root(&group))).unwrap();
        group.visit(1, "main");
        assert_eq!(group.left(), [1]);
    }
    let group = Group::new();
    group.visit(0, "main");
    std::fs::write(group.record(0, "main"), format!("1\n{}", root(&group))).unwrap();
    group.visit(1, "main");
    assert_eq!(group.left(), [0, 1], "a whole record by contrast");
}

/// The order of openings ends at the largest number and never wraps, so a
/// record that holds it can't make the next opening the oldest.
#[test]
fn the_order_of_openings_never_wraps() {
    let group = Group::new();
    group.visit(0, "main");
    let root = group.root.path().join("main");
    let last = format!("{}\n{}", u64::MAX, root.display());
    std::fs::write(group.record(0, "main"), last).unwrap();
    for salt in 1..6 {
        group.visit(salt, "main");
        assert!(group.path(salt).exists());
    }
}

/// What isn't a whole unused store is never removed: another file in the
/// group, a link, and a store with something else in it.
#[cfg(unix)]
#[test]
fn what_is_no_unused_store_stays() {
    let group = Group::new();
    group.visit(0, "main");
    let notes = group.path(0).join("notes");
    std::fs::write(&notes, "keep").unwrap();

    let elsewhere = group.root.path().join("elsewhere");
    drop(small().open(&elsewhere).unwrap());
    std::os::unix::fs::symlink(&elsewhere, group.path(1)).unwrap();
    let odd = group.dir().join("not-a-salt");
    drop(small().open(&odd).unwrap());
    std::fs::write(group.path(2), "a file").unwrap();

    std::fs::remove_dir(group.root.path().join("main")).unwrap();
    group.visit(9, "linked");
    assert_eq!(group.left(), [0, 1, 2, 9]);
    assert_eq!(std::fs::read_to_string(&notes).unwrap(), "keep");
    assert!(group.record(0, "main").exists());
    assert!(format_dir(&elsewhere).join("data.mdb").exists());
    assert!(format_dir(&odd).join("data.mdb").exists());

    std::fs::remove_file(&notes).unwrap();
    group.visit(9, "linked");
    assert_eq!(group.left(), [1, 2, 9]);
}

/// A store of a group is named by the digests of its repository and its
/// settings. Any other path is refused before a directory is made for it.
#[test]
fn a_store_outside_a_group_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let checkout = Checkout::new(root.path());
    let digits = |count| "a1".repeat(40)[..count].to_owned();
    for (group, salt, message) in [
        (digits(64), digits(15), "invalid store salt"),
        (digits(64), digits(17), "invalid store salt"),
        (digits(64), "g".repeat(16), "invalid store salt"),
        (digits(63), digits(16), "invalid repository group"),
        (digits(65), digits(16), "invalid repository group"),
        ("g".repeat(64), digits(16), "invalid repository group"),
    ] {
        let dir = root.path().join(group).join(salt);
        let refused = Store::open_worktree(&dir, &checkout).unwrap_err();
        assert!(refused.to_string().contains(message), "{refused}");
    }
    let refused = small().open_worktree(Path::new("/"), &checkout);
    assert!(matches!(refused, Err(StoreError::Io(_))), "{refused:?}");
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);

    let dir = root.path().join(digits(64)).join(digits(16));
    let lease = Store::open_worktree(&dir, &checkout).unwrap();
    assert!(format!("{lease:?}").contains("kind: Worktree"), "{lease:?}");
    let same = Store::open_worktree(&dir, &checkout).unwrap();
    assert!(Arc::ptr_eq(lease.store(), same.store()));
}

/// A peer that stalls while it opens a store of the group holds up the others
/// for the wait alone.
#[test]
fn a_busy_group_is_waited_for_within_the_limit() {
    let group = Group::new();
    std::fs::create_dir(group.dir()).unwrap();
    let gate = hold(&group.dir(), "retention.lock");
    let begun = Instant::now();
    let options = StoreOptions {
        writer_wait: Duration::from_millis(80),
        ..small()
    };
    let refused = options.open_worktree(&group.path(1), &group.checkout("main"));
    assert!(begun.elapsed() >= options.writer_wait);
    assert!(
        matches!(&refused, Err(StoreError::Io(error)) if error.kind() == std::io::ErrorKind::TimedOut),
        "{refused:?}"
    );
    assert!(!group.path(1).exists());
    drop(gate);
    group.visit(1, "main");
}

/// A gate that can't be opened fails the opening as an error of the file
/// system.
#[test]
fn a_group_without_a_gate_is_an_io_error() {
    let group = Group::new();
    std::fs::create_dir_all(group.dir().join("retention.lock")).unwrap();
    let refused = small().open_worktree(&group.path(1), &group.checkout("main"));
    assert!(matches!(refused, Err(StoreError::Io(_))), "{refused:?}");
    assert!(!group.path(1).exists());
}
