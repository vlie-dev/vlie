// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Native file watcher using notify-rs. Sends raw events to the disk channel.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use notify::event::{ModifyKind, RenameMode};
use notify::{ErrorKind, EventKind, PollWatcher, RecommendedWatcher, RecursiveMode, Watcher};
use parking_lot::Mutex;
use rustc_hash::FxHashSet;
use tracing::warn;

use crate::channel::DiskSender;
use crate::exclusion::ExclusionSet;
use crate::types::{ChangeKind, RawFileEvent};

/// How often the polling fallback looks at the disk.
const POLL_INTERVAL: Duration = Duration::from_secs(2);

/// What the watcher does with each event notify sends it.
type Handler = Arc<dyn Fn(notify::Result<notify::Event>) + Send + Sync>;

/// A backend registration and the path whose contents may need rereading
/// if the backend reports lost events.
#[derive(Clone)]
struct Registration {
    path: PathBuf,
    mode: RecursiveMode,
    recovery: PathBuf,
}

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
/// `Created` event for each watched root or file, which a receiver takes
/// as a walk of the root or a reread of the file.
pub struct NativeWatcher {
    backend: Box<dyn Watcher + Send>,
    handler: Handler,
    /// The registrations the polling fallback watches again.
    watched: Arc<Mutex<Vec<Registration>>>,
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
        let watched: Arc<Mutex<Vec<Registration>>> = Arc::default();
        let roots = watched.clone();
        let handler: Handler = Arc::new(move |result: notify::Result<notify::Event>| {
            let event = match result {
                Ok(event) if !event.need_rescan() => event,
                other => {
                    if let Err(error) = other {
                        warn!(%error, "file watcher lost events; rescanning registrations");
                    }
                    let registrations = roots.lock().clone();
                    for registration in registrations {
                        tx.send(RawFileEvent {
                            path: registration.recovery,
                            kind: ChangeKind::Created,
                        });
                    }
                    return;
                }
            };
            let emit = |path: PathBuf, kind: ChangeKind| {
                if keep(&path) {
                    // Never blocks the watcher callback thread; a full channel
                    // counts the drop.
                    tx.send(RawFileEvent { path, kind });
                }
            };
            let kind_from_presence = |path: &Path| {
                if path.exists() {
                    ChangeKind::Created
                } else {
                    ChangeKind::Deleted
                }
            };
            match event.kind {
                EventKind::Create(_) => {
                    for path in event.paths {
                        emit(path, ChangeKind::Created);
                    }
                }
                EventKind::Modify(ModifyKind::Name(mode)) => match mode {
                    RenameMode::From => {
                        for path in event.paths {
                            emit(path, ChangeKind::Deleted);
                        }
                    }
                    RenameMode::To => {
                        for path in event.paths {
                            emit(path, ChangeKind::Created);
                        }
                    }
                    RenameMode::Both => {
                        let mut paths = event.paths.into_iter();
                        match (paths.next(), paths.next()) {
                            (Some(from), Some(to)) => {
                                emit(from, ChangeKind::Deleted);
                                emit(to, ChangeKind::Created);
                                for extra in paths {
                                    let kind = kind_from_presence(&extra);
                                    emit(extra, kind);
                                }
                            }
                            (Some(path), None) => {
                                let kind = kind_from_presence(&path);
                                emit(path, kind);
                            }
                            (None, _) => {}
                        }
                    }
                    RenameMode::Any | RenameMode::Other => {
                        for path in event.paths {
                            let kind = kind_from_presence(&path);
                            emit(path, kind);
                        }
                    }
                },
                EventKind::Modify(_) => {
                    for path in event.paths {
                        emit(path, ChangeKind::Modified);
                    }
                }
                EventKind::Remove(_) => {
                    for path in event.paths {
                        emit(path, ChangeKind::Deleted);
                    }
                }
                _ => {}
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
        self.register(path, RecursiveMode::Recursive, path)
    }

    /// Watch immediate children of a directory. On lost events, report the
    /// directory itself so a receiver can check all of its children.
    ///
    /// # Errors
    /// Returns the backend error if registration fails.
    pub fn watch_children(&mut self, path: &Path) -> notify::Result<()> {
        self.register(path, RecursiveMode::NonRecursive, path)
    }

    /// Watch a file's parent non-recursively, so replacement or recreation of
    /// the file stays observable. The forwarding predicate selects the events
    /// the caller accepts. On lost events, report the file for rereading.
    ///
    /// # Errors
    /// Returns the backend error if registration fails or `file` has no parent.
    pub fn watch_file(&mut self, file: &Path) -> notify::Result<()> {
        let parent = file
            .parent()
            .ok_or_else(|| notify::Error::generic("file has no parent"))?;
        let parent = if parent.as_os_str().is_empty() {
            Path::new(".")
        } else {
            parent
        };
        self.register(parent, RecursiveMode::NonRecursive, file)
    }

    fn register(
        &mut self,
        path: &Path,
        mode: RecursiveMode,
        recovery: &Path,
    ) -> notify::Result<()> {
        let (existing_mode, already_registered_exact) = {
            let watched = self.watched.lock();
            let mut existing: Option<RecursiveMode> = None;
            let mut exact = false;
            for registration in watched.iter() {
                if registration.path == path {
                    if registration.mode == RecursiveMode::Recursive || existing.is_none() {
                        existing = Some(registration.mode);
                    }
                    if registration.recovery == recovery {
                        exact = true;
                    }
                }
            }
            (existing, exact)
        };

        // Never downgrade an existing recursive watch on the same path, and
        // avoid redundant backend registrations when the current mode already
        // covers the request.
        if let Some(current_mode) = existing_mode
            && (current_mode == RecursiveMode::Recursive || mode == RecursiveMode::NonRecursive)
        {
            if !already_registered_exact {
                self.watched.lock().push(Registration {
                    path: path.to_path_buf(),
                    mode: current_mode,
                    recovery: recovery.to_path_buf(),
                });
            }
            return Ok(());
        }

        match self.backend.watch(path, mode) {
            Err(e) if !self.polling && out_of_watches(&e) => {
                warn!("the file watcher polls, because it ran out of watches: {e}");
                let mut polling = polling_backend(&self.handler)?;
                let roots = self.watched.lock().clone();
                let mut rewatched: FxHashSet<&Path> = FxHashSet::default();
                let mut vanished: FxHashSet<&Path> = FxHashSet::default();
                for registration in &roots {
                    if !rewatched.insert(registration.path.as_path()) {
                        continue;
                    }
                    let watch_mode = if registration.path == path {
                        mode
                    } else {
                        registration.mode
                    };
                    if let Err(err) = polling.watch(&registration.path, watch_mode) {
                        if is_path_not_found(&err) {
                            vanished.insert(registration.path.as_path());
                        } else {
                            return Err(err);
                        }
                    }
                }
                if !rewatched.contains(path) {
                    polling.watch(path, mode)?;
                }
                if !vanished.is_empty() {
                    self.watched
                        .lock()
                        .retain(|registration| !vanished.contains(registration.path.as_path()));
                }
                self.backend = polling;
                self.polling = true;
            }
            result => result?,
        }
        let mut watched = self.watched.lock();
        if mode == RecursiveMode::Recursive {
            for registration in watched.iter_mut() {
                if registration.path == path {
                    registration.mode = RecursiveMode::Recursive;
                }
            }
        }
        if !already_registered_exact {
            watched.push(Registration {
                path: path.to_path_buf(),
                mode,
                recovery: recovery.to_path_buf(),
            });
        }
        Ok(())
    }

    /// Stop watching a directory tree.
    pub fn unwatch(&mut self, path: &Path) -> notify::Result<()> {
        let result = self.backend.unwatch(path);
        self.watched.lock().retain(|root| root.path != path);
        result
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

fn is_path_not_found(error: &notify::Error) -> bool {
    matches!(error.kind, ErrorKind::PathNotFound)
        || matches!(&error.kind, ErrorKind::Io(io) if io.kind() == std::io::ErrorKind::NotFound)
}

/// Whether `error` says the platform's watcher can watch nothing more, as
/// inotify says past `max_user_watches`.
fn out_of_watches(error: &notify::Error) -> bool {
    match &error.kind {
        ErrorKind::MaxFilesWatch => true,
        ErrorKind::Io(io) => {
            if io.kind() == std::io::ErrorKind::StorageFull {
                return true;
            }
            #[cfg(unix)]
            {
                // ENOSPC, which inotify answers past its watch limit.
                io.raw_os_error() == Some(28)
            }
            #[cfg(not(unix))]
            {
                false
            }
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn review_watcher_rescan_flag_recovers_registered_paths() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let (tx, rx) = crate::channel::disk_channel(64);
        let mut watcher = NativeWatcher::forwarding(tx, |_| true).unwrap();
        watcher.watch(&root).unwrap();
        (watcher.handler)(Ok(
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

        let (tx, rx) = crate::channel::disk_channel(64);
        let watcher = NativeWatcher::forwarding(tx, |_| true).unwrap();

        (watcher.handler)(Ok(notify::Event::new(EventKind::Modify(ModifyKind::Name(
            RenameMode::From,
        )))
        .add_path(old_dir.clone())));
        let from_ev = rx.try_recv_event().unwrap();
        assert_eq!(
            (from_ev.path.as_path(), from_ev.kind),
            (old_dir.as_path(), ChangeKind::Deleted)
        );

        (watcher.handler)(Ok(notify::Event::new(EventKind::Modify(ModifyKind::Name(
            RenameMode::To,
        )))
        .add_path(new_dir.clone())));
        let to_ev = rx.try_recv_event().unwrap();
        assert_eq!(
            (to_ev.path.as_path(), to_ev.kind),
            (new_dir.as_path(), ChangeKind::Created)
        );

        (watcher.handler)(Ok(notify::Event::new(EventKind::Modify(ModifyKind::Name(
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
        (watcher.handler)(Ok(notify::Event::new(EventKind::Modify(ModifyKind::Name(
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

        let (tx, _rx) = crate::channel::disk_channel(64);
        let mut watcher = NativeWatcher::forwarding(tx, |_| true).unwrap();

        // Duplicate recursive watches are deduplicated.
        watcher.watch(&root).unwrap();
        watcher.watch(&root).unwrap();
        assert_eq!(watcher.watched.lock().len(), 1);

        // Watching a file inside the recursive root keeps Recursive mode and
        // deduplicates repeats.
        watcher.watch_file(&config).unwrap();
        watcher.watch_file(&config).unwrap();
        {
            let watched = watcher.watched.lock();
            assert_eq!(watched.len(), 2);
            assert!(watched.iter().all(|r| r.mode == RecursiveMode::Recursive));
        }

        // Bare relative filenames watch `.` instead of failing on an empty parent.
        watcher.watch_file(Path::new(".vlie.toml")).unwrap();
        watcher.unwatch(Path::new(".")).unwrap();

        // Unwatching a deleted directory removes its registration even if the
        // backend reports an error.
        watcher.watch(&sub).unwrap();
        std::fs::remove_dir(&sub).unwrap();
        let _ = watcher.unwatch(&sub);
        assert!(watcher.watched.lock().iter().all(|r| r.path != sub));
    }

    #[test]
    fn a_children_watch_recovers_as_the_parent_directory() {
        let dir = tempfile::tempdir().unwrap();
        let parent = dir.path().canonicalize().unwrap();
        let (tx, rx) = crate::channel::disk_channel(64);
        let mut watcher = NativeWatcher::forwarding(tx, |_| true).unwrap();
        watcher.watch_children(&parent).unwrap();
        (watcher.handler)(Err(notify::Error::generic("lost events")));
        let event = rx.try_recv_event().unwrap();
        assert_eq!(event.path, parent);
        assert_eq!(event.kind, ChangeKind::Created);
        watcher.unwatch(&parent).unwrap();
        (watcher.handler)(Err(notify::Error::generic("lost events")));
        assert!(rx.try_recv_event().is_err());
    }

    /// The polling fallback retains a deleted file's parent and reports the
    /// file itself on loss of events, without asking for an ancestor rescan.
    #[test]
    fn a_watched_file_survives_recreation_and_recovers_as_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().canonicalize().unwrap().join(".vlie.toml");
        std::fs::write(&file, "[lint]\n").unwrap();
        let (tx, rx) = crate::channel::disk_channel(64);
        let watched_file = file.clone();
        let mut watcher = NativeWatcher::forwarding(tx, move |path| path == watched_file).unwrap();
        watcher.backend = polling_backend(&watcher.handler).unwrap();
        watcher.polling = true;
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
        (watcher.handler)(Err(notify::Error::generic("lost events")));
        let event = next();
        assert_eq!(event.path, file);
        assert_eq!(event.kind, ChangeKind::Created);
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
        // The new file also modifies the root, which a poll may report first.
        while !next().path.ends_with("A.java") {}
        (watcher.handler)(Err(notify::Error::generic("lost events")));
        loop {
            let event = next();
            if event.path == dir.path() && event.kind == ChangeKind::Created {
                break;
            }
        }
    }
}
