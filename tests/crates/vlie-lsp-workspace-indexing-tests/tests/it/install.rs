// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What installing a scanned folder leaves in the session and the daemon.

use vlie_ide_workspace_indexes::workspace_indexes;
use vlie_item_tree::persist::persist;
use vlie_item_tree::queries::item_tree;

use crate::support::{Daemon, Disk, Session, partition};

/// Each folder adds its files to the workspace, and its report names its
/// own.
#[test]
fn folders_are_installed_into_one_workspace() {
    for daemon in [None, Some(Daemon::new())] {
        let disk = Disk::of(&[
            ("one/A.java", "class A {}"),
            ("two/B.kt", "class B"),
            ("two/C.java", "class C {}"),
        ]);
        let mut session = Session::default();
        let roots = [disk.folder("one"), disk.folder("two")];
        let scan = session.scan(&disk, &roots, daemon.as_ref());
        let reports = session.attach(scan, daemon.as_ref());
        assert_eq!(
            session.members(&disk.base),
            ["one/A.java", "two/B.kt", "two/C.java"]
        );
        let indexed: Vec<_> = reports
            .iter()
            .map(|report| report.files_indexed.len())
            .collect();
        assert_eq!(indexed, [1, 2]);
        assert_eq!(session.text(&disk.folder("two/B.kt")), "class B");
    }
}

/// A session outside a daemon keeps nothing alive for others.
#[test]
fn a_plain_folder_is_not_published() {
    let disk = Disk::of(&[("app/A.java", "class A {}")]);
    let daemon = Daemon::new();
    let mut session = Session::default();
    let scan = session.scan(&disk, &[disk.folder("app")], None);
    session.attach(scan, Some(&daemon));
    assert!(daemon.publications().is_empty());
    assert!(session.retentions.is_empty() && session.published.is_empty());
    assert_eq!(session.members(&disk.base), ["app/A.java"]);
}

/// A session of a daemon publishes each folder with what a sibling needs to
/// attach, retains its texts, and remembers the folder for a later refresh.
#[test]
fn a_shared_folder_is_published_and_retained() {
    let disk = Disk::of(&[
        ("one/A.java", "class A {}"),
        ("one/B.kt", "class B"),
        ("two/C.kt", "class C"),
    ]);
    let roots = [disk.folder("one"), disk.folder("two")];
    let daemon = Daemon::new();
    let mut session = Session::default();
    let scan = session.scan(&disk, &roots, Some(&daemon));
    let reports = session.attach(scan, Some(&daemon));

    let published = daemon.publications();
    assert_eq!(published.len(), 2);
    for (index, files) in [(0, 2), (1, 1)] {
        let (root, publication) = &published[index];
        let (base, delta) = publication.as_ref().unwrap();
        assert_eq!((root, base.root()), (&roots[index], roots[index].as_path()));
        assert_eq!((base.file_count(), *delta), (files, None));

        let remembered = &session.published[index];
        assert_eq!(remembered.root, roots[index]);
        assert_eq!(
            remembered.model_fingerprint,
            reports[index].model_fingerprint
        );
        assert_eq!(remembered.generated_roots_rel, base.generated_roots_rel());
        assert_eq!(remembered.delta_files, None);

        let own = session.retentions[index].partition();
        assert_eq!(own, partition(&roots[index]));
        let stats = daemon.sharing.interner.partition_stats(own);
        assert_eq!(stats.live_entries, files);
    }
}

/// The sharing can end between the scan and its installation. The sources
/// are installed, and the daemon hears of none.
#[test]
fn a_shared_scan_is_installed_without_a_daemon() {
    let disk = Disk::of(&[("app/A.java", "class A {}")]);
    let daemon = Daemon::new();
    let mut session = Session::default();
    let scan = session.scan(&disk, &[disk.folder("app")], Some(&daemon));
    session.attach(scan, None);
    assert_eq!(session.members(&disk.base), ["app/A.java"]);
    assert_eq!(session.text(&disk.folder("app/A.java")), "class A {}");
    assert!(daemon.publications().is_empty());
    assert!(session.retentions.is_empty() && session.published.is_empty());
}

/// A sibling of a warm folder reads what differs and publishes how much.
#[test]
fn a_sibling_attaches_to_the_warm_folder() {
    let disk = Disk::of(&[
        ("main/A.java", "class A {}"),
        ("main/B.kt", "class B"),
        ("side/A.java", "class A {}"),
        ("side/B.kt", "class B { val changed = 1 }"),
        ("side/C.kt", "class C"),
    ]);
    let (main, side) = (disk.folder("main"), disk.folder("side"));
    let host = Daemon::new();
    let mut warm = Session::default();
    warm.index(&disk, &[main], Some(&host));
    let base = host.publications().remove(0).1.unwrap().0;

    let daemon = Daemon::offering(Some(base));
    let mut session = Session::default();
    session.index(&disk, std::slice::from_ref(&side), Some(&daemon));
    assert_eq!(session.members(&side), ["A.java", "B.kt", "C.kt"]);
    assert_eq!(
        session.text(&side.join("B.kt")),
        "class B { val changed = 1 }"
    );
    let (root, publication) = daemon.publications().remove(0);
    let (own, delta) = publication.unwrap();
    assert_eq!((root, own.root()), (side.clone(), side.as_path()));
    assert_eq!((own.file_count(), delta), (3, Some(2)));
    assert_eq!(session.published[0].delta_files, Some(2));
}

/// A file whose tree a sibling holds in memory is not read from the store,
/// so the probe leaves it out. The store holds it all the same.
#[test]
fn a_warm_sibling_spares_the_store() {
    let disk = Disk::of(&[
        ("main/A.java", "class A {}"),
        ("main/B.kt", "class B"),
        ("side/A.java", "class A {}"),
        ("side/B.kt", "class B"),
    ]);
    let (main, side) = (disk.folder("main"), disk.folder("side"));
    let sources = [side.join("A.java"), side.join("B.kt")];

    let mut before = Session::default();
    let mut scan = before.scan(&disk, std::slice::from_ref(&side), None);
    let (store, _) = scan.stores.remove(0).unwrap();
    before.attach(scan, None);
    let files = sources.each_ref().map(|source| before.source(source));
    persist(&before.db, &store, &files, &workspace_indexes()).unwrap();

    let host = Daemon::new();
    let mut warm = Session::default();
    warm.index(&disk, std::slice::from_ref(&main), Some(&host));
    item_tree(&warm.db, warm.source(&main.join("A.java")));
    let base = host.publications().remove(0).1.unwrap().0;

    let daemon = Daemon::offering(Some(base));
    let mut session = Session::default();
    let mut scan = session.scan(&disk, &[side], Some(&daemon));
    let (_, presence) = scan.stores.remove(0).unwrap();
    session.attach(scan, Some(&daemon));
    let offered = sources
        .each_ref()
        .map(|source| presence.needs_attach(&session.db, session.source(source)));
    assert_eq!(offered, [false, true]);
}
