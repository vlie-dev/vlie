// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use notify::event::{ModifyKind, RenameMode};
use notify::{ErrorKind, EventKind, RecursiveMode};
use std::path::Path;
use vlie_vfs::{
    ChangeKind, NativeWatcher,
    watcher::{POLL_INTERVAL, out_of_watches},
};

#[test]
fn review_watcher_rescan_flag_recovers_registered_paths() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let (tx, rx) = vlie_vfs::disk_channel(64);
    let mut watcher = NativeWatcher::forwarding(tx, |_| true).unwrap();
    watcher.watch(&root).unwrap();
    watcher.forward_event(Ok(
        notify::Event::new(EventKind::Other).set_flag(notify::event::Flag::Rescan)
    ));
    let event = rx.try_recv_event().unwrap();
    assert_eq!(event.path, root);
    assert_eq!(event.kind, ChangeKind::Created);
}

#[test]
fn only_running_out_of_watches_falls_back_to_polling() {
    assert!(out_of_watches(&notify::Error::new(
        ErrorKind::MaxFilesWatch
    )));
    assert!(out_of_watches(&notify::Error::io(std::io::Error::from(
        std::io::ErrorKind::StorageFull
    ))));
    #[cfg(unix)]
    assert!(out_of_watches(&notify::Error::io(
        std::io::Error::from_raw_os_error(28)
    )));
    assert!(!out_of_watches(&notify::Error::path_not_found()));
}

#[test]
fn rename_events_map_from_to_and_both_for_directory_renames() {
    let dir = tempfile::tempdir().unwrap();
    let old_dir = dir.path().join("old_pkg");
    let new_dir = dir.path().join("new_pkg");
    std::fs::create_dir(&new_dir).unwrap();

    let (tx, rx) = vlie_vfs::disk_channel(64);
    let watcher = NativeWatcher::forwarding(tx, |_| true).unwrap();

    watcher.forward_event(Ok(notify::Event::new(EventKind::Modify(ModifyKind::Name(
        RenameMode::From,
    )))
    .add_path(old_dir.clone())));
    let from_ev = rx.try_recv_event().unwrap();
    assert_eq!(
        (from_ev.path.as_path(), from_ev.kind),
        (old_dir.as_path(), ChangeKind::Deleted)
    );

    watcher.forward_event(Ok(notify::Event::new(EventKind::Modify(ModifyKind::Name(
        RenameMode::To,
    )))
    .add_path(new_dir.clone())));
    let to_ev = rx.try_recv_event().unwrap();
    assert_eq!(
        (to_ev.path.as_path(), to_ev.kind),
        (new_dir.as_path(), ChangeKind::Created)
    );

    watcher.forward_event(Ok(notify::Event::new(EventKind::Modify(ModifyKind::Name(
        RenameMode::Both,
    )))
    .add_path(old_dir.clone())
    .add_path(new_dir.clone())));
    let first = rx.try_recv_event().unwrap();
    let second = rx.try_recv_event().unwrap();
    assert_eq!(
        (first.path.as_path(), first.kind),
        (old_dir.as_path(), ChangeKind::Deleted)
    );
    assert_eq!(
        (second.path.as_path(), second.kind),
        (new_dir.as_path(), ChangeKind::Created)
    );

    // `RenameMode::Any` and single-path `Both` infer `Created`/`Deleted`
    // from path presence.
    watcher.forward_event(Ok(notify::Event::new(EventKind::Modify(ModifyKind::Name(
        RenameMode::Any,
    )))
    .add_path(old_dir.clone())
    .add_path(new_dir.clone())));
    let any_old = rx.try_recv_event().unwrap();
    let any_new = rx.try_recv_event().unwrap();
    assert_eq!((any_old.path, any_old.kind), (old_dir, ChangeKind::Deleted));
    assert_eq!((any_new.path, any_new.kind), (new_dir, ChangeKind::Created));
}

#[test]
fn watch_file_inside_recursive_root_keeps_recursive_mode_and_unwatch_cleans_missing() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let config = root.join(".vlie.toml");
    std::fs::write(&config, "[lint]\n").unwrap();
    let sub = root.join("sub");
    std::fs::create_dir(&sub).unwrap();

    let (tx, _rx) = vlie_vfs::disk_channel(64);
    let mut watcher = NativeWatcher::forwarding(tx, |_| true).unwrap();

    // Duplicate recursive watches are deduplicated.
    watcher.watch(&root).unwrap();
    watcher.watch(&root).unwrap();
    assert_eq!(watcher.registrations().len(), 1);

    // Watching a file inside the recursive root keeps Recursive mode and
    // deduplicates repeats.
    watcher.watch_file(&config).unwrap();
    watcher.watch_file(&config).unwrap();
    {
        let watched = watcher.registrations();
        assert_eq!(watched.len(), 2);
        assert!(watched.iter().all(|r| r.1 == RecursiveMode::Recursive));
    }

    // Bare relative filenames watch `.` instead of failing on an empty parent.
    watcher.watch_file(Path::new(".vlie.toml")).unwrap();
    watcher.unwatch(Path::new(".")).unwrap();

    // Unwatching a deleted directory removes its registration even if the
    // backend reports an error.
    watcher.watch(&sub).unwrap();
    std::fs::remove_dir(&sub).unwrap();
    let _ = watcher.unwatch(&sub);
    assert!(watcher.registrations().iter().all(|r| r.0 != sub));
}

#[test]
fn a_children_watch_recovers_as_the_parent_directory() {
    let dir = tempfile::tempdir().unwrap();
    let parent = dir.path().canonicalize().unwrap();
    let (tx, rx) = vlie_vfs::disk_channel(64);
    let mut watcher = NativeWatcher::forwarding(tx, |_| true).unwrap();
    watcher.watch_children(&parent).unwrap();
    watcher.forward_event(Err(notify::Error::generic("lost events")));
    let event = rx.try_recv_event().unwrap();
    assert_eq!(event.path, parent);
    assert_eq!(event.kind, ChangeKind::Created);
    watcher.unwatch(&parent).unwrap();
    watcher.forward_event(Err(notify::Error::generic("lost events")));
    assert!(rx.try_recv_event().is_err());
}

/// The polling fallback retains a deleted file's parent and reports the
/// file itself on loss of events, without asking for an ancestor rescan.
#[test]
fn a_watched_file_survives_recreation_and_recovers_as_a_file() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().canonicalize().unwrap().join(".vlie.toml");
    std::fs::write(&file, "[lint]\n").unwrap();
    let (tx, rx) = vlie_vfs::disk_channel(64);
    let watched_file = file.clone();
    let mut watcher = NativeWatcher::forwarding(tx, move |path| path == watched_file).unwrap();
    watcher.use_polling().unwrap();
    watcher.watch_file(&file).unwrap();
    let next = || rx.recv_event_timeout(POLL_INTERVAL * 5).unwrap();
    std::fs::remove_file(&file).unwrap();
    let event = next();
    assert_eq!(event.path, file);
    assert_eq!(event.kind, ChangeKind::Deleted);
    std::fs::write(&file, "[lint]\nenabled = false\n").unwrap();
    let event = next();
    assert_eq!(event.path, file);
    assert_eq!(event.kind, ChangeKind::Created);
    watcher.forward_event(Err(notify::Error::generic("lost events")));
    let event = next();
    assert_eq!(event.path, file);
    assert_eq!(event.kind, ChangeKind::Created);
}

/// A watcher reports a change under a root it polls, and the error that
/// may have lost events as a walk of every root.
#[test]
fn the_polling_watcher_reports_changes_and_an_error_as_a_walk() {
    let dir = tempfile::tempdir().unwrap();
    let (tx, rx) = vlie_vfs::disk_channel(64);
    let next = || rx.recv_event_timeout(POLL_INTERVAL * 5).unwrap();
    let mut watcher = NativeWatcher::forwarding(tx, |_| true).unwrap();
    watcher.use_polling().unwrap();
    watcher.watch(dir.path()).unwrap();
    std::fs::write(dir.path().join("A.java"), "class A {}").unwrap();
    // The new file also modifies the root, which a poll may report first.
    while !next().path.ends_with("A.java") {}
    watcher.forward_event(Err(notify::Error::generic("lost events")));
    loop {
        let event = next();
        if event.path == dir.path() && event.kind == ChangeKind::Created {
            break;
        }
    }
}
