// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a scan of the folders reads, and when it stops (REQ-8264).

use std::path::PathBuf;
use std::time::Instant;

use vlie_ide_workspace_indexes::workspace_indexes;
use vlie_item_tree::persist::{StoreEntry, persist};
use vlie_lsp_workspace_indexing::{FolderScan, Scanned, SourceScanner, scan_sources};
use vlie_test_mocks::lsp_indexing::HeldSourceScanner;
use vlie_vfs::Vfs;

use crate::support::{Daemon, Disk, Session, done, partition, unreported};

/// A scan keeps its folders in their order and under the names the client
/// gave them, and touches no database.
#[test]
fn a_scan_reads_each_folder_under_its_own_name() {
    let disk = Disk::of(&[
        ("two/B.kt", "class B"),
        ("one/A.java", "class A {}"),
        ("one/src/C.java", "class C {}"),
        ("one/notes.txt", "notes"),
    ]);
    let session = Session::default();
    let roots = [disk.folder("two"), disk.folder("one")];
    let started = Instant::now();
    let scan = done(scan_sources(
        roots.to_vec(),
        &session.vfs.disk_reader(),
        &disk.cache(),
        None,
        unreported(),
        started,
    ));
    assert_eq!(scan.files, 3);
    assert_eq!(scan.started, started);
    assert_eq!(scan.roots, roots);
    let folders: Vec<_> = scan.scans.iter().map(|(folder, _)| folder).collect();
    assert_eq!(folders, [&roots[0], &roots[1]]);
    assert!(
        scan.scans
            .iter()
            .all(|(_, folder)| matches!(folder, FolderScan::Plain(_)))
    );
    assert_eq!((scan.stores.len(), scan.fingerprints.len()), (2, 2));
    assert!(vlie_salsa::Db::workspace(&session.db).is_none());
}

/// A session that has no folder has nothing to read, which is no failure.
#[test]
fn a_scan_of_no_folder_is_complete() {
    for daemon in [None, Some(Daemon::new())] {
        let scan = Session::default().scan(&Disk::new(), &[], daemon.as_ref());
        assert_eq!(scan.files, 0);
        assert!(scan.scans.is_empty() && scan.stores.is_empty() && scan.roots.is_empty());
    }
}

/// A folder can be removed before the client closes it. It has no file, and
/// the folder beside it is read.
#[test]
fn a_folder_that_is_gone_has_no_sources() {
    for daemon in [None, Some(Daemon::new())] {
        let disk = Disk::of(&[("app/A.java", "class A {}")]);
        let roots = [disk.folder("gone"), disk.folder("app")];
        let mut session = Session::default();
        let scan = session.scan(&disk, &roots, daemon.as_ref());
        assert_eq!((scan.files, scan.scans.len()), (1, 2));
        session.attach(scan, daemon.as_ref());
        assert_eq!(session.members(&disk.base), ["app/A.java"]);
    }
}

fn cancelled(scanned: &Scanned) -> bool {
    match scanned {
        Scanned::Cancelled(progress) => {
            assert!(progress.is_cancelled());
            true
        }
        _ => false,
    }
}

/// A cancel that comes before the job runs leaves the disk alone: nothing is
/// looked up and no store is made.
#[test]
fn a_cancelled_scan_does_not_begin() {
    let disk = Disk::of(&[("app/A.java", "class A {}")]);
    let daemon = Daemon::new();
    for sharing in [None, Some(&daemon.sharing)] {
        let progress = unreported();
        progress.cancel();
        let scanned = scan_sources(
            vec![disk.folder("app")],
            &Vfs::new().disk_reader(),
            &disk.cache(),
            sharing,
            progress,
            Instant::now(),
        );
        assert!(cancelled(&scanned));
    }
    assert!(daemon.asked.lock().is_empty());
    assert!(!disk.cache().exists());
}

/// A cancel during a folder ends the scan before the next one, or before the
/// stores are read when it was the last, and nothing of it is kept.
#[test]
fn a_scan_cancelled_in_a_folder_stops_after_it() {
    let disk = Disk::of(&[("one/A.java", "class A {}"), ("two/B.kt", "class B")]);
    for last in ["one", "two"] {
        let last = disk.folder(last);
        let progress = unreported();
        let (cancel, target) = (progress.clone(), last.clone());
        let daemon = Daemon::answering(move |folder| {
            if folder == target {
                cancel.cancel();
            }
            None
        });
        let scanned = scan_sources(
            vec![disk.folder("one"), disk.folder("two")],
            &Vfs::new().disk_reader(),
            &disk.cache(),
            Some(&daemon.sharing),
            progress,
            Instant::now(),
        );
        assert!(cancelled(&scanned));
        assert_eq!(daemon.asked.lock().last().unwrap().1, last);
        assert!(daemon.publications().is_empty());
    }
    assert!(!disk.cache().exists());
}

/// What changes once the folders were read, a source, the configuration or
/// the client's wish, is for the installation to settle.
/// The scan keeps what it read, its progress tells of the cancel, and the
/// inputs it captured first are no longer current.
#[test]
fn changes_after_the_read_are_left_to_the_installation() {
    let disk = Disk::of(&[("app/A.java", "class Read {}")]);
    let source = disk.folder("app/A.java");
    let scanner = HeldSourceScanner::new();
    let progress = unreported();
    let scan = std::thread::scope(|scope| {
        let scanning = scope.spawn(|| {
            done(scanner.scan(
                vec![disk.folder("app")],
                &Vfs::new().disk_reader(),
                &disk.cache(),
                None,
                progress.clone(),
                Instant::now(),
            ))
        });
        scanner.wait_until_held();
        disk.write("app/A.java", "class Later {}");
        disk.write("app/.vlie.toml", "[lint.rules]\nJ50001 = \"hint\"\n");
        progress.cancel();
        scanner.release();
        scanning.join().unwrap()
    });
    assert!(scan.progress.is(&progress) && scan.progress.is_cancelled());
    assert!(!scan.fingerprints[0].is_current());
    let mut session = Session::default();
    session.attach(scan, None);
    assert_eq!(session.text(&source), "class Read {}");
}

/// The inputs of a folder no one changed are current, so a later command
/// can use the index as it is.
#[test]
fn the_fingerprint_of_an_unchanged_folder_is_current() {
    let disk = Disk::of(&[("app/A.java", "class A {}"), ("app/.vlie.toml", "")]);
    let scan = Session::default().scan(&disk, &[disk.folder("app")], None);
    assert!(scan.fingerprints[0].is_current());
}

/// The store is a cache: where it can't be opened, the sources are read all
/// the same and the folder has no store.
#[test]
fn a_folder_without_a_store_is_scanned() {
    let disk = Disk::of(&[("app/A.java", "class A {}"), ("cache", "a file")]);
    let scan = Session::default().scan(&disk, &[disk.folder("app")], None);
    assert_eq!(scan.files, 1);
    assert!(scan.stores[0].is_none());
}

/// The probe of the store tells which of the scanned files it has indexes
/// for, by their content, so only the others are computed.
#[test]
fn a_store_offers_what_it_holds_of_the_scanned_files() {
    let disk = Disk::of(&[("app/A.java", "class A {}"), ("app/B.kt", "class B")]);
    let roots = [disk.folder("app")];
    let sources = [disk.folder("app/A.java"), disk.folder("app/B.kt")];
    let offers = |session: &mut Session| {
        let mut scan = session.scan(&disk, &roots, None);
        let (store, presence) = scan.stores.remove(0).unwrap();
        session.attach(scan, None);
        let offered = sources
            .each_ref()
            .map(|source| presence.needs_attach(&session.db, session.source(source)));
        (store, offered)
    };

    let mut first = Session::default();
    let (store, offered) = offers(&mut first);
    assert_eq!(offered, [false, false], "a new store holds nothing");
    let files = sources.each_ref().map(|source| first.source(source));
    persist(&first.db, &store, &files, &workspace_indexes()).unwrap();
    drop(store);

    disk.write("app/B.kt", "class B { val x = 1 }");
    assert_eq!(offers(&mut Session::default()).1, [true, false]);
}

/// The scan tells the store which files the checkout has, so the entries of
/// those that changed or went away can be reclaimed.
#[test]
fn a_scan_gives_up_what_the_folder_no_longer_holds() {
    let disk = Disk::of(&[("app/A.java", "class A {}"), ("app/B.kt", "class B")]);
    let roots = [disk.folder("app")];
    let mut session = Session::default();
    let mut scan = session.scan(&disk, &roots, None);
    let (store, _) = scan.stores.remove(0).unwrap();
    session.attach(scan, None);
    let reference = |name: &str| {
        let source = session.source(&disk.folder(name));
        store.reference(&StoreEntry::of(&session.db, source))
    };
    let (kept, gone) = (reference("app/A.java"), reference("app/B.kt"));
    let holds = |file| {
        store
            .holds_all(store.checkout(), std::slice::from_ref(file))
            .unwrap()
    };
    assert!(holds(&kept) && holds(&gone));
    std::fs::remove_file(disk.folder("app/B.kt")).unwrap();
    Session::default().scan(&disk, &roots, None);
    assert!(holds(&kept));
    assert!(!holds(&gone));
}

/// A session of a daemon asks for a sibling of each folder, in the partition
/// of its repository and by its canonical path, and keeps the client's name.
#[cfg(unix)]
#[test]
fn a_sibling_is_looked_up_by_the_canonical_folder() {
    let disk = Disk::of(&[("real/A.java", "class A {}"), ("two/B.kt", "class B")]);
    let (real, link, two) = (disk.folder("real"), disk.folder("link"), disk.folder("two"));
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let daemon = Daemon::new();
    let scan = Session::default().scan(&disk, &[link.clone(), two.clone()], Some(&daemon));
    assert_eq!(
        *daemon.asked.lock(),
        [
            (partition(&real), real.clone()),
            (partition(&two), two.clone())
        ]
    );
    assert_eq!(scan.files, 2);
    let named: Vec<&PathBuf> = scan.scans.iter().map(|(folder, _)| folder).collect();
    assert_eq!(named, [&link, &two]);
    let FolderScan::Interned(prepared) = &scan.scans[0].1 else {
        panic!("a daemon's session shares what it reads");
    };
    assert_eq!(prepared.root, real);
}

/// An absent leaf directory beneath a symlinked workspace ancestor still
/// resolves its existing symlinked ancestor before daemon sibling lookup and
/// prepared attachment (instead of falling back to the unresolved symlink path).
#[cfg(unix)]
#[test]
fn a_missing_leaf_under_a_symlinked_root_resolves_its_canonical_ancestor() {
    let disk = Disk::of(&[("real/A.java", "class A {}")]);
    let real = disk.folder("real");
    let link = disk.folder("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();

    let missing_via_link = link.join("absent_leaf");
    let expected_canonical = real.join("absent_leaf");
    assert!(!missing_via_link.exists());

    let daemon = Daemon::new();
    let scan = Session::default().scan(
        &disk,
        std::slice::from_ref(&missing_via_link),
        Some(&daemon),
    );
    assert_eq!(
        *daemon.asked.lock(),
        [(partition(&expected_canonical), expected_canonical.clone())]
    );
    let FolderScan::Interned(prepared) = &scan.scans[0].1 else {
        panic!("a daemon's session shares what it reads");
    };
    assert_eq!(prepared.root, expected_canonical);
    assert_eq!(scan.scans[0].0, missing_via_link);
}
