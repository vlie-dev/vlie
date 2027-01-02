// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::sync::mpsc;

use rustc_hash::FxHashSet;

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use vlied::daemon::root_watch::{Registration, RootWatcher, WatchedRoots};

#[test]
fn parent_events_select_only_their_roots_including_nested_roots() {
    let tmp = tempfile::tempdir().unwrap();
    let parent = tmp.path().canonicalize().unwrap();
    let first = parent.join("first");
    let nested = first.join("nested");
    let sibling = parent.join("sibling");
    let other_parent = parent.join("other");
    fs::create_dir_all(&nested).unwrap();
    fs::create_dir_all(&sibling).unwrap();
    fs::create_dir_all(&other_parent).unwrap();

    let mut watched = WatchedRoots::default();
    assert!(watched.is_empty());
    let first_registration = Arc::new(Registration);
    let sibling_registration = Arc::new(Registration);
    assert!(watched.insert(first.clone(), Arc::clone(&first_registration)));
    assert!(!watched.insert(first.clone(), Arc::clone(&first_registration)));
    assert!(watched.insert(nested.clone(), Arc::new(Registration)));
    assert!(!watched.insert(sibling.clone(), Arc::clone(&sibling_registration)));
    for id in 0..32 {
        let root = other_parent.join(id.to_string());
        fs::create_dir(&root).unwrap();
        let new_parent = watched.insert(root, Arc::new(Registration));
        assert_eq!(new_parent, id == 0);
    }
    assert_eq!(watched.len(), 35);
    assert_eq!(watched.parent_count(), 3);

    let (selected, examined) =
        crate::count_trace_target("vlied::daemon::root_watch::candidate", || {
            watched
                .candidates(Some(&parent), false)
                .into_iter()
                .map(|(root, _)| root)
                .collect::<FxHashSet<_>>()
        });
    assert_eq!(
        selected,
        FxHashSet::from_iter([first.clone(), sibling.clone()])
    );
    assert_eq!(examined, 2);

    let paths = |watched: &WatchedRoots, path: &Path| {
        watched
            .candidates(Some(path), false)
            .into_iter()
            .map(|(root, _)| root)
            .collect::<FxHashSet<_>>()
    };
    assert_eq!(
        paths(&watched, &first),
        FxHashSet::from_iter([first.clone(), nested.clone()])
    );
    assert_eq!(
        paths(&watched, &nested),
        FxHashSet::from_iter([nested.clone()])
    );
    assert!(
        watched
            .candidates(Some(&parent.join("unrelated")), false)
            .is_empty()
    );
    assert_eq!(watched.candidates(None, true).len(), 35);
    assert!(watched.candidates(None, false).is_empty());

    // A stale registration cannot remove an active entry.
    assert_eq!(watched.remove(&first, &Arc::new(Registration)), None);
    assert_eq!(watched.remove(&first, &first_registration), Some(false));
    assert_eq!(watched.remove(&first, &first_registration), None);
    assert_eq!(watched.len(), 34);
    assert_eq!(
        paths(&watched, &parent),
        FxHashSet::from_iter([sibling.clone()])
    );
    assert_eq!(paths(&watched, &first), FxHashSet::from_iter([nested]));
    assert_eq!(watched.candidates(None, true).len(), 34);

    // Removing the last child of `parent` retires the parent watch entry.
    assert_eq!(watched.remove(&sibling, &sibling_registration), Some(true));
    assert_eq!(watched.parent_count(), 2);
}

#[test]
fn concurrent_parent_events_do_not_deadlock_watch_and_teardown_unwatches() {
    let tmp = tempfile::tempdir().unwrap();
    let parent = tmp.path().canonicalize().unwrap();
    let (tx, rx) = mpsc::channel();
    let watcher = RootWatcher::new(move |removed, _| {
        let _ = tx.send(removed.to_path_buf());
        true
    });

    let first = parent.join("ws-0");
    fs::create_dir(&first).unwrap();
    let first_registration = Arc::new(Registration);
    watcher.watch(&first, &first_registration, || true);

    // Generate rapid create/remove noise inside the watched parent while
    // registering and unregistering 32 sibling roots concurrently.
    let stop_noise = Arc::new(AtomicBool::new(false));
    let noise_flag = Arc::clone(&stop_noise);
    let noise_parent = parent.clone();
    let noise = std::thread::spawn(move || {
        let mut i = 0u64;
        while !noise_flag.load(Ordering::Relaxed) {
            let probe = noise_parent.join(format!("noise-{}", i % 16));
            let _ = fs::write(&probe, b"x");
            let _ = fs::remove_file(&probe);
            i = i.wrapping_add(1);
        }
    });

    let mut dirs = vec![(first.clone(), first_registration)];
    for idx in 1..32 {
        let dir = parent.join(format!("ws-{idx}"));
        fs::create_dir(&dir).unwrap();
        let registration = Arc::new(Registration);
        watcher.watch(&dir, &registration, || true);
        dirs.push((dir, registration));
    }
    for (dir, registration) in dirs.iter().skip(1) {
        watcher.unwatch(dir, registration);
    }

    // Removing the remaining watched root triggers teardown and unwatches it.
    fs::remove_dir_all(&first).unwrap();
    let removed = rx
        .recv_timeout(Duration::from_secs(60))
        .expect("watcher should report removed root without deadlocking");
    assert_eq!(removed, first);

    // Wait briefly for the receiver thread to finish `unwatch_locked`.
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    while (watcher.watched_root_count(), watcher.watched_parent_count()) != (0, 0)
        && std::time::Instant::now() < deadline
    {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        (watcher.watched_root_count(), watcher.watched_parent_count()),
        (0, 0)
    );

    stop_noise.store(true, Ordering::Relaxed);
    noise.join().unwrap();

    // Recreating and removing `first` again after teardown must produce no
    // further removal event once the watcher unwatched it.
    std::thread::sleep(Duration::from_millis(100));
    fs::create_dir(&first).unwrap();
    fs::remove_dir_all(&first).unwrap();
    assert!(
        rx.recv_timeout(Duration::from_millis(300)).is_err(),
        "unwatched root must not fire again after teardown"
    );
}
