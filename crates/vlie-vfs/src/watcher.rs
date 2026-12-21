// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Native file watcher using notify-rs. Sends raw events to the disk channel.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use notify::{ErrorKind, EventKind, PollWatcher, RecommendedWatcher, RecursiveMode, Watcher};
use parking_lot::Mutex;
use tracing::warn;

use crate::channel::DiskSender;
use crate::exclusion::ExclusionSet;
use crate::types::{ChangeKind, RawFileEvent};

/// How often the polling fallback looks at the disk.
const POLL_INTERVAL: Duration = Duration::from_secs(2);

/// What the watcher does with each event notify sends it.
type Handler = Arc<dyn Fn(notify::Result<notify::Event>) + Send + Sync>;

/// Actor that watches source roots for file system changes.
///
/// Runs the notify-rs watcher on the calling thread's context (notify manages
/// its own background thread internally). Events are forwarded to the bounded
/// disk channel through a [`DiskSender`]; if the channel is full, events are
/// dropped and counted, and the background scanner catches them on its next
/// pass.
///
/// It uses the platform's watcher, and polls instead when that watcher can't
/// start or runs out of watches, as inotify does past its limit (SPC-0140).
/// When notify reports an error, events may be lost, so the watcher sends a
/// `Created` event for each watched root, which a receiver takes as a walk of
/// everything under it.
pub struct NativeWatcher {
    backend: Box<dyn Watcher + Send>,
    handler: Handler,
    /// The roots watched, which the polling fallback watches again.
    watched: Arc<Mutex<Vec<PathBuf>>>,
    polling: bool,
}

impl NativeWatcher {
    /// Create a new watcher. Events are filtered by `exclusions` and forwarded
    /// to `tx`. The `tx` is a bounded sender — events are dropped on backpressure.
    pub fn new(tx: DiskSender, exclusions: Arc<ExclusionSet>) -> notify::Result<Self> {
        Self::forwarding(tx, move |path| !exclusions.is_excluded(path))
    }

    /// Create a new watcher that forwards to `tx` the events of each path
    /// `keep` accepts, for a receiver that needs other paths than the
    /// exclusion set leaves, such as the language server's build files.
    pub fn forwarding(
        tx: DiskSender,
        keep: impl Fn(&Path) -> bool + Send + Sync + 'static,
    ) -> notify::Result<Self> {
        let watched: Arc<Mutex<Vec<PathBuf>>> = Arc::default();
        let roots = watched.clone();
        let handler: Handler = Arc::new(move |result: notify::Result<notify::Event>| {
            let Ok(event) = result else {
                for path in roots.lock().clone() {
                    tx.send(RawFileEvent {
                        path,
                        kind: ChangeKind::Created,
                    });
                }
                return;
            };
            let kind = match event.kind {
                EventKind::Create(_) => ChangeKind::Created,
                EventKind::Modify(_) => ChangeKind::Modified,
                EventKind::Remove(_) => ChangeKind::Deleted,
                _ => return,
            };
            for path in event.paths {
                if keep(&path) {
                    // Never blocks the watcher callback thread; a full channel
                    // counts the drop.
                    tx.send(RawFileEvent { path, kind });
                }
            }
        });
        let (backend, polling) = match native(&handler) {
            Ok(backend) => (backend, false),
            Err(e) => {
                warn!("the file watcher polls, because the platform's didn't start: {e}");
                (polling_backend(&handler)?, true)
            }
        };
        Ok(Self {
            backend,
            handler,
            watched,
            polling,
        })
    }

    /// Start watching a directory tree recursively. When the platform's
    /// watcher runs out of watches, the watcher polls every tree it watches
    /// from then on.
    pub fn watch(&mut self, path: &Path) -> notify::Result<()> {
        match self.backend.watch(path, RecursiveMode::Recursive) {
            Err(e) if !self.polling && out_of_watches(&e) => {
                warn!("the file watcher polls, because it ran out of watches: {e}");
                let mut polling = polling_backend(&self.handler)?;
                let roots = self.watched.lock().clone();
                for root in &roots {
                    polling.watch(root, RecursiveMode::Recursive)?;
                }
                polling.watch(path, RecursiveMode::Recursive)?;
                self.backend = polling;
                self.polling = true;
            }
            result => result?,
        }
        self.watched.lock().push(path.to_path_buf());
        Ok(())
    }

    /// Stop watching a directory tree.
    pub fn unwatch(&mut self, path: &Path) -> notify::Result<()> {
        self.watched.lock().retain(|root| root != path);
        self.backend.unwatch(path)
    }

    /// Whether the watcher polls, the platform's watcher being unavailable.
    pub fn is_polling(&self) -> bool {
        self.polling
    }
}

fn native(handler: &Handler) -> notify::Result<Box<dyn Watcher + Send>> {
    let handler = handler.clone();
    let watcher = RecommendedWatcher::new(
        move |result: notify::Result<notify::Event>| handler(result),
        notify::Config::default(),
    )?;
    Ok(Box::new(watcher))
}

fn polling_backend(handler: &Handler) -> notify::Result<Box<dyn Watcher + Send>> {
    let handler = handler.clone();
    let watcher = PollWatcher::new(
        move |result: notify::Result<notify::Event>| handler(result),
        notify::Config::default().with_poll_interval(POLL_INTERVAL),
    )?;
    Ok(Box::new(watcher))
}

/// Whether `error` says the platform's watcher can watch nothing more, as
/// inotify says past `max_user_watches`.
fn out_of_watches(error: &notify::Error) -> bool {
    match &error.kind {
        ErrorKind::MaxFilesWatch => true,
        // ENOSPC, which inotify answers past its watch limit.
        ErrorKind::Io(io) => io.raw_os_error() == Some(28),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_running_out_of_watches_falls_back_to_polling() {
        assert!(out_of_watches(&notify::Error::new(
            ErrorKind::MaxFilesWatch
        )));
        assert!(out_of_watches(&notify::Error::io(
            std::io::Error::from_raw_os_error(28)
        )));
        assert!(!out_of_watches(&notify::Error::path_not_found()));
    }

    /// A watcher reports a change under a root it polls, and the error that
    /// may have lost events as a walk of every root.
    #[test]
    fn the_polling_watcher_reports_changes_and_an_error_as_a_walk() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, rx) = crate::channel::disk_channel(64);
        let next = || rx.recv_event_timeout(POLL_INTERVAL * 5).unwrap();
        let mut watcher = NativeWatcher::forwarding(tx, |_| true).unwrap();
        watcher.backend = polling_backend(&watcher.handler).unwrap();
        watcher.polling = true;
        watcher.watch(dir.path()).unwrap();
        std::fs::write(dir.path().join("A.java"), "class A {}").unwrap();
        let event = next();
        assert!(event.path.ends_with("A.java"), "{:?}", event.path);
        (watcher.handler)(Err(notify::Error::generic("lost events")));
        let walk = loop {
            let event = next();
            if event.path == dir.path() {
                break event;
            }
        };
        assert_eq!(walk.kind, ChangeKind::Created);
    }
}
