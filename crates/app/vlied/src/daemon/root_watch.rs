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
pub struct Registration;

#[derive(Default)]
pub struct WatchedRoots {
    by_parent: FxHashMap<PathBuf, FxHashMap<PathBuf, Arc<Registration>>>,
}

impl WatchedRoots {
    /// Insert or replace `registration` for `root`. Returns `true` when
    /// `root`'s parent directory was not previously watched.
    pub fn insert(&mut self, root: PathBuf, registration: Arc<Registration>) -> bool {
        let parent = root.parent().unwrap_or(&root);
        if let Some(children) = self.by_parent.get_mut(parent) {
            if let Some(current) = children.get_mut(&root) {
                *current = registration;
            } else {
                children.insert(root, registration);
            }
            false
        } else {
            let parent = parent.to_path_buf();
            self.by_parent
                .insert(parent, FxHashMap::from_iter([(root, registration)]));
            true
        }
    }

    /// Remove `registration` for `root` if it is still the active entry.
    /// Returns `Some(true)` if the parent directory has no remaining watched
    /// roots and was removed, `Some(false)` if the parent still has other
    /// watched roots, or `None` if `registration` was not active.
    pub fn remove(&mut self, root: &Path, registration: &Arc<Registration>) -> Option<bool> {
        let parent = root.parent().unwrap_or(root);
        let children = self.by_parent.get_mut(parent)?;
        if !children
            .get(root)
            .is_some_and(|current| Arc::ptr_eq(current, registration))
        {
            return None;
        }
        children.remove(root);
        if children.is_empty() {
            self.by_parent.remove(parent);
            Some(true)
        } else {
            Some(false)
        }
    }

    /// Number of watched roots across all parent directories.
    pub fn len(&self) -> usize {
        self.by_parent.values().map(FxHashMap::len).sum()
    }

    /// Whether no roots are currently watched.
    pub fn is_empty(&self) -> bool {
        self.by_parent.is_empty()
    }

    /// Number of distinct parent directories currently watched.
    pub fn parent_count(&self) -> usize {
        self.by_parent.len()
    }

    pub fn candidates(
        &self,
        event: Option<&Path>,
        lost_events: bool,
    ) -> Vec<(PathBuf, Arc<Registration>)> {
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
            #[cfg(feature = "test-utils")]
            tracing::trace!(
                target: "vlied::daemon::root_watch::candidate",
                root = %path.display(),
                "selected watched root candidate"
            );
            candidates.push((path.to_path_buf(), Arc::clone(registration)));
        }
        if let Some(children) = self.by_parent.get(path) {
            for (root, registration) in children {
                #[cfg(feature = "test-utils")]
                tracing::trace!(
                    target: "vlied::daemon::root_watch::candidate",
                    root = %root.display(),
                    "selected watched root candidate"
                );
                candidates.push((root.clone(), Arc::clone(registration)));
            }
        }
        candidates
    }
}

/// Watches registered canonical workspace roots for deletion and invokes a
/// callback whenever a watched root disappears from disk.
pub struct RootWatcher {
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
    pub fn new(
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
    pub fn watch(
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
        let should_watch = self
            .watched
            .lock()
            .insert(root.to_path_buf(), Arc::clone(registration));
        if should_watch
            && let Some(watcher) = backend.as_mut()
            && let Err(error) = watcher.watch_children(parent)
        {
            tracing::debug!(path = %parent.display(), %error, "cannot watch workspace root parent");
        }
    }

    /// Stop watching the observed registration, unwatching its parent once
    /// no watched root shares it. A replacement registration stays watched.
    pub fn unwatch(&self, root: &Path, registration: &Arc<Registration>) {
        unwatch_locked(&self.backend, &self.watched, root, registration);
    }

    /// Number of roots currently tracked by the watcher.
    #[cfg(feature = "test-utils")]
    pub fn watched_root_count(&self) -> usize {
        self.watched.lock().len()
    }

    /// Number of distinct parent directories currently watched.
    #[cfg(feature = "test-utils")]
    pub fn watched_parent_count(&self) -> usize {
        self.watched.lock().parent_count()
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
    let Some(unwatch_parent) = watched.lock().remove(root, registration) else {
        return;
    };
    if unwatch_parent
        && let Some(watcher) = backend.as_mut()
        && let Err(error) = watcher.unwatch(parent)
    {
        tracing::debug!(path = %parent.display(), %error, "cannot unwatch workspace root parent");
    }
    tracing::debug!(
        target: "vlied::daemon::root_watch",
        event = "unwatched",
        root = %root.display(),
        parent_unwatched = unwatch_parent,
        "stopped watching workspace root"
    );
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
