// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A workspace with a real database and real stores, and the main loop that
//! owns it. A run asks that loop each time it needs the database again or
//! must know whether its revision stands, so a test that changes the
//! workspace at a numbered ask places the change between two steps of the
//! run without a clock.

use std::ops::ControlFlow;
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use parking_lot::Mutex;
use rustc_hash::FxHashMap;
use salsa::{Cancelled, EventKind, Setter as _};
use tempfile::TempDir;
use vlie_core::{ContentHash, FileId, Language};
use vlie_ide_workspace_indexes::{content_indexes, workspace_indexes};
use vlie_item_tree::persist::StoreEntry;
use vlie_lsp_execution::{Lease, Resume, SnapshotAccess, SnapshotRequest, Snapshots};
use vlie_lsp_protocol::bridge::Client;
use vlie_lsp_scheduling::revisions::{Reruns, SnapshotVersion};
use vlie_lsp_scheduling::snapshots::SnapshotGuard;
use vlie_lsp_usage_collection::{Collector, IndexWrite, Permits, UsageCollected, UsageStore};
use vlie_salsa::{
    AvailabilityLevel, CallCancellation, Durability, VfsChange, VlieDatabase, Workspace as Members,
    apply_vfs_changes,
};
use vlie_store::Table;
use vlie_test_mocks::usages::{MockStoreHold, MockUsageStore, Serving};
use vlie_vfs::{FileLanguage, Vfs};
use vlie_workspace::ChangeSummary;

/// How long one step of a run may take before the test fails.
pub const PATIENCE: Duration = Duration::from_secs(30);

/// Every content table holds a value, and the usage table does too.
pub const ALL: Stored = Stored {
    content: 7,
    usage: true,
};
/// Every content table holds a value, and the usage table none.
pub const CONTENT: Stored = Stored {
    content: 7,
    usage: false,
};
/// No table holds a value.
pub const NOTHING: Stored = Stored {
    content: 0,
    usage: false,
};

/// Which values a store holds for one text of a file.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Stored {
    /// How many of the seven content tables hold one.
    pub content: usize,
    /// Whether the usage table holds one.
    pub usage: bool,
}

/// What the main loop does at one ask.
type Turn = Box<dyn FnOnce(&mut Workspace) + Send>;

/// What the main loop owns.
pub struct Workspace {
    pub db: VlieDatabase,
    pub vfs: Vfs,
    pub usages: Collector,
    /// The asks of the runs since the last one was prepared.
    pub asks: usize,
    guard: SnapshotGuard,
    files: Vec<FileId>,
    edits: u64,
    internal: u64,
    rebuilds: u64,
    before: FxHashMap<usize, Turn>,
    after: FxHashMap<usize, Turn>,
}

impl Workspace {
    fn over(mut db: VlieDatabase) -> Self {
        db.set_availability(AvailabilityLevel::FullSemantic);
        let members = Members::new(&db, Arc::from([]));
        db.set_workspace_handle(members);
        Self {
            db,
            vfs: Vfs::new(),
            usages: Collector::default(),
            asks: 0,
            guard: SnapshotGuard::default(),
            files: Vec::new(),
            edits: 0,
            internal: 0,
            rebuilds: 0,
            before: FxHashMap::default(),
            after: FxHashMap::default(),
        }
    }

    fn version(&self) -> SnapshotVersion {
        SnapshotVersion::new(self.internal, 0, self.rebuilds, self.edits)
    }

    /// Give the workspace a file with `text` at `path`, which need not be on
    /// disk.
    pub fn add(&mut self, path: &Path, text: &str) -> FileId {
        let id = self.vfs.intern_file(path, FileLanguage::from_path(path));
        self.create(id, text);
        self.files.push(id);
        self.list();
        id
    }

    /// Give the workspace another compilation view of `file`.
    pub fn add_view(&mut self, file: FileId, text: &str) -> FileId {
        let view = self.vfs.add_view(file);
        self.create(view, text);
        view
    }

    fn create(&mut self, id: FileId, text: &str) {
        let path = self.vfs.file_path(id).to_path_buf();
        let create = VfsChange::create(
            id,
            text.into(),
            language(&path),
            vlie_core::logical_path(&path),
            Durability::LOW,
        );
        apply_vfs_changes(&mut self.db, &[create]);
    }

    fn list(&mut self) {
        let members = self.db.workspace_handle().expect("the workspace input");
        members
            .set_files(&mut self.db)
            .to(Arc::from(self.files.as_slice()));
    }

    /// An editor opens `file` with the text the database holds.
    pub fn open(&mut self, file: FileId) {
        let text = self.text(file);
        assert!(self.vfs.set_overlay(file, text));
    }

    /// An editor replaces the text of the open `file`.
    pub fn edit(&mut self, file: FileId, text: &str) {
        self.edits += 1;
        assert!(self.vfs.set_overlay(file, text));
        self.write(file, text);
    }

    /// The editor closes `file`, which goes back to its text on disk.
    pub fn close(&mut self, file: FileId) {
        self.internal += 1;
        self.vfs.remove_overlay(file).expect("the file on disk");
        let saved = self.vfs.content(file);
        self.write(file, &saved);
    }

    /// `file`, which no editor holds, changes on disk.
    pub fn change_on_disk(&mut self, file: FileId, text: &str) {
        self.internal += 1;
        std::fs::write(self.vfs.file_path(file), text).expect("a source file");
        self.write(file, text);
    }

    /// `file` leaves the workspace.
    pub fn remove(&mut self, file: FileId) {
        self.internal += 1;
        apply_vfs_changes(&mut self.db, &[VfsChange::delete(file)]);
        self.files.retain(|&id| id != file);
        self.list();
    }

    /// The stores give up what `change` says left the workspace.
    pub fn retire(&mut self, change: &ChangeSummary) {
        self.usages.retire(&self.db, &self.vfs, change);
    }

    fn write(&mut self, file: FileId, text: &str) {
        let modify = VfsChange::modify(file, text.into(), Durability::LOW);
        apply_vfs_changes(&mut self.db, &[modify]);
    }

    /// Replace the storage of the database, as an idle session does.
    pub fn rebuild(&mut self) {
        self.rebuilds += 1;
        self.db = self.db.rebuild_into(VlieDatabase::new());
    }

    /// The text the database holds for `file`.
    pub fn text(&self, file: FileId) -> Arc<str> {
        let source = self.db.lookup_file(file).expect("a file of the database");
        source.content(&self.db).clone()
    }

    /// Persist the files of `members` in a new in-memory [`MockUsageStore`] for `root`.
    pub fn shelve(&mut self, root: &Path, members: &[FileId]) -> Arc<MockUsageStore> {
        let store = MockUsageStore::new(root);
        self.usages.add_usage_store(
            root,
            Arc::clone(&store) as Arc<dyn UsageStore>,
            members.to_vec(),
        );
        store
    }

    /// Persist the files of `members` in an in-memory [`MockUsageStore`] for `root`.
    pub fn shelve_in(
        &mut self,
        _directory: &Path,
        root: &Path,
        members: &[FileId],
    ) -> Arc<MockUsageStore> {
        self.shelve(root, members)
    }

    /// The name `store` files the values of `file` with `text` under.
    pub fn entry(&self, file: FileId, text: &str) -> StoreEntry {
        let source = self.db.lookup_file(file).expect("a file of the database");
        StoreEntry {
            content_hash: ContentHash::of(text),
            ..StoreEntry::of(&self.db, source)
        }
    }

    /// What `store` holds for `file` with `text`.
    pub fn stored(&self, store: &MockUsageStore, file: FileId, text: &str) -> Stored {
        let mask = store.present_mask(&self.entry(file, text), &workspace_indexes());
        let content = content_indexes()
            .iter()
            .filter(|index| mask & index.table().bit() != 0)
            .count();
        Stored {
            content,
            usage: mask & Table::Usage.bit() != 0,
        }
    }

    /// Which of `files` each of `stores` covers, in the order of `files`.
    pub fn covered(&self, stores: &[Arc<MockUsageStore>], files: &[FileId]) -> Vec<Vec<FileId>> {
        let files: Vec<(FileId, &Path)> = files
            .iter()
            .map(|&file| (file, self.vfs.file_path(file)))
            .collect();
        vlie_test_mocks::usages::covered_mock(&self.usages, stores, &files)
    }

    /// Whether `store` records that this workspace holds `text` in `file`.
    pub fn recorded(&self, store: &MockUsageStore, file: FileId, text: &str) -> bool {
        store.is_held(&self.entry(file, text))
    }
}

/// A run ready to go to a thread of its own.
pub struct Job {
    write: IndexWrite,
    permits: Permits,
    snapshots: Snapshots,
}

impl Job {
    /// Collect, and fail on a permit that can't be taken.
    pub fn collect(mut self) -> Option<UsageCollected> {
        self.write
            .collect(&mut self.snapshots, &self.permits)
            .map(|collected| collected.expect("the permits"))
    }

    /// Collect with other permits than the workspace's own.
    pub fn collect_with(mut self, permits: &Permits) -> Option<std::io::Result<UsageCollected>> {
        self.write.collect(&mut self.snapshots, permits)
    }

    /// Flush, as a shutdown does.
    pub fn persist(mut self) -> Option<()> {
        self.write.persist(&mut self.snapshots)
    }
}

/// The main loop of one workspace, on a thread of its own.
pub struct MainLoop {
    workspace: Arc<Mutex<Workspace>>,
    client: Client,
    identity: Arc<()>,
    root: TempDir,
    serving: Option<Serving>,
}

impl MainLoop {
    /// An empty workspace.
    pub fn start() -> Self {
        Self::over(VlieDatabase::new())
    }

    /// An empty workspace on `db`.
    pub fn over(db: VlieDatabase) -> Self {
        let workspace = Arc::new(Mutex::new(Workspace::over(db)));
        let identity = Arc::new(());
        let (state, own) = (workspace.clone(), identity.clone());
        let mut router = async_lsp::router::Router::new(state);
        router.event::<SnapshotRequest>(move |workspace, request| {
            answer(&mut workspace.lock(), request, &own);
            ControlFlow::Continue(())
        });
        let (client, serving) = Serving::start(router);
        Self {
            workspace,
            client,
            identity,
            root: tempfile::tempdir().expect("a temporary directory"),
            serving: Some(serving),
        }
    }

    /// The folder of the workspace.
    pub fn root(&self) -> &Path {
        self.root.path()
    }

    /// The user cache the lock files of the workspace go to.
    pub fn cache(&self) -> PathBuf {
        self.root().join(".cache")
    }

    /// What `turn` gives on the workspace.
    pub fn with<R>(&self, turn: impl FnOnce(&mut Workspace) -> R) -> R {
        turn(&mut self.workspace.lock())
    }

    /// A file of the workspace with `text`, saved on disk.
    pub fn saved(&self, name: &str, text: &str) -> FileId {
        let path = self.root().join(name);
        std::fs::write(&path, text).expect("a source file");
        self.with(|workspace| workspace.add(&path, text))
    }

    /// A file of the workspace with `text`, saved on disk and open.
    pub fn opened(&self, name: &str, text: &str) -> FileId {
        let file = self.saved(name, text);
        self.with(|workspace| workspace.open(file));
        file
    }

    /// A store for the whole folder with `members`.
    pub fn shelve(&self, members: &[FileId]) -> Arc<MockUsageStore> {
        self.with(|workspace| workspace.shelve(self.root.path(), members))
    }

    /// Do `turn` before the main loop answers ask number `ask` of the next
    /// run, counted from 1.
    pub fn before(&self, ask: usize, turn: impl FnOnce(&mut Workspace) + Send + 'static) {
        self.with(|workspace| workspace.before.insert(ask, Box::new(turn)));
    }

    /// Do `turn` once the main loop answered ask number `ask` of the next
    /// run.
    pub fn after(&self, ask: usize, turn: impl FnOnce(&mut Workspace) + Send + 'static) {
        self.with(|workspace| workspace.after.insert(ask, Box::new(turn)));
    }

    /// A run on the workspace as it is now.
    pub fn job(&self) -> Job {
        let cache = self.cache();
        self.with(|workspace| {
            workspace.asks = 0;
            let resume = Resume::new(
                self.client.clone(),
                self.identity.clone(),
                Reruns::AFTER_INTERNAL,
                workspace.version(),
            );
            let lease = Lease::default().resuming(resume);
            Job {
                write: IndexWrite::new(&workspace.usages, &workspace.vfs),
                permits: workspace
                    .usages
                    .permits(&[self.root.path().to_path_buf()], &cache),
                snapshots: Snapshots::new(workspace.db.clone(), &lease),
            }
        })
    }

    /// Collect on the workspace as it is now.
    pub fn collect(&self) -> Option<UsageCollected> {
        self.job().collect()
    }

    /// Flush the workspace as it is now.
    pub fn persist(&self) -> Option<()> {
        self.job().persist()
    }

    /// Collect, and install what the collection found, as the main loop does
    /// with a current result. Returns whether that changed an input.
    pub fn deliver(&self) -> bool {
        let collected = self.collect().expect("no change ended the run");
        self.with(|workspace| workspace.install(collected))
    }

    /// The asks of the last run.
    pub fn asks(&self) -> usize {
        self.with(|workspace| workspace.asks)
    }

    /// Stop the main loop, as the end of a session does.
    pub fn stop(&mut self) {
        drop(self.serving.take());
    }
}

impl Workspace {
    /// Install `collected`. Returns whether that changed an input.
    pub fn install(&mut self, collected: UsageCollected) -> bool {
        let installation = self.usages.prepare_installation(&self.db, collected);
        let changed = installation.changed();
        installation.install(&mut self.db);
        changed
    }
}

/// Answer one ask of a run, with what the test does before and after it.
fn answer(workspace: &mut Workspace, request: SnapshotRequest, identity: &Arc<()>) {
    workspace.asks += 1;
    let ask = workspace.asks;
    if let Some(turn) = workspace.before.remove(&ask) {
        turn(workspace);
    }
    let version = workspace.version();
    let access = SnapshotAccess {
        db: &workspace.db,
        guard: &mut workspace.guard,
        version,
    };
    request.deliver(identity, access);
    if let Some(turn) = workspace.after.remove(&ask) {
        turn(workspace);
    }
}

fn language(path: &Path) -> Language {
    match FileLanguage::from_path(path) {
        FileLanguage::Java => Language::Java,
        FileLanguage::Kotlin => Language::Kotlin,
        other => panic!("no source language: {other:?}"),
    }
}

/// The writer of a [`MockUsageStore`], held deterministically in memory until
/// this guard drops.
pub struct Busy {
    hold: MockStoreHold,
}

impl Busy {
    pub fn hold(store: &Arc<MockUsageStore>) -> Self {
        Self {
            hold: store.hold_writes(),
        }
    }

    pub fn wait_until_entered(&self, timeout: Duration) -> bool {
        self.hold.wait_until_entered(timeout)
    }
}

/// More looks at the revision than taking five free permits needs.
pub const LOOKS: usize = 8;

/// Whether `permits` are all free now. A collection looks at its revision
/// before each try of a permit, so one that looks oftener than it has
/// permits waits for one, and is cancelled here.
pub fn free(permits: &Permits) -> bool {
    let call = Arc::new(CallCancellation::default());
    let (looks, hook) = (AtomicUsize::new(0), call.clone());
    let mut db = VlieDatabase::with_event_hook(move |event| {
        if matches!(event.kind, EventKind::WillCheckCancellation)
            && looks.fetch_add(1, Ordering::Relaxed) == LOOKS
        {
            hook.cancel();
        }
    });
    db.set_call(Some(call));
    match Cancelled::catch(AssertUnwindSafe(|| permits.hold(&db).map(drop))) {
        Ok(held) => {
            held.expect("the lock files");
            true
        }
        Err(Cancelled::Local) => false,
        Err(other) => panic!("{other}"),
    }
}

/// The change that `files` left the workspace.
pub fn removed(files: &[FileId]) -> ChangeSummary {
    ChangeSummary {
        removed: files.to_vec(),
        ..ChangeSummary::default()
    }
}

/// The name of the class `class`'s source file.
pub fn file_name(class: &str, kotlin: bool) -> String {
    format!("{class}.{}", if kotlin { "kt" } else { "java" })
}

/// Class `A` with a method `g` whose body returns `value`.
pub fn class_a(kotlin: bool, value: i32) -> String {
    if kotlin {
        format!("class A {{ fun g(): Int {{ return {value} }} }}\n")
    } else {
        format!("class A {{ int g() {{ return {value}; }} }}\n")
    }
}

/// Class `B` with `uses` calls of `A.g` in the body of one method.
pub fn class_b(kotlin: bool, uses: usize) -> String {
    if kotlin {
        let calls = "a.g()\n".repeat(uses);
        format!("class B {{ fun h(a: A) {{\n{calls}}} }}\n")
    } else {
        let calls = "a.g();\n".repeat(uses);
        format!("class B {{ void h(A a) {{\n{calls}}} }}\n")
    }
}
