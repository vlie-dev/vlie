// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! One usage collection at a time in a workspace, whichever session or
//! process starts it (REQ-0773).

use std::fs::{File, TryLockError};
use std::io::{BufRead as _, BufReader};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;

use salsa::{Cancelled, Database as _, EventKind};
use tempfile::TempDir;
use vlie_lsp_usage_collection::{Collector, Permits};
use vlie_salsa::{Durability, VlieDatabase};

use crate::support::{LOOKS, PATIENCE, free};

/// A database that tells `waiting` once a collection on it looked at its
/// revision oftener than taking free permits needs.
fn telling(waiting: mpsc::Sender<()>) -> VlieDatabase {
    let looks = AtomicUsize::new(0);
    VlieDatabase::with_event_hook(move |event| {
        if matches!(event.kind, EventKind::WillCheckCancellation)
            && looks.fetch_add(1, Ordering::Relaxed) == LOOKS
        {
            let _ = waiting.send(());
        }
    })
}

/// Folders of two workspaces and the user cache they share.
struct Folders {
    dir: TempDir,
    a: PathBuf,
    b: PathBuf,
    cache: PathBuf,
}

impl Folders {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let [a, b, cache] = ["a", "b", "cache"].map(|name| dir.path().join(name));
        std::fs::create_dir(&a).unwrap();
        std::fs::create_dir(&b).unwrap();
        Self { dir, a, b, cache }
    }

    /// The permits of a session of its own over `roots`.
    fn session(&self, roots: &[&Path]) -> Permits {
        let roots: Vec<PathBuf> = roots.iter().map(|root| root.to_path_buf()).collect();
        Collector::default().permits(&roots, &self.cache)
    }
}

/// The lock files below `cache`.
fn lock_files(cache: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(cache.join("usage-collection"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect()
}

fn open(path: &Path) -> File {
    File::options().read(true).write(true).open(path).unwrap()
}

#[test]
fn sessions_over_a_common_folder_collect_in_turn() {
    let folders = Folders::new();
    let (a, b) = (folders.a.as_path(), folders.b.as_path());
    let dotted = a.join(".");
    let roundabout = b.join("..").join("a");
    for (held, wanted, expected) in [
        (vec![a], vec![a], false),
        (vec![a], vec![dotted.as_path()], false),
        (vec![a], vec![roundabout.as_path()], false),
        (vec![a], vec![b], true),
        (vec![a, b], vec![b], false),
        (vec![a, b], vec![b, a], false),
        (vec![b], vec![a, b], false),
        (vec![a], vec![], true),
        (vec![], vec![], true),
    ] {
        let case = format!("held: {held:?}, wanted: {wanted:?}");
        let (first, second) = (folders.session(&held), folders.session(&wanted));
        let held = first.hold(&VlieDatabase::new()).unwrap();
        assert_eq!(free(&second), expected, "{case}");
        drop(held);
        assert!(free(&second), "{case}, given back");
    }
}

/// Git worktrees and editors reach one folder by different links.
#[cfg(unix)]
#[test]
fn a_link_to_a_folder_shares_its_permit() {
    let folders = Folders::new();
    let link = folders.dir.path().join("link");
    std::os::unix::fs::symlink(&folders.a, &link).unwrap();
    let first = folders.session(&[&folders.a]);
    let held = first.hold(&VlieDatabase::new()).unwrap();
    assert!(!free(&folders.session(&[&link])));
    drop(held);
    assert!(free(&folders.session(&[&link])));
    assert_eq!(lock_files(&folders.cache).len(), 1);
}

/// A folder opened twice in one session must not make its collection wait
/// for itself.
#[test]
fn a_folder_named_twice_needs_one_permit() {
    let folders = Folders::new();
    let twice = folders.session(&[&folders.a, &folders.a.join("."), &folders.b, &folders.a]);
    assert!(free(&twice));
    assert_eq!(lock_files(&folders.cache).len(), 2);
}

/// A session collects once at a time even when its folders changed between
/// two collections, or when it has none.
#[test]
fn one_session_collects_once_at_a_time_whatever_its_folders() {
    let folders = Folders::new();
    let collector = Collector::default();
    for (first, second) in [
        (vec![], vec![]),
        (vec![folders.a.clone()], vec![folders.b.clone()]),
    ] {
        let case = format!("{first:?}, {second:?}");
        let first = collector.permits(&first, &folders.cache);
        let second = collector.permits(&second, &folders.cache);
        let held = first.hold(&VlieDatabase::new()).unwrap();
        assert!(!free(&second), "{case}");
        drop(held);
        assert!(free(&second), "{case}");
    }
}

/// Two sessions of one process with different user caches share no lock
/// file, and still take turns at their common folder, which each can name by
/// a path of its own.
#[test]
fn sessions_with_different_caches_collect_in_turn_within_a_process() {
    let folders = Folders::new();
    let first = folders.session(&[&folders.a]);
    let roundabout = folders.b.join("..").join("a");
    let other = Collector::default().permits(&[roundabout], &folders.dir.path().join("c"));
    let held = first.hold(&VlieDatabase::new()).unwrap();
    assert!(!free(&other));
    drop(held);
    assert!(free(&other));
}

/// A process whose cache this one shares holds its lock through a file of
/// its own, as the test does here.
#[test]
fn the_lock_file_of_a_folder_keeps_this_process_waiting() {
    let folders = Folders::new();
    let permits = folders.session(&[&folders.a]);
    assert!(free(&permits));
    let [path] = lock_files(&folders.cache).try_into().unwrap();
    let peer = open(&path);
    peer.try_lock().unwrap();
    assert!(!free(&permits));
    assert!(free(&folders.session(&[&folders.b])), "another folder");
    drop(peer);
    assert!(free(&permits));
}

#[test]
fn a_holder_keeps_other_processes_waiting_until_it_ends() {
    let folders = Folders::new();
    let permits = folders.session(&[&folders.a, &folders.b]);
    let held = permits.hold(&VlieDatabase::new()).unwrap();
    let peers: Vec<File> = lock_files(&folders.cache)
        .iter()
        .map(|path| open(path))
        .collect();
    assert_eq!(peers.len(), 2);
    for peer in &peers {
        assert!(matches!(peer.try_lock(), Err(TryLockError::WouldBlock)));
    }
    drop(held);
    for peer in &peers {
        peer.try_lock().unwrap();
    }
}

#[test]
fn a_collection_that_panics_gives_its_permits_back() {
    let folders = Folders::new();
    let permits = folders.session(&[&folders.a]);
    let ended = catch_unwind(AssertUnwindSafe(|| {
        let _held = permits.hold(&VlieDatabase::new()).unwrap();
        std::panic::resume_unwind(Box::new("a query failed"));
    }));
    assert!(ended.is_err());
    assert!(free(&permits));
    assert!(free(&folders.session(&[&folders.a])));
}

/// A wait that ends half-way must not keep the folders it got, or the
/// collection after the change would wait for it for good.
#[test]
fn a_wait_that_is_cancelled_gives_back_the_permits_it_took() {
    let folders = Folders::new();
    assert!(free(&folders.session(&[&folders.b])));
    let [b_lock] = lock_files(&folders.cache).try_into().unwrap();
    let peer = open(&b_lock);
    peer.try_lock().unwrap();
    let both = folders.session(&[&folders.a, &folders.b]);
    assert!(!free(&both), "another process holds one of the two");
    assert!(free(&folders.session(&[&folders.a])));
    drop(peer);
    assert!(free(&both));
}

/// An edit waits for every snapshot, so a collection that waits for another
/// one, which can take minutes, must let go of its own.
#[test]
fn a_change_ends_the_wait_for_a_permit() {
    let folders = Folders::new();
    let first = folders.session(&[&folders.a]);
    let held = first.hold(&VlieDatabase::new()).unwrap();
    let (sender, waiting) = mpsc::channel();
    let mut db = telling(sender);
    let snapshot = db.clone();
    let second = folders.session(&[&folders.a]);
    let waiter = std::thread::spawn(move || {
        Cancelled::catch(AssertUnwindSafe(|| second.hold(&snapshot).is_ok()))
    });
    waiting.recv_timeout(PATIENCE).expect("the second waits");
    // This returns only once the waiting collection dropped its snapshot.
    let edit = std::thread::spawn(move || db.synthetic_write(Durability::LOW));
    assert!(matches!(
        waiter.join().unwrap(),
        Err(Cancelled::PendingWrite)
    ));
    edit.join().unwrap();
    drop(held);
}

#[test]
fn a_waiting_collection_gets_the_permit_once_it_is_given_back() {
    let folders = Folders::new();
    let first = folders.session(&[&folders.a]);
    let held = first.hold(&VlieDatabase::new()).unwrap();
    let (sender, waiting) = mpsc::channel();
    let db = telling(sender);
    let second = folders.session(&[&folders.a]);
    let waiter = std::thread::spawn(move || second.hold(&db).is_ok());
    waiting.recv_timeout(PATIENCE).expect("the second waits");
    assert!(!waiter.is_finished());
    drop(held);
    assert!(waiter.join().unwrap());
}

/// A cache that can't hold a lock file is an error and no endless wait, and
/// the folder stays free for a session with a usable cache.
#[test]
fn a_lock_file_that_cannot_be_opened_is_an_error() {
    let folders = Folders::new();
    let file = folders.dir.path().join("file");
    std::fs::write(&file, "").unwrap();
    let blocked = folders.dir.path().join("blocked");
    assert!(free(&folders.session(&[&folders.a])));
    let [lock] = lock_files(&folders.cache).try_into().unwrap();
    std::fs::create_dir_all(
        blocked
            .join("usage-collection")
            .join(lock.file_name().unwrap()),
    )
    .unwrap();
    for (cache, case) in [
        (&file, "the cache is a file"),
        (&blocked, "the lock file is a directory"),
    ] {
        let permits = Collector::default().permits(std::slice::from_ref(&folders.a), cache);
        assert!(permits.hold(&VlieDatabase::new()).is_err(), "{case}");
        assert!(free(&folders.session(&[&folders.a])), "{case}");
    }
}

/// Another process of the user waits for the collection of this one. The
/// test runs itself as that process.
#[test]
fn a_second_process_waits_for_the_workspace() {
    const FOLDER: &str = "VLIE_TEST_USAGE_FOLDER";
    const WAITING: &str = "the lock is taken";
    if let Some(dir) = std::env::var_os(FOLDER) {
        let dir = PathBuf::from(dir);
        let (root, cache) = (dir.join("a"), dir.join("cache"));
        let [lock] = lock_files(&cache).try_into().unwrap();
        assert!(matches!(
            open(&lock).try_lock(),
            Err(TryLockError::WouldBlock)
        ));
        println!("\n{WAITING}");
        let permits = Collector::default().permits(&[root], &cache);
        let _held = permits.hold(&VlieDatabase::new()).unwrap();
        return;
    }
    let folders = Folders::new();
    let permits = folders.session(&[&folders.a]);
    let held = permits.hold(&VlieDatabase::new()).unwrap();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "--nocapture",
            "permits::a_second_process_waits_for_the_workspace",
        ])
        .env(FOLDER, folders.dir.path())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap()).lines();
    assert!(output.any(|line| line.unwrap() == WAITING));
    assert!(child.try_wait().unwrap().is_none());
    drop(held);
    output.for_each(drop);
    assert!(child.wait().unwrap().success());
}
