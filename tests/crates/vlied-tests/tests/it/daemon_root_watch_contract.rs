// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::sync::mpsc;

use rustc_hash::FxHashSet;

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use vlied::daemon::root_watch::{Registration, RootWatcher};

#[test]
fn parent_events_select_only_their_roots_including_nested_roots() {
    let _cache = crate::engine_test_cache();
    let tmp = tempfile::tempdir().unwrap();
    let parent = tmp.path().canonicalize().unwrap();
    let first = parent.join("first");
    let nested = first.join("nested");
    let sibling = parent.join("sibling");
    let other_parent = parent.join("other");
    fs::create_dir_all(&nested).unwrap();
    fs::create_dir_all(&sibling).unwrap();
    fs::create_dir_all(&other_parent).unwrap();
    let watcher = RootWatcher::new(|_, _| false);
    let first_registration = Arc::new(Registration);
    watcher.watch(&first, &first_registration, || true);
    watcher.watch(&first, &first_registration, || true);
    watcher.watch(&nested, &Arc::new(Registration), || true);
    watcher.watch(&sibling, &Arc::new(Registration), || true);
    for id in 0..32 {
        let root = other_parent.join(id.to_string());
        fs::create_dir(&root).unwrap();
        watcher.watch(&root, &Arc::new(Registration), || true);
    }
    {
        let watched = watcher.test_watched();
        let paths = |path: &Path| {
            watched
                .candidates(Some(path), false)
                .into_iter()
                .map(|(root, _)| root)
                .collect::<FxHashSet<_>>()
        };
        let selected = paths(&parent);
        assert_eq!(
            selected,
            FxHashSet::from_iter([first.clone(), sibling.clone()])
        );
        assert_eq!(watched.candidates_examined(), 2);
        let selected = paths(&first);
        assert_eq!(
            selected,
            FxHashSet::from_iter([first.clone(), nested.clone()])
        );
        assert_eq!(paths(&nested), FxHashSet::from_iter([nested.clone()]));
        assert!(
            watched
                .candidates(Some(&parent.join("unrelated")), false)
                .is_empty()
        );
        assert_eq!(watched.candidates(None, true).len(), 35);
        assert!(watched.candidates(None, false).is_empty());
    }
    watcher.unwatch(&first, &first_registration);
    watcher.unwatch(&first, &first_registration);
    let watched = watcher.test_watched();
    let paths = |path: &Path| {
        watched
            .candidates(Some(path), false)
            .into_iter()
            .map(|(root, _)| root)
            .collect::<Vec<_>>()
    };
    assert_eq!(paths(&parent), [sibling]);
    assert_eq!(paths(&first), [nested]);
    assert_eq!(watched.candidates(None, true).len(), 34);
}

#[test]
fn concurrent_parent_events_do_not_deadlock_watch_and_teardown_unwatches() {
    let _cache = crate::engine_test_cache();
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
    while watcher.tracked_counts() != (0, 0) && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(watcher.tracked_counts(), (0, 0));

    stop_noise.store(true, Ordering::Relaxed);
    noise.join().unwrap();
}
