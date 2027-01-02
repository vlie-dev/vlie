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
pub const POLL_INTERVAL: Duration = Duration::from_secs(2);

/// What the watcher does with each event notify sends it.
pub type WatchHandler = Arc<dyn Fn(notify::Result<notify::Event>) + Send + Sync>;

/// The backend operations the watcher needs to maintain a set of registrations.
pub trait WatchBackend: Send {
    /// Register a path with the given recursion mode.
    ///
    /// # Errors
    ///
    /// Returns the backend's registration failure.
    fn watch(&mut self, path: &Path, mode: RecursiveMode) -> notify::Result<()>;

    /// Remove a path registration.
    ///
    /// # Errors
    ///
    /// Returns the backend's deregistration failure.
    fn unwatch(&mut self, path: &Path) -> notify::Result<()>;
}

impl<T: Watcher + Send> WatchBackend for T {
    fn watch(&mut self, path: &Path, mode: RecursiveMode) -> notify::Result<()> {
        Watcher::watch(self, path, mode)
    }

    fn unwatch(&mut self, path: &Path) -> notify::Result<()> {
        Watcher::unwatch(self, path)
    }
}

/// Creates a native or polling watch backend with an event callback.
pub trait WatchFactory: Send {
    /// Start a backend in the requested mode.
    ///
    /// # Errors
    ///
    /// Returns the platform's backend startup error.
    fn start(&self, handler: &WatchHandler, polling: bool)
    -> notify::Result<Box<dyn WatchBackend>>;
}

/// Native filesystem watch adapter using the platform's notify backend.
pub struct NotifyWatchFactory;

impl WatchFactory for NotifyWatchFactory {
    fn start(
        &self,
        handler: &WatchHandler,
        polling: bool,
    ) -> notify::Result<Box<dyn WatchBackend>> {
        if polling {
            polling_backend(handler)
        } else {
            native(handler)
        }
    }
}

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
    backend: Box<dyn WatchBackend>,
    handler: WatchHandler,
    factory: Box<dyn WatchFactory>,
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
        Self::with_factory(tx, keep, NotifyWatchFactory)
    }

    /// Create a new watcher that forwards to `tx` each event `(path, kind)`
    /// accepted by `keep`, allowing receivers to distinguish deletions of
    /// entries that are no longer on disk from creations and modifications.
    pub fn forwarding_with_kind(
        tx: DiskSender,
        keep: impl Fn(&Path, ChangeKind) -> bool + Send + Sync + 'static,
    ) -> notify::Result<Self> {
        Self::with_factory_and_kind(tx, keep, NotifyWatchFactory)
    }

    /// Create a forwarding watcher using a backend provider. Both startup
    /// fallback and registration-time fallback use the same provider.
    ///
    /// # Errors
    ///
    /// Returns the polling startup error when neither backend can start.
    pub fn with_factory(
        tx: DiskSender,
        keep: impl Fn(&Path) -> bool + Send + Sync + 'static,
        factory: impl WatchFactory + 'static,
    ) -> notify::Result<Self> {
        Self::with_factory_and_kind(tx, move |path, _| keep(path), factory)
    }

    /// Create a kind-aware forwarding watcher using a backend provider.
    /// Both startup fallback and registration-time fallback use the same provider.
    ///
    /// # Errors
    ///
    /// Returns the polling startup error when neither backend can start.
    pub fn with_factory_and_kind(
        tx: DiskSender,
        keep: impl Fn(&Path, ChangeKind) -> bool + Send + Sync + 'static,
        factory: impl WatchFactory + 'static,
    ) -> notify::Result<Self> {
        let watched: Arc<Mutex<Vec<Registration>>> = Arc::default();
        let roots = watched.clone();
        let handler: WatchHandler = Arc::new(move |result: notify::Result<notify::Event>| {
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
                if keep(&path, kind) {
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
        let (backend, polling) = match factory.start(&handler, false) {
            Ok(backend) => (backend, false),
            Err(e) => {
                warn!("the file watcher polls, because the platform's didn't start: {e}");
                (factory.start(&handler, true)?, true)
            }
        };
        Ok(Self {
            backend,
            handler,
            watched,
            polling,
            factory: Box::new(factory),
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
                let mut polling = self.factory.start(&self.handler, true)?;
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

fn native(handler: &WatchHandler) -> notify::Result<Box<dyn WatchBackend>> {
    let handler = handler.clone();
    let watcher = RecommendedWatcher::new(
        move |result: notify::Result<notify::Event>| handler(result),
        notify::Config::default(),
    )?;
    Ok(Box::new(watcher))
}

fn polling_backend(handler: &WatchHandler) -> notify::Result<Box<dyn WatchBackend>> {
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
