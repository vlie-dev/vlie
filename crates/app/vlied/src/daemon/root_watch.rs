// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Watches active workspace roots' parent directories so removing a worktree
//! (`git worktree remove`) tears down its daemon session and releases its
//! interner references without waiting for another client call.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use parking_lot::Mutex;
use rustc_hash::FxHashMap;
use vlie_vfs::NativeWatcher;

/// Capacity of the root-watcher event channel; root removal events are rare.
const ROOT_WATCH_CAPACITY: usize = 256;

/// Poll timeout for checking shutdown while waiting for watcher events.
const POLL_INTERVAL: Duration = Duration::from_millis(200);

/// Identity of one retained slot's watch, shared by its owner and event
/// snapshots without keeping the workspace itself alive.
pub(super) struct Registration;

#[derive(Default)]
struct WatchedRoots {
    by_parent: FxHashMap<PathBuf, FxHashMap<PathBuf, Arc<Registration>>>,
    #[cfg(test)]
    candidates_examined: std::cell::Cell<usize>,
}

impl WatchedRoots {
    fn candidates(
        &self,
        event: Option<&Path>,
        lost_events: bool,
    ) -> Vec<(PathBuf, Arc<Registration>)> {
        #[cfg(test)]
        self.candidates_examined.set(0);
        if lost_events {
            return self
                .by_parent
                .values()
                .flatten()
                .map(|(root, registration)| (root.clone(), Arc::clone(registration)))
                .collect();
        }
        let Some(path) = event else {
            return Vec::new();
        };
        let mut candidates = Vec::new();
        // A path can itself be a watched root and also the parent of
        // other watched roots. Both must be checked.
        if let Some(parent) = path.parent()
            && let Some(registration) = self.by_parent.get(parent).and_then(|roots| roots.get(path))
        {
            candidates.push((path.to_path_buf(), Arc::clone(registration)));
        }
        if let Some(children) = self.by_parent.get(path) {
            for (root, registration) in children {
                #[cfg(test)]
                self.candidates_examined
                    .set(self.candidates_examined.get() + 1);
                candidates.push((root.clone(), Arc::clone(registration)));
            }
        }
        candidates
    }
}

/// Watches registered canonical workspace roots for deletion and invokes a
/// callback whenever a watched root disappears from disk.
pub(super) struct RootWatcher {
    // Take `backend` before checking the host registry or locking `watched`.
    // The notify callback takes neither lock (`DiskSender::send` is
    // non-blocking), so backend registration calls cannot deadlock with it.
    backend: Arc<Mutex<Option<NativeWatcher>>>,
    watched: Arc<Mutex<WatchedRoots>>,
    stopped: Arc<AtomicBool>,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl RootWatcher {
    /// Start watching roots and call `on_removed` whenever a watched root no
    /// longer exists on disk. `on_removed` returns `true` when teardown
    /// completed and the root should be unwatched, or `false` when teardown
    /// was deferred (for example because a call still holds the session lock).
    pub(super) fn new(
        on_removed: impl Fn(&Path, &Arc<Registration>) -> bool + Send + Sync + 'static,
    ) -> Self {
        let (sender, receiver) = vlie_vfs::disk_channel(ROOT_WATCH_CAPACITY);
        // Filter on the receiver thread so the notify callback never acquires
        // any mutex that `watch` or `unwatch` holds while talking to the
        // notify backend.
        let watcher = NativeWatcher::forwarding(sender, |_| true)
            .inspect_err(|error| tracing::warn!(%error, "workspace root watcher unavailable; roots are checked during reclamation"))
            .ok();
        let backend = Arc::new(Mutex::new(watcher));
        let watched = Arc::new(Mutex::new(WatchedRoots::default()));

        let stopped = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&stopped);
        let watched_for_thread = Arc::clone(&watched);
        let backend_for_thread = Arc::clone(&backend);
        let thread = std::thread::Builder::new()
            .name("vlie-root-watch".to_owned())
            .spawn(move || {
                let mut last_dropped = 0u64;
                while !stop_flag.load(Ordering::Acquire) {
                    let event = match receiver.recv_event_timeout(POLL_INTERVAL) {
                        Ok(event) => Some(event),
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => None,
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                    };
                    if stop_flag.load(Ordering::Acquire) {
                        break;
                    }
                    let dropped = receiver.dropped();
                    let lost_events = dropped != last_dropped;
                    last_dropped = dropped;
                    let candidates = watched_for_thread.lock().candidates(
                        event.as_ref().map(|event| event.path.as_path()),
                        lost_events,
                    );
                    for (root, registration) in candidates {
                        if !root.exists() && on_removed(&root, &registration) {
                            unwatch_locked(
                                &backend_for_thread,
                                &watched_for_thread,
                                &root,
                                &registration,
                            );
                        }
                    }
                }
            })
            .inspect_err(|error| {
                tracing::warn!(%error, "workspace root watcher thread unavailable; roots are checked during reclamation");
                *backend.lock() = None;
            })
            .ok();

        Self {
            backend,
            watched,
            stopped,
            thread: Mutex::new(thread),
        }
    }

    /// Begin watching a current `registration` for disappearance. Check
    /// `is_current` while serializing watcher changes, so an old slot cannot
    /// register after its replacement. The caller must release the host
    /// registry lock before calling this method.
    pub(super) fn watch(
        &self,
        root: &Path,
        registration: &Arc<Registration>,
        is_current: impl FnOnce() -> bool,
    ) {
        let parent = root.parent().unwrap_or(root);
        let mut backend = self.backend.lock();
        if !is_current() {
            return;
        }
        let should_watch = {
            let mut watched = self.watched.lock();
            if let Some(children) = watched.by_parent.get_mut(parent) {
                if let Some(current) = children.get_mut(root) {
                    *current = Arc::clone(registration);
                } else {
                    children.insert(root.to_path_buf(), Arc::clone(registration));
                }
                false
            } else {
                watched.by_parent.insert(
                    parent.to_path_buf(),
                    FxHashMap::from_iter([(root.to_path_buf(), Arc::clone(registration))]),
                );
                true
            }
        };
        if should_watch
            && let Some(watcher) = backend.as_mut()
            && let Err(error) = watcher.watch_children(parent)
        {
            tracing::debug!(path = %parent.display(), %error, "cannot watch workspace root parent");
        }
    }

    /// Stop watching the observed registration, unwatching its parent once
    /// no watched root shares it. A replacement registration stays watched.
    pub(super) fn unwatch(&self, root: &Path, registration: &Arc<Registration>) {
        unwatch_locked(&self.backend, &self.watched, root, registration);
    }

    #[cfg(test)]
    /// Whether this precise slot still has a watch.
    pub(super) fn watches(&self, root: &Path, registration: &Arc<Registration>) -> bool {
        self.watched
            .lock()
            .by_parent
            .get(root.parent().unwrap_or(root))
            .and_then(|children| children.get(root))
            .is_some_and(|current| Arc::ptr_eq(current, registration))
    }

    #[cfg(test)]
    fn tracked_counts(&self) -> (usize, usize) {
        let watched = self.watched.lock();
        (
            watched.by_parent.values().map(FxHashMap::len).sum(),
            watched.by_parent.len(),
        )
    }
}

fn unwatch_locked(
    backend: &Mutex<Option<NativeWatcher>>,
    watched: &Mutex<WatchedRoots>,
    root: &Path,
    registration: &Arc<Registration>,
) {
    let mut backend = backend.lock();
    let parent = root.parent().unwrap_or(root);
    let unwatch_parent = {
        let mut guard = watched.lock();
        let Some(children) = guard.by_parent.get_mut(parent) else {
            return;
        };
        if !children
            .get(root)
            .is_some_and(|current| Arc::ptr_eq(current, registration))
        {
            return;
        }
        children.remove(root);
        if children.is_empty() {
            guard.by_parent.remove(parent);
            true
        } else {
            false
        }
    };
    if unwatch_parent
        && let Some(watcher) = backend.as_mut()
        && let Err(error) = watcher.unwatch(parent)
    {
        tracing::debug!(path = %parent.display(), %error, "cannot unwatch workspace root parent");
    }
}

impl Drop for RootWatcher {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        // Drop the watcher first so its sender closes and wakes the thread.
        *self.backend.lock() = None;
        // Do not block inside Drop; the thread exits promptly on channel close.
        drop(self.thread.lock().take());
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::mpsc;

    use rustc_hash::FxHashSet;

    use super::*;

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
            let watched = watcher.watched.lock();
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
            assert_eq!(watched.candidates_examined.get(), 2);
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
        let watched = watcher.watched.lock();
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
            .recv_timeout(Duration::from_secs(5))
            .expect("watcher should report removed root without deadlocking");
        assert_eq!(removed, first);

        // Wait briefly for the receiver thread to finish `unwatch_locked`.
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while watcher.tracked_counts() != (0, 0) && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(watcher.tracked_counts(), (0, 0));

        stop_noise.store(true, Ordering::Relaxed);
        noise.join().unwrap();
    }
}
