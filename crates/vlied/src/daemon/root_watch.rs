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
use rustc_hash::{FxHashMap, FxHashSet};
use vlie_vfs::NativeWatcher;

/// Capacity of the root-watcher event channel; root removal events are rare.
const ROOT_WATCH_CAPACITY: usize = 256;

/// Poll timeout for checking shutdown while waiting for watcher events.
const POLL_INTERVAL: Duration = Duration::from_millis(200);

#[derive(Default)]
struct WatchedRoots {
    roots: FxHashSet<PathBuf>,
    parent_refs: FxHashMap<PathBuf, usize>,
}

/// Watches registered canonical workspace roots for deletion and invokes a
/// callback whenever a watched root disappears from disk.
pub(super) struct RootWatcher {
    // Lock order: `backend` -> `watched`. The notify callback takes no locks
    // (`DiskSender::send` is non-blocking), so backend registration calls can
    // never deadlock with the notify thread.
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
    pub(super) fn new(on_removed: impl Fn(&Path) -> bool + Send + Sync + 'static) -> Self {
        let (sender, receiver) = vlie_vfs::disk_channel(ROOT_WATCH_CAPACITY);
        // Filter on the receiver thread so the notify callback never acquires
        // any mutex that `watch` or `unwatch` holds while talking to the
        // notify backend.
        let watcher = NativeWatcher::forwarding(sender, |_| true).ok();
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
                    let candidates: Vec<PathBuf> = {
                        let guard = watched_for_thread.lock();
                        if lost_events {
                            guard.roots.iter().cloned().collect()
                        } else if let Some(event) = &event
                            && guard.roots.contains(&event.path)
                        {
                            vec![event.path.clone()]
                        } else if let Some(event) = &event
                            && guard.parent_refs.contains_key(&event.path)
                        {
                            guard
                                .roots
                                .iter()
                                .filter(|root| root.parent() == Some(event.path.as_path()))
                                .cloned()
                                .collect()
                        } else {
                            Vec::new()
                        }
                    };
                    for root in candidates {
                        if !root.exists() && on_removed(&root) {
                            unwatch_locked(&backend_for_thread, &watched_for_thread, &root);
                        }
                    }
                }
            })
            .ok();

        Self {
            backend,
            watched,
            stopped,
            thread: Mutex::new(thread),
        }
    }

    /// Begin watching `root` for disappearance.
    pub(super) fn watch(&self, root: &Path) {
        let mut backend = self.backend.lock();
        let should_watch = {
            let mut watched = self.watched.lock();
            if !watched.roots.insert(root.to_path_buf()) {
                return;
            }
            let Some(parent) = root.parent().map(Path::to_path_buf) else {
                return;
            };
            let count = watched.parent_refs.entry(parent).or_insert(0);
            let first = *count == 0;
            *count += 1;
            first
        };
        if should_watch
            && let Some(watcher) = backend.as_mut()
            && let Err(error) = watcher.watch_file(root)
        {
            tracing::debug!(path = %root.display(), %error, "cannot watch workspace root parent");
        }
    }

    /// Stop watching `root`, unwatching its parent once no watched root shares it.
    pub(super) fn unwatch(&self, root: &Path) {
        unwatch_locked(&self.backend, &self.watched, root);
    }

    #[cfg(test)]
    fn tracked_counts(&self) -> (usize, usize) {
        let watched = self.watched.lock();
        (watched.roots.len(), watched.parent_refs.len())
    }
}

fn unwatch_locked(
    backend: &Mutex<Option<NativeWatcher>>,
    watched: &Mutex<WatchedRoots>,
    root: &Path,
) {
    let mut backend = backend.lock();
    let unwatch_parent = {
        let mut guard = watched.lock();
        if !guard.roots.remove(root) {
            return;
        }
        let Some(parent) = root.parent().map(Path::to_path_buf) else {
            return;
        };
        let mut remove_parent = false;
        if let Some(count) = guard.parent_refs.get_mut(&parent) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                remove_parent = true;
            }
        }
        if remove_parent {
            guard.parent_refs.remove(&parent);
            Some(parent)
        } else {
            None
        }
    };
    if let (Some(parent), Some(watcher)) = (unwatch_parent, backend.as_mut()) {
        drop(watcher.unwatch(&parent));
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

    use super::*;

    #[test]
    fn concurrent_parent_events_do_not_deadlock_watch_and_teardown_unwatches() {
        let tmp = tempfile::tempdir().unwrap();
        let parent = tmp.path().canonicalize().unwrap();
        let (tx, rx) = mpsc::channel();
        let watcher = RootWatcher::new(move |removed| {
            let _ = tx.send(removed.to_path_buf());
            true
        });

        let first = parent.join("ws-0");
        fs::create_dir(&first).unwrap();
        watcher.watch(&first);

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

        let mut dirs = vec![first.clone()];
        for idx in 1..32 {
            let dir = parent.join(format!("ws-{idx}"));
            fs::create_dir(&dir).unwrap();
            watcher.watch(&dir);
            dirs.push(dir);
        }
        for dir in dirs.iter().skip(1) {
            watcher.unwatch(dir);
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
