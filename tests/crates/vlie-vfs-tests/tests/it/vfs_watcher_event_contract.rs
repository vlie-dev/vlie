// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use notify::event::{ModifyKind, RenameMode};
use notify::{ErrorKind, EventKind, RecursiveMode};
use std::path::Path;
use vlie_test_mocks::vfs::MemoryWatchFactory;
use vlie_vfs::{ChangeKind, NativeWatcher, watcher::POLL_INTERVAL};

#[test]
fn review_watcher_rescan_flag_recovers_registered_paths() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let (tx, rx) = vlie_vfs::disk_channel(64);
    let factory = MemoryWatchFactory::default();
    let mut watcher = NativeWatcher::with_factory(tx, |_| true, factory.clone()).unwrap();
    watcher.watch(&root).unwrap();
    factory.emit(Ok(
        notify::Event::new(EventKind::Other).set_flag(notify::event::Flag::Rescan)
    ));
    let event = rx.try_recv_event().unwrap();
    assert_eq!(event.path, root);
    assert_eq!(event.kind, ChangeKind::Created);
}

#[test]
fn only_running_out_of_watches_falls_back_to_polling() {
    for error in [
        notify::Error::new(ErrorKind::MaxFilesWatch),
        notify::Error::io(std::io::ErrorKind::StorageFull.into()),
        #[cfg(unix)]
        notify::Error::io(std::io::Error::from_raw_os_error(28)),
    ] {
        let root = Path::new("/watch-root");
        let factory = MemoryWatchFactory::default();
        let (tx, _rx) = vlie_vfs::disk_channel(8);
        let mut watcher = NativeWatcher::with_factory(tx, |_| true, factory.clone()).unwrap();
        factory.fail_watch(root, false, error);
        watcher.watch(root).unwrap();
        assert_eq!(factory.starts(), [false, true]);
        assert_eq!(factory.registration(root), Some(RecursiveMode::Recursive));
    }
    let root = Path::new("/watch-root");
    let factory = MemoryWatchFactory::default();
    let (tx, _rx) = vlie_vfs::disk_channel(8);
    let mut watcher = NativeWatcher::with_factory(tx, |_| true, factory.clone()).unwrap();
    factory.fail_watch(root, false, notify::Error::path_not_found());
    assert!(watcher.watch(root).is_err());
    assert_eq!(factory.starts(), [false]);
}

#[test]
fn rename_events_map_from_to_and_both_for_directory_renames() {
    let dir = tempfile::tempdir().unwrap();
    let old_dir = dir.path().join("old_pkg");
    let new_dir = dir.path().join("new_pkg");
    std::fs::create_dir(&new_dir).unwrap();

    let (tx, rx) = vlie_vfs::disk_channel(64);
    let factory = MemoryWatchFactory::default();
    let _watcher = NativeWatcher::with_factory(tx, |_| true, factory.clone()).unwrap();

    factory.emit(Ok(notify::Event::new(EventKind::Modify(ModifyKind::Name(
        RenameMode::From,
    )))
    .add_path(old_dir.clone())));
    let from_ev = rx.try_recv_event().unwrap();
    assert_eq!(
        (from_ev.path.as_path(), from_ev.kind),
        (old_dir.as_path(), ChangeKind::Deleted)
    );

    factory.emit(Ok(notify::Event::new(EventKind::Modify(ModifyKind::Name(
        RenameMode::To,
    )))
    .add_path(new_dir.clone())));
    let to_ev = rx.try_recv_event().unwrap();
    assert_eq!(
        (to_ev.path.as_path(), to_ev.kind),
        (new_dir.as_path(), ChangeKind::Created)
    );

    factory.emit(Ok(notify::Event::new(EventKind::Modify(ModifyKind::Name(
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
    factory.emit(Ok(notify::Event::new(EventKind::Modify(ModifyKind::Name(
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

    let (tx, rx) = vlie_vfs::disk_channel(64);
    let factory = MemoryWatchFactory::default();
    let mut watcher = NativeWatcher::with_factory(tx, |_| true, factory.clone()).unwrap();

    // Duplicate recursive watches are deduplicated.
    watcher.watch(&root).unwrap();
    watcher.watch(&root).unwrap();
    assert_eq!(factory.registration(&root), Some(RecursiveMode::Recursive));

    // Watching a file inside the recursive root keeps Recursive mode and
    // deduplicates repeats.
    watcher.watch_file(&config).unwrap();
    watcher.watch_file(&config).unwrap();
    assert_eq!(factory.registration(&root), Some(RecursiveMode::Recursive));
    factory.emit(Err(notify::Error::generic("lost events")));
    assert_eq!(rx.try_recv_event().unwrap().path, root);
    assert_eq!(rx.try_recv_event().unwrap().path, config);
    assert!(rx.try_recv_event().is_err());

    // Bare relative filenames watch `.` instead of failing on an empty parent.
    watcher.watch_file(Path::new(".vlie.toml")).unwrap();
    assert_eq!(
        factory.registration(Path::new(".")),
        Some(RecursiveMode::NonRecursive)
    );
    watcher.unwatch(Path::new(".")).unwrap();

    // Unwatching a deleted directory removes its registration even if the
    // backend reports an error.
    watcher.watch(&sub).unwrap();
    std::fs::remove_dir(&sub).unwrap();
    factory.forget_registration(&sub);
    assert!(watcher.unwatch(&sub).is_err());
    factory.emit(Err(notify::Error::generic("lost events")));
    assert_eq!(rx.try_recv_event().unwrap().path, root);
    assert_eq!(rx.try_recv_event().unwrap().path, config);
    assert!(rx.try_recv_event().is_err());
}

#[test]
fn a_children_watch_recovers_as_the_parent_directory() {
    let dir = tempfile::tempdir().unwrap();
    let parent = dir.path().canonicalize().unwrap();
    let (tx, rx) = vlie_vfs::disk_channel(64);
    let factory = MemoryWatchFactory::default();
    let mut watcher = NativeWatcher::with_factory(tx, |_| true, factory.clone()).unwrap();
    watcher.watch_children(&parent).unwrap();
    factory.emit(Err(notify::Error::generic("lost events")));
    let event = rx.try_recv_event().unwrap();
    assert_eq!(event.path, parent);
    assert_eq!(event.kind, ChangeKind::Created);
    watcher.unwatch(&parent).unwrap();
    factory.emit(Err(notify::Error::generic("lost events")));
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
    let factory = MemoryWatchFactory::real_polling();
    let mut watcher =
        NativeWatcher::with_factory(tx, move |path| path == watched_file, factory.clone()).unwrap();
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
    factory.emit(Err(notify::Error::generic("lost events")));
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
    let factory = MemoryWatchFactory::real_polling();
    let mut watcher = NativeWatcher::with_factory(tx, |_| true, factory.clone()).unwrap();
    watcher.watch(dir.path()).unwrap();
    std::fs::write(dir.path().join("A.java"), "class A {}").unwrap();
    // The new file also modifies the root, which a poll may report first.
    while !next().path.ends_with("A.java") {}
    factory.emit(Err(notify::Error::generic("lost events")));
    loop {
        let event = next();
        if event.path == dir.path() && event.kind == ChangeKind::Created {
            break;
        }
    }
}

#[test]
fn polling_fallback_forgets_vanished_roots_and_preserves_surviving_modes() {
    let factory = MemoryWatchFactory::default();
    let (tx, rx) = vlie_vfs::disk_channel(8);
    let mut watcher = NativeWatcher::with_factory(tx, |_| true, factory.clone()).unwrap();
    let old = Path::new("/old");
    let kept = Path::new("/kept");
    let new = Path::new("/new");
    watcher.watch(old).unwrap();
    watcher.watch_children(kept).unwrap();
    factory.fail_watch(new, false, notify::Error::new(ErrorKind::MaxFilesWatch));
    factory.fail_watch(old, true, notify::Error::path_not_found());
    watcher.watch(new).unwrap();
    assert_eq!(factory.starts(), [false, true]);
    assert_eq!(factory.registration(old), None);
    assert_eq!(
        factory.registration(kept),
        Some(RecursiveMode::NonRecursive)
    );
    assert_eq!(factory.registration(new), Some(RecursiveMode::Recursive));
    factory.emit(Err(notify::Error::generic("recovery")));
    assert_eq!(rx.try_recv_event().unwrap().path, kept);
    assert_eq!(rx.try_recv_event().unwrap().path, new);
    assert!(rx.try_recv_event().is_err());
}

#[test]
fn file_watches_in_one_parent_recover_each_file_once() {
    let factory = MemoryWatchFactory::default();
    let (tx, rx) = vlie_vfs::disk_channel(8);
    let mut watcher = NativeWatcher::with_factory(tx, |_| true, factory.clone()).unwrap();
    let root = Path::new("/root");
    let a = root.join("A.java");
    let b = root.join("B.kt");
    watcher.watch_file(&a).unwrap();
    watcher.watch_file(&b).unwrap();
    watcher.watch_file(&a).unwrap();
    assert_eq!(
        factory.registration(root),
        Some(RecursiveMode::NonRecursive)
    );
    factory.emit(Err(notify::Error::generic("recovery")));
    assert_eq!(rx.try_recv_event().unwrap().path, a);
    assert_eq!(rx.try_recv_event().unwrap().path, b);
    assert!(rx.try_recv_event().is_err());
}

#[test]
fn mock_and_polling_backend_share_registration_contract() {
    use std::sync::Arc;
    use vlie_vfs::watcher::{NotifyWatchFactory, WatchFactory, WatchHandler};
    fn contract(factory: &impl WatchFactory, path: &Path) {
        let handler: WatchHandler = Arc::new(|_| {});
        let mut backend = factory.start(&handler, true).unwrap();
        backend.watch(path, RecursiveMode::NonRecursive).unwrap();
        backend.unwatch(path).unwrap();
        backend.watch(path, RecursiveMode::Recursive).unwrap();
        backend.unwatch(path).unwrap();
    }
    let tmp = tempfile::tempdir().unwrap();
    contract(&MemoryWatchFactory::default(), tmp.path());
    contract(&NotifyWatchFactory, tmp.path());
}

#[test]
fn rename_both_single_and_extra_paths_use_presence_and_filtering() {
    let tmp = tempfile::tempdir().unwrap();
    let present = tmp.path().join("Present.kt");
    let absent = tmp.path().join("Absent.java");
    let excluded = tmp.path().join("Excluded.kt");
    std::fs::write(&present, "class Present").unwrap();
    let factory = MemoryWatchFactory::default();
    let (tx, rx) = vlie_vfs::disk_channel(8);
    let ignored = excluded.clone();
    let _watcher = NativeWatcher::with_factory(tx, move |p| p != ignored, factory.clone()).unwrap();
    let rename = || notify::Event::new(EventKind::Modify(ModifyKind::Name(RenameMode::Both)));
    factory.emit(Ok(rename()));
    assert!(rx.try_recv_event().is_err());
    factory.emit(Ok(rename().add_path(present.clone())));
    assert_eq!(rx.try_recv_event().unwrap().kind, ChangeKind::Created);
    factory.emit(Ok(rename().add_path(absent.clone())));
    assert_eq!(rx.try_recv_event().unwrap().kind, ChangeKind::Deleted);
    factory.emit(Ok(rename()
        .add_path(absent.clone())
        .add_path(present.clone())
        .add_path(absent.clone())
        .add_path(excluded)));
    for (path, kind) in [
        (&absent, ChangeKind::Deleted),
        (&present, ChangeKind::Created),
        (&absent, ChangeKind::Deleted),
    ] {
        let event = rx.try_recv_event().unwrap();
        assert_eq!(&event.path, path);
        assert_eq!(event.kind, kind);
    }
    assert!(rx.try_recv_event().is_err());
}

#[test]
fn adding_recursive_watch_upgrades_existing_child_registrations() {
    let factory = MemoryWatchFactory::default();
    let (tx, rx) = vlie_vfs::disk_channel(8);
    let mut watcher = NativeWatcher::with_factory(tx, |_| true, factory.clone()).unwrap();
    let root = Path::new("/repo");
    let file = root.join("A.kt");
    watcher.watch_file(&file).unwrap();
    assert_eq!(
        factory.registration(root),
        Some(RecursiveMode::NonRecursive)
    );
    watcher.watch(root).unwrap();
    assert_eq!(factory.registration(root), Some(RecursiveMode::Recursive));
    watcher.watch_children(root).unwrap();
    assert_eq!(factory.registration(root), Some(RecursiveMode::Recursive));
    factory.emit(Err(notify::Error::generic("recovery")));
    assert_eq!(rx.try_recv_event().unwrap().path, file);
    assert_eq!(rx.try_recv_event().unwrap().path, root);
    assert!(rx.try_recv_event().is_err());
    assert!(watcher.watch_file(Path::new("/")).is_err());
}
