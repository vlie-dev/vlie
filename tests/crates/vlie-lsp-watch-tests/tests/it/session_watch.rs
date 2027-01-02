// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a watch holds between its sources and the workspace: the buffer,
//! the generation and the classification of each batch.

use std::path::{Path, PathBuf};
use std::sync::mpsc::sync_channel;

use vlie_lsp_watch::session_watch::{
    DiskChanged, ScannerSnapshotRequested, Watch, classify_events, snapshot_requested,
};
use vlie_vfs::ChangeKind::{Created, Deleted, Modified};
use vlie_vfs::{ChangeKind, FileLanguage, RawFileEvent, Vfs};

use crate::support::project;

fn event(path: impl Into<PathBuf>, kind: ChangeKind) -> RawFileEvent {
    RawFileEvent {
        path: path.into(),
        kind,
    }
}

/// The paths and kinds of `events`, in their order.
fn told(events: &[RawFileEvent]) -> Vec<(&Path, ChangeKind)> {
    events
        .iter()
        .map(|event| (event.path.as_path(), event.kind))
        .collect()
}

/// The buffered paths and kinds, and whether the buffer lost any.
fn taken(watch: &mut Watch) -> (Vec<(PathBuf, ChangeKind)>, bool) {
    let (events, lost) = watch.take_buffered();
    let events = events.into_iter().map(|event| (event.path, event.kind));
    (events.collect(), lost)
}

/// `count` files that were created.
fn arrivals(count: usize) -> Vec<RawFileEvent> {
    (0..count)
        .map(|i| event(format!("/w/a/F{i}.java"), Created))
        .collect()
}

#[test]
fn buffered_changes_coalesce_across_reports_and_reset_on_discard() {
    let mut watch = Watch::default();
    let java = Path::new("/w/A.java");
    let kotlin = Path::new("/w/B.kt");
    watch.buffer(vec![event(java, Created)]);
    watch.buffer(vec![event(kotlin, Modified)]);
    watch.buffer(vec![
        event(java, Modified),
        event(kotlin, Deleted),
        event(kotlin, Created),
    ]);
    let (events, lost) = watch.take_buffered();
    assert_eq!(told(&events), [(java, Created), (kotlin, Created)]);
    assert!(!lost);
    assert_eq!(taken(&mut watch), (Vec::new(), false));

    watch.buffer(vec![event(java, Created)]);
    watch.discard_buffered();
    watch.buffer(vec![event(java, Modified)]);
    let (events, _) = watch.take_buffered();
    assert_eq!(told(&events), [(java, Modified)]);
}

/// SPC-0266: the buffer holds 65,536 distinct paths, and one more is a loss
/// that replaces them all.
#[test]
fn watch_coverage_full_buffer_preserves_loss() {
    const LIMIT: usize = 65_536;
    let mut watch = Watch::default();
    watch.buffer(arrivals(LIMIT));
    // A path the buffer holds needs no more room.
    watch.buffer(vec![event("/w/a/F0.java", Deleted)]);
    let (events, lost) = watch.take_buffered();
    assert_eq!((events.len(), lost), (LIMIT, false));
    assert_eq!(events[0].kind, Deleted);

    watch.buffer(arrivals(LIMIT));
    watch.buffer(vec![
        event("/w/a/OneMore.java", Created),
        event("/w/a/AndOne.java", Created),
    ]);
    watch.buffer(vec![event("/w/a/Later.kt", Created)]);
    assert_eq!(taken(&mut watch), (Vec::new(), true));

    // The recovery that answers the loss starts from an empty buffer.
    watch.buffer(vec![event("/w/a/Next.kt", Created)]);
    let (events, lost) = watch.take_buffered();
    assert_eq!((events.len(), lost), (1, false));
}

/// A scan that reads the disk after a loss needs no recovery for it, and one
/// that is known to have missed something does, whatever was buffered.
#[test]
fn a_recorded_loss_takes_the_buffer_and_ends_with_the_next_scan() {
    let mut watch = Watch::default();
    watch.buffer(arrivals(1));
    watch.record_loss();
    assert_eq!(taken(&mut watch), (Vec::new(), true));
    watch.record_loss();
    watch.discard_buffered();
    watch.buffer(arrivals(1));
    let (events, lost) = watch.take_buffered();
    assert_eq!((events.len(), lost), (1, false));
}

/// REQ-9862: only a source of the running generation may reach the database.
#[test]
fn a_batch_of_another_generation_is_dropped() {
    let mut watch = Watch::default();
    watch.invalidate();
    let current = watch.generation();
    let batch = |generation| DiskChanged {
        generation,
        events: vec![event("/w/A.java", Modified)],
    };
    for stale in [current - 1, current + 1] {
        assert!(classify_events(&mut watch, &[], batch(stale)).is_none());
    }
    let (lost, events) = classify_events(&mut watch, &[], batch(current)).unwrap();
    assert!(!lost);
    assert_eq!(told(&events), [(Path::new("/w/A.java"), Modified)]);
}

/// The native watcher reports a folder as created when it lost events there,
/// so the folder is recovered whole, and what else the batch names is kept.
#[test]
fn a_report_of_a_folder_itself_asks_for_recovery() {
    let project = project();
    let roots = project.roots();
    let root = project.root.as_path();
    let source = root.join("A.java");
    let package = root.join("pkg");
    for (kind, recovers) in [(Created, true), (Modified, false), (Deleted, false)] {
        let mut watch = Watch::default();
        let changed = DiskChanged {
            generation: watch.generation(),
            events: vec![
                event(root, kind),
                event(&package, Created),
                event(&source, Created),
            ],
        };
        let (lost, events) = classify_events(&mut watch, &roots, changed).unwrap();
        assert_eq!(lost, recovers, "{kind:?}");
        let mut kept = vec![(package.as_path(), Created), (source.as_path(), Created)];
        if !recovers {
            kept.insert(0, (root, kind));
        }
        assert_eq!(told(&events), kept, "{kind:?}");
    }
}

/// The watcher reports canonical paths, and the client can name the folder
/// by a link.
#[cfg(unix)]
#[test]
fn a_linked_folder_is_recovered_by_either_name() {
    let project = project();
    let alias = project.base.join("alias");
    std::os::unix::fs::symlink(&project.root, &alias).unwrap();
    for reported in [&alias, &project.root] {
        let mut watch = Watch::default();
        let changed = DiskChanged {
            generation: watch.generation(),
            events: vec![event(reported, Created)],
        };
        let (lost, events) =
            classify_events(&mut watch, std::slice::from_ref(&alias), changed).unwrap();
        assert!(lost && events.is_empty(), "{reported:?}");
    }
}

/// A scanner of an earlier generation gets no snapshot, so it stops.
#[test]
fn a_stale_scanner_gets_no_snapshot() {
    let project = project();
    let source = project.write("app/A.java", "class A {}");
    let mut vfs = Vfs::new();
    let file = vfs.intern_file(&source, FileLanguage::Java);
    vfs.load_file(file).unwrap();
    let mut watch = Watch::default();
    watch.invalidate();
    let ask = |generation| {
        let (reply, answer) = sync_channel(1);
        snapshot_requested(&watch, &vfs, ScannerSnapshotRequested { generation, reply });
        answer.recv()
    };
    let current = watch.generation();
    assert!(ask(current - 1).is_err());
    assert!(ask(current + 1).is_err());
    let files = ask(current).unwrap().files;
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path, source);
}

/// A scanner that stopped waiting for its answer is no failure.
#[test]
fn a_scanner_that_left_is_answered_without_harm() {
    let watch = Watch::default();
    let (reply, answer) = sync_channel(1);
    drop(answer);
    let generation = watch.generation();
    snapshot_requested(
        &watch,
        &Vfs::new(),
        ScannerSnapshotRequested { generation, reply },
    );
}

/// A recovery of the extensions' configuration is installed only while
/// nothing read it later, which each revision tells, also across a reload.
#[test]
fn every_configuration_read_gets_a_revision_of_its_own() {
    let mut watch = Watch::default();
    let first = watch.bump_extension_revision();
    assert_eq!(watch.extension_revision(), first);
    watch.invalidate();
    assert_eq!(watch.extension_revision(), first);
    assert!(watch.bump_extension_revision() > first);
}
