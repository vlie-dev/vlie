// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Publishing the folders again after their files changed.

use std::path::PathBuf;

use vlie_lsp_workspace_indexing::{PublishedRoot, refresh_sibling_bases};
use vlie_vfs::{ChangeKind, FileDurability, RawFileEvent};

use crate::support::{Daemon, Disk, Session, partition};

/// Apply what the disk has at `paths` to `session`.
fn sync(session: &mut Session, paths: &[PathBuf]) {
    let events: Vec<_> = paths
        .iter()
        .map(|path| RawFileEvent {
            path: path.clone(),
            kind: ChangeKind::Modified,
        })
        .collect();
    let validated = session
        .vfs
        .validate_disk_events(&events, |_| FileDurability::Medium);
    let (db, vfs) = (&mut session.db, &mut session.vfs);
    let summary = vlie_workspace::apply_disk_changes(db, vfs, validated.changes);
    vlie_workspace::place_arrivals(db, vfs, &summary.arrived);
}

fn refresh(session: &mut Session, daemon: &Daemon) {
    refresh_sibling_bases(
        &mut session.db,
        &session.vfs,
        &daemon.sharing,
        &session.published,
        &mut session.retentions,
    );
}

/// The relative paths a publication names, in order.
fn names(base: &vlie_workspace_git::SiblingBase) -> Vec<&str> {
    let mut names: Vec<_> = base
        .relative_paths()
        .iter()
        .map(|path| path.to_str().unwrap())
        .collect();
    names.sort();
    names
}

/// Each folder is published again with the files it has now, and with what
/// its indexing found out about it. The texts nothing holds any more go.
#[test]
fn a_change_publishes_each_folder_again() {
    let disk = Disk::of(&[
        ("one/A.java", "class A {}"),
        ("one/B.java", "class B {}"),
        ("two/C.kt", "class C"),
    ]);
    let roots = [disk.folder("one"), disk.folder("two")];
    let daemon = Daemon::new();
    let mut session = Session::default();
    session.index(&disk, &roots, Some(&daemon));
    daemon.publications();
    session.published[1].delta_files = Some(7);
    session.published[1].generated_roots_rel = vec!["own/generated".into()];

    let edited = disk.write("one/A.java", "class A { int x; }");
    let added = disk.write("one/N.kt", "class N");
    let removed = disk.folder("one/B.java");
    std::fs::remove_file(&removed).unwrap();
    sync(&mut session, &[edited, added, removed]);
    refresh(&mut session, &daemon);

    let published = daemon.publications();
    let of = |index: usize| {
        let (root, publication) = &published[index];
        assert_eq!(*root, roots[index]);
        let (base, delta) = publication.as_ref().unwrap();
        assert_eq!(base.root(), roots[index]);
        (base, *delta)
    };
    assert_eq!(published.len(), 2);
    let (one, delta) = of(0);
    assert_eq!((names(one), delta), (vec!["A.java", "N.kt"], None));
    let (two, delta) = of(1);
    assert_eq!((names(two), delta), (vec!["C.kt"], Some(7)));
    assert_eq!(two.generated_roots_rel(), [PathBuf::from("own/generated")]);

    let partitions: Vec<_> = session
        .retentions
        .iter()
        .map(vlie_workspace::SessionRetention::partition)
        .collect();
    assert_eq!(partitions, roots.each_ref().map(|root| partition(root)));
    drop(published);
    let interner = &daemon.sharing.interner;
    let stats = interner.partition_stats(partitions[0]);
    assert_eq!(stats.live_entries, 2, "the edited and the added text");
}

/// A refresh can come when a folder was closed. Its publication is left as
/// it is, the session no longer retains its texts, and the partition that
/// held them alone goes.
#[test]
fn a_closed_folder_leaves_its_partition() {
    let disk = Disk::of(&[("one/A.java", "class A {}"), ("two/B.kt", "class B")]);
    let roots = [disk.folder("one"), disk.folder("two")];
    let daemon = Daemon::new();
    let mut session = Session::default();
    session.index(&disk, &roots, Some(&daemon));
    daemon.publications();
    let interner = daemon.sharing.interner.clone();
    assert_eq!(interner.slot_count(partition(&roots[0])), 1);

    session.published.remove(0);
    let removed = disk.folder("one/A.java");
    std::fs::remove_file(&removed).unwrap();
    sync(&mut session, &[removed]);
    refresh(&mut session, &daemon);
    let published = daemon.publications();
    assert_eq!(published.len(), 1);
    assert_eq!(published[0].0, roots[1]);
    assert_eq!(session.retentions.len(), 1);
    assert_eq!(interner.slot_count(partition(&roots[0])), 0);
    assert_eq!(interner.slot_count(partition(&roots[1])), 1);
}

/// Before the first folder is installed there is no file to publish.
#[test]
fn a_refresh_before_an_installation_publishes_no_files() {
    let disk = Disk::of(&[("app/A.java", "class A {}")]);
    let app = disk.folder("app");
    let daemon = Daemon::new();
    let mut session = Session::default();
    session.published.push(PublishedRoot {
        root: app.clone(),
        model_fingerprint: 0,
        generated_roots_rel: Vec::new(),
        delta_files: None,
    });
    refresh(&mut session, &daemon);
    let (root, publication) = daemon.publications().remove(0);
    assert_eq!(root, app);
    assert_eq!(publication.unwrap().0.file_count(), 0);
}
