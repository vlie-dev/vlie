// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Finite calls submitted to the language server's workspace write turn.

use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use std::time::Duration;

use parking_lot::Mutex;
use salsa::{Durability, Setter};
use vlie_salsa::{Db, ExtensionHost, VfsChange, VlieDatabase, apply_vfs_changes};
use vlie_vfs::{DiskRead, Vfs};

use crate::bridge::Client;
use crate::guard::Update;
use crate::server::ServerState;

mod actor;
mod commit;
pub use commit::{ApplyFailure, OpenBuffer};
mod gate;
pub(crate) mod overlays;
pub(crate) use actor::SessionRouter;
pub use actor::WorkspaceActor;
pub(crate) use gate::GateTurns;
pub use gate::{GateMark, GateWorkspace, TurnCause};

/// Lookup callback finding a warm sibling base snapshot in `partition` whose
/// root differs from `target_root`.
pub type SiblingLookup = dyn Fn(
        vlie_workspace::InternerPartition,
        &std::path::Path,
    ) -> Option<Arc<vlie_workspace::SiblingBase>>
    + Send
    + Sync;

/// Publication callback recording a folder's disk-only sibling base snapshot
/// and optional delta file count (or clearing on `None`).
pub type SiblingPublisher = dyn Fn(&std::path::Path, Option<(Arc<vlie_workspace::SiblingBase>, Option<usize>)>)
    + Send
    + Sync;

/// Daemon-provided content interner and sibling coordination hooks shared with
/// a hosted [`WorkspaceActor`].
#[derive(Clone)]
pub struct WorkspaceSharing {
    /// Daemon-wide content-addressed interner.
    pub interner: Arc<vlie_workspace::ContentInterner>,
    /// Tenant partition key for this session.
    pub tenant: vlie_workspace::TenantId,
    /// Find a warm sibling worktree in the same `(TenantId, RepoGroupId)`.
    pub find_sibling: Arc<SiblingLookup>,
    /// Publish or clear a workspace folder's disk-only base snapshot.
    pub publish_sibling: Arc<SiblingPublisher>,
}

type FolderChange = dyn Fn(&Arc<SessionEndpoint>, &[PathBuf], &[PathBuf]) -> Result<(), FoldersRefused>
    + Send
    + Sync;

/// Folders a connection may not take: with those it has, they are served by
/// more than one workspace writer, and one folder has one writer.
#[derive(Debug, thiserror::Error)]
#[error(
    "the daemon already analyzes these folders in separate sessions: {}; \
     close one of those editors, or open the folders in separate windows",
    .folders.iter().map(|folder| folder.display().to_string()).collect::<Vec<_>>().join(", ")
)]
pub struct FoldersRefused {
    /// The folders asked for.
    pub folders: Vec<PathBuf>,
}

/// A connection's published workspace roots and main-loop endpoint.
pub struct SessionEndpoint {
    roots: Mutex<Vec<PathBuf>>,
    client: Mutex<Option<Client>>,
    actor: Mutex<Option<Arc<WorkspaceActor>>>,
    folders_changed: Box<FolderChange>,
}

impl SessionEndpoint {
    /// Create an endpoint whose folder changes attach and detach canonical
    /// roots from the daemon's session map, which may refuse a change.
    pub fn new(
        folders_changed: impl Fn(&Arc<Self>, &[PathBuf], &[PathBuf]) -> Result<(), FoldersRefused>
        + Send
        + Sync
        + 'static,
    ) -> Arc<Self> {
        Arc::new(Self {
            roots: Mutex::default(),
            client: Mutex::default(),
            actor: Mutex::default(),
            folders_changed: Box::new(folders_changed),
        })
    }

    /// Attach the writer selected by the daemon's canonical root map.
    pub fn set_actor(&self, actor: Arc<WorkspaceActor>) {
        *self.actor.lock() = Some(actor);
    }

    /// The writer currently serving this editor connection.
    pub fn attached_actor(&self) -> Option<Arc<WorkspaceActor>> {
        self.actor.lock().clone()
    }

    /// The unsaved editor buffers known to this workspace
    /// ([`WorkspaceActor::unsaved_buffers`]).
    pub fn unsaved_buffers(&self) -> Vec<(PathBuf, Arc<str>)> {
        self.attached_actor()
            .map_or_else(Vec::new, |actor| actor.unsaved_buffers())
    }

    /// The paths of those buffers, for disk fallback.
    pub fn unsaved_paths(&self) -> Vec<PathBuf> {
        self.unsaved_buffers()
            .into_iter()
            .map(|(path, _)| path)
            .collect()
    }

    /// Register the endpoint on a newly created server.
    pub fn attach(self: &Arc<Self>, state: &mut ServerState) {
        state.session_endpoint = Some(self.clone());
        *self.client.lock() = Some(state.client().clone());
    }

    pub(crate) fn set_roots(self: &Arc<Self>, roots: &[PathBuf]) -> Result<(), FoldersRefused> {
        let mut next: Vec<_> = roots.iter().map(|root| Vfs::canonical_path(root)).collect();
        next.sort();
        next.dedup();
        let previous = self.roots.lock().clone();
        let added: Vec<_> = next
            .iter()
            .filter(|root| !previous.contains(root))
            .cloned()
            .collect();
        let removed: Vec<_> = previous
            .into_iter()
            .filter(|root| !next.contains(root))
            .collect();
        (self.folders_changed)(self, &added, &removed)?;
        *self.roots.lock() = next;
        Ok(())
    }

    pub(crate) fn detach(self: &Arc<Self>) {
        // A change that only removes folders joins no writers.
        if let Err(refused) = self.set_roots(&[]) {
            tracing::warn!("{refused}");
        }
        drop(self.client.lock().take());
    }

    /// Submit work to the editor's serialized workspace turn.
    ///
    /// The caller can stop waiting before its work starts. Once admitted,
    /// the work completes its restoration before the answer is delivered.
    ///
    /// # Errors
    /// Returns an error if the connection closes, the turn is cancelled, or
    /// the workspace has no usable semantic index.
    pub fn call<T: Send + 'static>(
        &self,
        root: PathBuf,
        cancellation: &Arc<vlie_salsa::CallCancellation>,
        work: impl FnOnce(&mut ServerState) -> T + Send + 'static,
    ) -> Result<T, SessionError> {
        self.submit(root, cancellation, work)?.wait(cancellation)
    }

    /// Submit a turn that lends this thread a value and lasts until
    /// `borrow` has used it. The turn calls [`Lender::lend`] at most once,
    /// and the workspace does nothing else until `borrow` returns or unwinds.
    /// Returns what the turn gave, and what `borrow` gave if it ran.
    ///
    /// # Errors
    /// As [`call`](Self::call).
    pub fn lend<L: Send + 'static, T: Send + 'static, R>(
        &self,
        root: PathBuf,
        cancellation: &Arc<vlie_salsa::CallCancellation>,
        turn: impl FnOnce(&mut ServerState, Lender<L>) -> T + Send + 'static,
        borrow: impl FnOnce(L) -> R,
    ) -> Result<(T, Option<R>), SessionError> {
        let (lent, loan) = mpsc::sync_channel(1);
        let (returned, on_return) = mpsc::sync_channel::<()>(1);
        let lender = Lender { lent, on_return };
        let pending = self.submit(root, cancellation, move |state| turn(state, lender))?;
        // The loan ends without a value when the turn does not lend one.
        let borrowed = loop {
            match loan.recv_timeout(Duration::from_millis(10)) {
                Ok(value) => break Some(borrow(value)),
                Err(mpsc::RecvTimeoutError::Disconnected) => break None,
                Err(mpsc::RecvTimeoutError::Timeout) if pending.abandoned(cancellation) => {
                    return Err(SessionError::Cancelled);
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        };
        // Ends the turn, which waits for this.
        drop(returned);
        Ok((pending.wait(cancellation)?, borrowed))
    }

    fn submit<T: Send + 'static>(
        &self,
        root: PathBuf,
        cancellation: &Arc<vlie_salsa::CallCancellation>,
        work: impl FnOnce(&mut ServerState) -> T + Send + 'static,
    ) -> Result<Pending<T>, SessionError> {
        let client = self.client.lock().clone().ok_or(SessionError::Closed)?;
        let (sender, receiver) = mpsc::sync_channel(1);
        let cancelled = cancellation.clone();
        let admitted = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let running = admitted.clone();
        let context = vlie_common::context::current();
        let turn = crate::executor::workspace_turn(&client, move |state| {
            running.store(true, std::sync::atomic::Ordering::Release);
            if cancelled.is_cancelled() {
                let _ = sender.send(Err(SessionError::Cancelled));
                return;
            }
            if !state
                .roots
                .iter()
                .any(|folder| Vfs::canonical_path(folder) == root)
            {
                let _ = sender.send(Err(SessionError::Closed));
                return;
            }
            if !state.command_index_ready() {
                let _ = sender.send(Err(SessionError::Unavailable));
                return;
            }
            let _entered = context.map(|context| context.enter());
            // A failing turn is either cancelled or recovered by reloading
            // the workspace before serving another call.
            let answer =
                match vlie_common::isolation::catch(std::panic::AssertUnwindSafe(|| work(state))) {
                    Ok(answer) => Ok(answer),
                    Err(panic) if crate::cancellation::is_cancellation(panic.as_ref()) => Err(SessionError::Cancelled),
                    Err(panic) => {
                        tracing::warn!(message = %crate::panic_message(panic.as_ref()), "workspace turn panicked");
                        // A failed mutation may have left project inputs incomplete.
                        // Reload from the authoritative disk and editor buffers.
                        state.reload();
                        Err(SessionError::Failed)
                    }
                };
            let _ = sender.send(answer);
        })
        .map_err(|_| SessionError::Closed)?;
        Ok(Pending {
            receiver,
            admitted,
            _turn: turn,
        })
    }
}

/// A turn that was submitted to the editor's workspace.
struct Pending<T> {
    receiver: mpsc::Receiver<Result<T, SessionError>>,
    admitted: Arc<std::sync::atomic::AtomicBool>,
    _turn: crate::executor::PendingTurn,
}

impl<T> Pending<T> {
    /// Whether the caller stops waiting for a turn that has not started.
    fn abandoned(&self, cancellation: &vlie_salsa::CallCancellation) -> bool {
        cancellation.is_cancelled() && !self.admitted.load(std::sync::atomic::Ordering::Acquire)
    }

    fn wait(self, cancellation: &vlie_salsa::CallCancellation) -> Result<T, SessionError> {
        loop {
            match self.receiver.recv_timeout(Duration::from_millis(10)) {
                Ok(answer) => return answer,
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err(SessionError::Closed),
                Err(mpsc::RecvTimeoutError::Timeout) if self.abandoned(cancellation) => {
                    return Err(SessionError::Cancelled);
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
    }
}

/// Lends a value from a workspace turn to the thread that submitted it
/// ([`SessionEndpoint::lend`]).
pub struct Lender<L> {
    lent: mpsc::SyncSender<L>,
    on_return: mpsc::Receiver<()>,
}

impl<L> Lender<L> {
    /// Hands `value` over and waits until the borrower is done with it.
    pub fn lend(self, value: L) {
        if self.lent.send(value).is_ok() {
            // An error says the borrower is gone, which ends the loan too.
            let _ = self.on_return.recv();
        }
    }
}

/// A finite workspace turn did not produce an answer.
#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    #[error("the editor workspace closed")]
    Closed,
    #[error("the workspace call was cancelled")]
    Cancelled,
    #[error("the editor workspace has no complete semantic index")]
    Unavailable,
    #[error("the command configuration or trust differs from the editor workspace")]
    Configuration,
    #[error("the editor workspace has other folders besides the command's")]
    OtherFolders,
    #[error("the analysis revision changed during the command")]
    RevisionChanged,
    #[error(
        "a script's semantic gate cancelled the command twice; run it again once the script ends"
    )]
    Gate,
    #[error(
        "a script's staged read cancelled the command twice; run it again once the script ends"
    )]
    StagedRead,
    #[error("the workspace writer is waiting for active snapshots")]
    Busy,
    #[error("the workspace index is being refreshed")]
    Refreshing,
    #[error("the workspace call failed internally")]
    Failed,
    #[error("could not read {path}: {error}")]
    Disk {
        path: PathBuf,
        #[source]
        error: std::io::Error,
    },
}

impl SessionError {
    /// What ended workspace analysis that unwound with `panic`, which is
    /// logged unless it is a cancellation.
    fn of_unwind(panic: &(dyn std::any::Any + Send)) -> Self {
        if crate::cancellation::is_cancellation(panic) {
            Self::Cancelled
        } else {
            tracing::warn!(message = %crate::panic_message(panic), "workspace analysis panicked");
            Self::Failed
        }
    }

    /// Whether the command should retry admission on the current revision.
    /// A gate or a staged read isn't among them, because a command starts
    /// again after one of those alone.
    pub fn can_retry(&self) -> bool {
        matches!(self, Self::Refreshing | Self::RevisionChanged)
    }

    /// Whether a finite call may safely use a command-only disk revision.
    pub fn can_fallback(&self) -> bool {
        matches!(
            self,
            Self::Closed | Self::Unavailable | Self::Configuration | Self::OtherFolders
        )
    }
}

/// An explicit choice of text for an analysis turn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextSource {
    /// Use the editor's overlays over current disk content.
    #[default]
    Overlay,
    /// Use disk content, including for files with editor overlays.
    Disk,
}

impl TextSource {
    /// The stable spelling in command output.
    pub fn name(self) -> &'static str {
        match self {
            Self::Overlay => "overlay",
            Self::Disk => "disk",
        }
    }
}

/// Whether a command shares the editor's database.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Isolation {
    /// Read a snapshot of it, whose warm answers the next edit cancels.
    Shared,
    /// Read a database of its own with the same inputs and no answers yet,
    /// which no edit cancels.
    Private,
}

/// A workspace analysis revision and the paths whose editor text differs.
pub struct WorkspaceView<'a> {
    /// A snapshot of the session's database.
    pub db: &'a VlieDatabase,
    /// The VFS's stable file identities.
    pub vfs: &'a Vfs,
    /// Paths that have unsaved text.
    pub unsaved: &'a [PathBuf],
    /// Whether this session contains only the requested workspace folder.
    pub single_root: bool,
    /// Workspace and classpath warnings from indexing.
    pub warnings: &'a [String],
}

/// The revision and owned file table handed to a finite command worker.
pub struct CommandSnapshot {
    /// A shared snapshot, or an independent revision for temporary disk/config inputs.
    pub db: VlieDatabase,
    /// File identities for the selected revision.
    pub vfs: Vfs,
    /// Source-root placement rules for the selected revision.
    pub layout: vlie_workspace::SourceLayout,
    /// Files whose editor text differs from disk.
    pub unsaved: Vec<PathBuf>,
    /// Connection-owned buffers and versions pinned with this revision.
    pub open_buffers: Vec<OpenBuffer>,
    /// Whether there is only one workspace folder.
    pub single_root: bool,
    /// Warnings recorded when installing the workspace.
    pub warnings: Vec<String>,
    /// Writer generation used to reject a changed revision between waves.
    pub revision: u64,
    /// How a private revision places its sources, which the command can
    /// write. `None` for a snapshot of the editor's own database.
    pub private: Option<vlie_workspace::SourceLayout>,
    /// Tells whether a semantic gate cancelled `db`.
    pub gate: GateMark,
}

/// Inputs captured by the writer for off-thread filesystem verification.
pub struct CommandRefresh {
    revision: u64,
    roots: Vec<PathBuf>,
    scan: vlie_vfs::ScanSnapshot,
    layout: vlie_workspace::SourceLayout,
    fingerprints: Vec<vlie_workspace::BootstrapFingerprint>,
}

/// Verified disk changes, tagged with the writer revision they were read from.
pub struct CommandRefreshResult {
    revision: u64,
    bootstrap_current: bool,
    events: Vec<vlie_vfs::RawFileEvent>,
    discovery: Option<vlie_workspace::Discovery>,
    unread: Vec<PathBuf>,
}

impl CommandRefresh {
    /// Verify source and bootstrap inputs without occupying the workspace writer.
    pub fn read(self) -> CommandRefreshResult {
        let bootstrap_current = self.layout.roots_match()
            && self
                .fingerprints
                .iter()
                .all(vlie_workspace::BootstrapFingerprint::is_current);
        let vlie_vfs::KnownFileScan { events, unread } =
            vlie_vfs::scan_known_files_with_errors(&self.scan);
        let discovery = if !events.is_empty() || self.layout.discovery_changed(&self.scan) {
            Some(
                if events.is_empty()
                    && let [root] = self.roots.as_slice()
                {
                    vlie_workspace::Discovery::from_snapshot(root, &self.scan)
                } else {
                    vlie_workspace::Discovery::of(&self.roots, &self.scan.reader)
                },
            )
        } else {
            None
        };
        CommandRefreshResult {
            revision: self.revision,
            bootstrap_current,
            events,
            discovery,
            unread,
        }
    }
}

impl ServerState {
    fn command_index_ready(&self) -> bool {
        self.workspace.rebuilds.is_ready()
            && self.workspace.db.availability() == vlie_salsa::AvailabilityLevel::FullSemantic
    }

    /// Accept a command that can't tell its folder's files from those of the
    /// editor's other folders.
    ///
    /// # Errors
    /// Returns [`SessionError::OtherFolders`] when there are others.
    pub fn require_single_folder(&self) -> Result<(), SessionError> {
        if self.roots.len() == 1 {
            Ok(())
        } else {
            Err(SessionError::OtherFolders)
        }
    }

    /// Whether background work reads a snapshot of the database or has yet to
    /// write to it: indexing, a build sync, or a usage collection that runs or
    /// waits for edits to pause. Such a write is a new revision, which ends a
    /// staging run on the one before.
    pub fn has_background_work(&self) -> bool {
        crate::idle::busy(self) || self.workspace.usages.is_pending()
    }

    /// Capture the inputs for a command's filesystem verification.
    pub fn prepare_command_refresh(&self) -> CommandRefresh {
        CommandRefresh {
            revision: self.workspace.db_mutations,
            roots: self.roots.clone(),
            scan: self.workspace.vfs.snapshot_for_scanner(),
            layout: self.workspace.layout.clone(),
            fingerprints: self.workspace.fingerprints.clone(),
        }
    }

    /// Apply a verified filesystem refresh.
    /// # Errors
    /// The caller must retry if the revision changed or bootstrap was stale.
    /// Returns a disk error if the refresh could not read a source or directory.
    pub fn apply_command_refresh(
        &mut self,
        result: CommandRefreshResult,
    ) -> Result<(), SessionError> {
        if self.workspace.db_mutations != result.revision {
            return Err(SessionError::RevisionChanged);
        }
        if !result.bootstrap_current {
            self.reload();
            return Err(SessionError::Refreshing);
        }
        let mut unread = result.unread;
        unread.extend(crate::disk_sync::refresh_for_command(
            self,
            &result.events,
            result.discovery,
        ));
        let first = unread.first().cloned();
        self.workspace.layout.record_unread(unread);
        if let Some(path) = first {
            return Err(SessionError::Disk {
                path,
                error: std::io::Error::other("could not establish workspace source contents"),
            });
        }
        Ok(())
    }

    /// Prepare a command snapshot and release the main loop before analysis.
    /// Disk text and a severity floor need inputs of their own, so either
    /// makes the snapshot private.
    ///
    /// # Errors
    /// Returns an error when the selected revision cannot be prepared.
    pub fn command_snapshot(
        &mut self,
        source: TextSource,
        floor: Option<vlie_common::Severity>,
        isolation: Isolation,
    ) -> Result<CommandSnapshot, SessionError> {
        crate::idle::command_activity(self);
        let private =
            isolation == Isolation::Private || source == TextSource::Disk || floor.is_some();
        let layout = private.then(|| self.workspace.layout.clone());
        // Selecting the text can change the revision, so both are read again
        // once it stands.
        let mut snapshot = self.with_workspace(source, floor, |view| {
            let db = if private {
                view.db.rebuild_into(VlieDatabase::new())
            } else {
                view.db.clone()
            };
            CommandSnapshot {
                db,
                vfs: view.vfs.clone(),
                layout: vlie_workspace::SourceLayout::default(),
                unsaved: view.unsaved.to_vec(),
                open_buffers: Vec::new(),
                single_root: view.single_root,
                warnings: view.warnings.to_vec(),
                revision: 0,
                private: layout,
                gate: GateMark::default(),
            }
        })?;
        snapshot.layout = self.workspace.layout.clone();
        snapshot.revision = self.workspace.db_mutations;
        snapshot.gate = self.workspace.gates.mark();
        snapshot.open_buffers = self.workspace.commit_buffers();
        Ok(snapshot)
    }

    /// Reclaim a finished wave and take the next snapshot of the same revision,
    /// with the mark that says whether a gate cancelled it. The caller drops
    /// its preceding snapshot before submitting this turn.
    ///
    /// # Errors
    /// Returns an error if another writer changed the revision or a snapshot
    /// still holds it. The caller waits off the main loop in the latter case.
    pub fn command_wave(
        &mut self,
        revision: u64,
    ) -> Result<(VlieDatabase, GateMark), SessionError> {
        if self.workspace.db_mutations != revision {
            return Err(SessionError::RevisionChanged);
        }
        if self.workspace.db.outstanding_snapshots() != 0 {
            return Err(SessionError::Busy);
        }
        // With no snapshot live, the sweep cancels nothing, and it changes no
        // input. So it is no write of the revision, and work that waits on a
        // disk or a store between two snapshots goes on after it.
        self.workspace.db.gc_sweep();
        vlie_common::memory::purge();
        crate::idle::command_activity(self);
        Ok((self.workspace.db.clone(), self.workspace.gates.mark()))
    }

    /// Verify that the command and editor have the same project settings and
    /// extension trust decision before they share an analysis revision. `root`
    /// is the folder as the command names it, which `config` was loaded by.
    ///
    /// # Errors
    /// Returns an error if the root, configuration or trust cannot be shared.
    pub fn validate_command_config(
        &mut self,
        root: &std::path::Path,
        config: &vlie_project::Config,
    ) -> Result<vlie_workspace::ExtensionReport, SessionError> {
        if self.reload_project_configs(|_| true) {
            crate::watch::refresh_config_watch(self);
            crate::delivery::configuration_changed(self);
        }
        let canonical = Vfs::canonical_path(root);
        let folder = self
            .roots
            .iter()
            .find(|folder| Vfs::canonical_path(folder) == canonical)
            .ok_or(SessionError::Closed)?;
        // The command follows the user's list, whatever policy the editor set.
        let trusted =
            vlie_project::is_workspace_trusted_in(&canonical, self.trust_config_dir().as_deref());
        // The editor and the command may name the folder by different paths.
        let of_folder = self
            .workspace
            .project_configs
            .iter()
            .find(|(path, _)| Vfs::canonical_path(path) == canonical)
            .map(|(path, config)| vlie_workspace::ProjectSettings::new(config, path));
        if of_folder != Some(vlie_workspace::ProjectSettings::new(config, root))
            || !self
                .project_config()
                .is_some_and(|installed| vlie_workspace::same_settings(installed, config))
            || self.is_folder_trusted(folder) != trusted
        {
            return Err(SessionError::Configuration);
        }
        // Like a warm command-only call, reread the permitted manifests and
        // entry scripts. Avoid a mutation when the structural identities match.
        let collected = vlie_workspace::collect_extensions(&canonical, trusted.into());
        let active = self.workspace.db.active_extensions().clone();
        if active.extensions.as_ref() != collected.host.extensions() {
            if self
                .roots
                .first()
                .is_none_or(|first| Vfs::canonical_path(first) != canonical)
            {
                return Err(SessionError::Configuration);
            }
            self.internal_change();
            self.before_db_mutation(Update::Configuration);
            self.workspace.db.set_extension_host(
                Arc::new(collected.host),
                active.enable,
                active.disable,
            );
            crate::delivery::configuration_changed(self);
        }
        crate::watch::reload_extension_config(self);
        Ok(vlie_workspace::ExtensionReport {
            refused: collected.refused,
            skipped: collected.skipped,
        })
    }

    /// Read the chosen revision on the main loop, restoring the editor's
    /// inputs before another message can take a snapshot.
    ///
    /// # Errors
    /// Returns an error when disk text is inaccessible or analysis unwinds.
    pub fn with_workspace<T>(
        &mut self,
        source: TextSource,
        min_severity: Option<vlie_common::Severity>,
        work: impl FnOnce(WorkspaceView<'_>) -> T,
    ) -> Result<T, SessionError> {
        let mut unsaved = Vec::new();
        let mut restore = Vec::new();
        let mut disk = Vec::new();
        let mut missing = rustc_hash::FxHashSet::default();
        let open: Vec<_> = self.workspace.vfs.overlay_files().collect();
        for file in open {
            let path = self.workspace.vfs.file_path(file).to_path_buf();
            let Some(input) = self.workspace.db.lookup_file(file) else {
                continue;
            };
            let saved = self.workspace.vfs.disk_reader().read(&path);
            let (content, undecodable, exists) = match saved {
                Ok(DiskRead::Loaded {
                    content,
                    undecodable,
                    ..
                }) => (content, undecodable, true),
                Ok(DiskRead::TooLarge) => (Arc::from(""), None, true),
                Err(error)
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                    ) =>
                {
                    (Arc::from(""), None, false)
                }
                Err(error) => {
                    if source == TextSource::Disk {
                        return Err(SessionError::Disk { path, error });
                    }
                    unsaved.push(path);
                    continue;
                }
            };
            // Disk might now match the previously selected editor's buffer
            // while another connection still has unsaved text. Select against
            // the actual saved content before naming the analyzed revision.
            let disk_hash = if exists && undecodable.is_none() {
                vlie_common::ContentHash::of(&content)
            } else {
                vlie_common::ContentHash::UNKNOWN
            };
            if let Some(selected) = self.workspace.overlays.selected(&path, disk_hash)
                && input.content(&self.workspace.db) != &selected
            {
                self.internal_change();
                self.workspace.vfs.set_overlay(file, selected.clone());
                self.set_text(file, &selected, Durability::LOW);
                crate::delivery::files_changed(self);
                crate::usages::collect(self);
            }
            if exists && input.content(&self.workspace.db) == &content && undecodable.is_none() {
                continue;
            }
            unsaved.push(path);
            if source == TextSource::Disk {
                for id in self.workspace.vfs.ids_of(file) {
                    let Some(input) = self.workspace.db.lookup_file(id) else {
                        continue;
                    };
                    restore.push(VfsChange::modify(
                        id,
                        input.content(&self.workspace.db).clone(),
                        Durability::LOW,
                    ));
                    disk.push(
                        VfsChange::modify(id, content.clone(), Durability::LOW)
                            .decoded_from_disk(undecodable.clone()),
                    );
                    if !exists {
                        missing.insert(id);
                    }
                }
            }
        }
        let floors: Vec<_> = min_severity.map_or_else(Vec::new, |floor| {
            self.workspace
                .db
                .diagnostics_configs()
                .iter()
                .filter_map(|(_, config)| {
                    let previous = config.min_severity(&self.workspace.db);
                    (previous != Some(floor)).then_some((*config, previous, floor))
                })
                .collect()
        });
        let workspace = self.workspace.db.workspace();
        let files = workspace.map(|workspace| workspace.files(&self.workspace.db).clone());
        if !disk.is_empty() || !floors.is_empty() {
            self.internal_change();
            self.before_db_mutation(Update::Document);
            apply_vfs_changes(&mut self.workspace.db, &disk);
            for &(config, _, floor) in &floors {
                config
                    .set_min_severity(&mut self.workspace.db)
                    .to(Some(floor));
            }
            if let (Some(workspace), Some(files)) = (workspace, &files)
                && !missing.is_empty()
            {
                workspace.set_files(&mut self.workspace.db).to(files
                    .iter()
                    .copied()
                    .filter(|id| !missing.contains(id))
                    .collect());
            }
        }
        // The work only reads a snapshot. The owner is restored below before
        // a cancellation or panic is reported, and no captured result is read.
        // A command cannot poison the owner handle by registering its stop token.
        let result = vlie_common::isolation::catch(std::panic::AssertUnwindSafe(|| {
            let snapshot = self.workspace.db.clone();
            work(WorkspaceView {
                db: &snapshot,
                vfs: &self.workspace.vfs,
                unsaved: &unsaved,
                single_root: self.roots.len() == 1,
                warnings: &self.workspace.workspace_warnings,
            })
        }));
        if !restore.is_empty() || !floors.is_empty() {
            self.before_db_mutation(Update::Document);
            apply_vfs_changes(&mut self.workspace.db, &restore);
            for (config, previous, _) in floors {
                config.set_min_severity(&mut self.workspace.db).to(previous);
            }
            if let (Some(workspace), Some(files)) = (workspace, files)
                && !missing.is_empty()
            {
                workspace.set_files(&mut self.workspace.db).to(files);
            }
        }
        result.map_err(|panic| SessionError::of_unwind(panic.as_ref()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    mod refresh;

    /// A cancelled first scan can install a platform after the index failed.
    /// Full semantic availability alone must never admit a clean empty check.
    #[test]
    fn failed_index_refuses_commands_even_at_full_semantic() {
        let mut state = ServerState::for_test();
        state
            .workspace
            .db
            .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
        assert!(state.command_index_ready());
        crate::executor::indexing_failed(
            &mut state,
            async_lsp::ErrorCode::REQUEST_CANCELLED,
            "cancelled".into(),
        );
        assert!(!state.command_index_ready());
    }

    /// A command and an editor that both follow the user's trust list agree
    /// on a folder, trusted or not. A policy the editor sets in its place can
    /// differ, and then nothing is shared.
    #[tokio::test]
    async fn a_command_shares_a_folder_the_users_list_decides() {
        let workspace = tempfile::tempdir().unwrap();
        let root = workspace.path().canonicalize().unwrap();
        std::fs::write(root.join(".vlie.toml"), "[lint]\n").unwrap();
        let config = vlie_project::load_from(&root).unwrap();
        // No directory is set, as in a server an editor starts.
        let mut state = ServerState::for_test();
        state.roots = vec![root.clone()];
        assert!(state.validate_command_config(&root, &config).is_ok());
        vlie_project::trust_workspace(&root).unwrap();
        assert!(state.is_folder_trusted(&root));
        assert!(state.validate_command_config(&root, &config).is_ok());
        state.client_trust = vlie_project::TrustPolicy::ClientUntrusted;
        assert!(matches!(
            state.validate_command_config(&root, &config),
            Err(SessionError::Configuration)
        ));
        vlie_project::revoke_workspace(&root).unwrap();
    }

    /// REQ-3988: a usage collection holds no snapshot while it waits on a
    /// store. A command that reclaims memos then must not outdate it, because
    /// no change follows that would start another.
    #[tokio::test]
    async fn a_command_wave_keeps_the_revision_background_work_is_of() {
        let mut state = ServerState::for_test();
        let revision = state.workspace.db_mutations;
        let background = crate::executor::SnapshotVersion::current(&state);
        let (snapshot, _) = state.command_wave(revision).unwrap();
        assert_eq!(state.workspace.db_mutations, revision);
        assert_eq!(
            crate::executor::SnapshotVersion::current(&state),
            background
        );
        // A live snapshot still holds the next wave up.
        assert!(matches!(
            state.command_wave(revision),
            Err(SessionError::Busy)
        ));
        drop(snapshot);
        assert!(state.command_wave(revision).is_ok());
    }

    /// If one editor saves its text while another still differs, the command
    /// uses the remaining divergent buffer and labels both text selections.
    #[tokio::test]
    async fn a_saved_buffer_does_not_hide_another_editors_unsaved_text() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("A.java");
        std::fs::write(&path, "class A {}").unwrap();
        let mut state = ServerState::for_test();
        state.roots.push(root.path().to_path_buf());
        let report = vlie_workspace::bootstrap_workspace(
            &mut state.workspace.db,
            &mut state.workspace.vfs,
            root.path(),
        );
        state.workspace.layout = report.layout;
        let file = state.workspace.vfs.lookup(&path).unwrap();
        let canonical = Vfs::canonical_path(&path);
        let first = Arc::<str>::from("class A {");
        let second = Arc::<str>::from("class A { int n; }");
        state.workspace.overlays.set(
            1,
            canonical.clone(),
            first.clone(),
            overlays::Document {
                uri: crate::uri::from_path(&path),
                version: 1,
                encoding: Default::default(),
            },
        );
        state.workspace.overlays.set(
            2,
            canonical.clone(),
            second.clone(),
            overlays::Document {
                uri: crate::uri::from_path(&path),
                version: 1,
                encoding: Default::default(),
            },
        );
        state.workspace.vfs.set_overlay(file, second.clone());
        apply_vfs_changes(
            &mut state.workspace.db,
            &[VfsChange::modify(file, second.clone(), Durability::LOW)],
        );
        std::fs::write(&path, second.as_bytes()).unwrap();
        for (source, expected) in [(TextSource::Overlay, &first), (TextSource::Disk, &second)] {
            state
                .with_workspace(source, None, |view| {
                    assert_eq!(view.unsaved, std::slice::from_ref(&canonical));
                    assert_eq!(
                        view.db.lookup_file(file).unwrap().content(view.db),
                        expected
                    );
                })
                .unwrap();
        }
        assert_eq!(state.workspace.vfs.content(file), first);
    }

    /// REQ-0767: disk turns preserve the overlay even when a command unwinds.
    #[tokio::test]
    async fn disk_turn_restores_unsaved_inputs_after_failure() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("A.java");
        let saved = "class A {}";
        let buffer = "class A {";
        std::fs::write(&path, saved).unwrap();
        let mut state = ServerState::for_test();
        state.roots.push(root.path().to_path_buf());
        let report = vlie_workspace::bootstrap_workspace(
            &mut state.workspace.db,
            &mut state.workspace.vfs,
            root.path(),
        );
        state.workspace.layout = report.layout;
        let file = state.workspace.vfs.lookup(&path).unwrap();
        state.workspace.vfs.set_overlay(file, buffer);
        apply_vfs_changes(
            &mut state.workspace.db,
            &[VfsChange::modify(file, Arc::from(buffer), Durability::LOW)],
        );
        let result: Result<(), SessionError> =
            state.with_workspace(TextSource::Disk, None, |view| {
                assert_eq!(view.unsaved, &[Vfs::canonical_path(&path)]);
                assert_eq!(
                    view.db.lookup_file(file).unwrap().content(view.db).as_ref(),
                    saved
                );
                panic!("command analysis failed");
            });
        assert!(matches!(result, Err(SessionError::Failed)));
        assert!(state.workspace.vfs.has_overlay(file));
        assert_eq!(
            state
                .workspace
                .db
                .lookup_file(file)
                .unwrap()
                .content(&state.workspace.db)
                .as_ref(),
            buffer
        );
        state
            .with_workspace(TextSource::Overlay, None, |view| {
                assert_eq!(
                    view.db.lookup_file(file).unwrap().content(view.db).as_ref(),
                    buffer
                );
            })
            .unwrap();
    }

    /// REQ-1031: `command_snapshot` with `TextSource::Disk` or a severity floor
    /// must rebuild into an isolated database so the post-closure restore write
    /// and subsequent main-loop writes never hold a live clone on the writer's
    /// own thread.
    #[tokio::test]
    async fn command_snapshot_with_disk_or_floor_isolates_db_across_restore_write() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("A.java");
        let saved = "class A {}";
        let buffer = "class A { int x; }";
        std::fs::write(&path, saved).unwrap();
        let mut state = ServerState::for_test();
        state.roots.push(root.path().to_path_buf());
        let report = vlie_workspace::bootstrap_workspace(
            &mut state.workspace.db,
            &mut state.workspace.vfs,
            root.path(),
        );
        state.workspace.layout = report.layout;
        let file = state.workspace.vfs.lookup(&path).unwrap();
        state.workspace.vfs.set_overlay(file, buffer);
        apply_vfs_changes(
            &mut state.workspace.db,
            &[VfsChange::modify(file, Arc::from(buffer), Durability::LOW)],
        );

        let snapshot = state
            .command_snapshot(
                TextSource::Disk,
                Some(vlie_common::Severity::Error),
                Isolation::Shared,
            )
            .expect("isolated snapshot completes restore write without deadlocking");
        assert_eq!(
            state.workspace.db.outstanding_snapshots(),
            0,
            "returned disk/floor snapshot must not share Salsa storage with the writer db"
        );
        assert_eq!(
            snapshot
                .db
                .lookup_file(file)
                .unwrap()
                .content(&snapshot.db)
                .as_ref(),
            saved
        );
        // Subsequent main-loop write succeeds even while `snapshot` is held on the same thread.
        state.before_db_mutation(Update::Document);
        apply_vfs_changes(
            &mut state.workspace.db,
            &[VfsChange::modify(
                file,
                Arc::from("class A { int y; }"),
                Durability::LOW,
            )],
        );
        drop(snapshot);
    }
}
