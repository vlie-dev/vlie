// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Background usage collection (SPC-0300) reads current archives and
//! resolves missing lists only for open files on a snapshot after indexing,
//! document opens and closes, and saves. It writes saved open-file lists
//! back and installs the summed `CompletionStats` input on the main loop,
//! so each completion request reads counts of its own revision without waiting.
//! Edits schedule collection on the diagnostic debounce so a client that
//! never saves still gets fresh counts (REQ-3988).

use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, Weak};
use std::time::Duration;

use parking_lot::Mutex;
use rustc_hash::{FxHashMap, FxHashSet};
use salsa::{Database, Setter};
use vlie_common::{ContentHash, FileId};
use vlie_def::persist::{CheckoutStore, StoreEntry};
use vlie_salsa::{CompletionStats, UsageCounts, VlieDatabase};
use vlie_vfs::{DiskRead, DiskReader, Vfs};

use crate::guard::Update;
use crate::router::Router;
use crate::server::ServerState;

/// The workspace stores the collection writes the usage lists back to, and
/// where the latest collection stands.
#[derive(Default)]
pub struct Collector {
    /// Each workspace folder's store, with the files indexed under it.
    stores: Vec<WorkspaceStore>,
    collection: Collection,
    local_gate: Arc<Mutex<()>>,
}

/// The files and store of one indexed workspace folder.
#[derive(Clone)]
struct WorkspaceStore {
    root: PathBuf,
    store: Arc<CheckoutStore>,
    files: Vec<FileId>,
}

impl WorkspaceStore {
    /// What each file of the folder holds on disk, where `unsaved` gives the
    /// saved content of the files whose buffer differs from it.
    fn saved(
        &self,
        db: &VlieDatabase,
        unsaved: &FxHashMap<FileId, Option<ContentHash>>,
    ) -> Vec<StoreEntry> {
        self.files
            .iter()
            .filter_map(|id| {
                let mut entry = StoreEntry::of(db, db.lookup_file(*id)?);
                if let Some(saved) = unsaved.get(id) {
                    entry.content_hash = (*saved)?;
                }
                Some(entry)
            })
            .collect()
    }
}

/// Coordinate collectors by physical workspace folder. Taking gates in
/// canonical path order also covers overlapping multi-folder sessions.
fn collection_gates(roots: &[PathBuf]) -> Vec<Arc<Mutex<()>>> {
    type Gates = FxHashMap<PathBuf, Weak<Mutex<()>>>;
    static GATES: OnceLock<Mutex<Gates>> = OnceLock::new();
    let mut roots: Vec<_> = roots.iter().map(|root| Vfs::canonical_path(root)).collect();
    roots.sort();
    roots.dedup();
    let mut gates = GATES.get_or_init(Mutex::default).lock();
    gates.retain(|_, gate| gate.strong_count() > 0);
    roots
        .into_iter()
        .map(|root| {
            let entry = gates.entry(root).or_default();
            if let Some(gate) = entry.upgrade() {
                gate
            } else {
                let gate = Arc::new(Mutex::new(()));
                *entry = Arc::downgrade(&gate);
                gate
            }
        })
        .collect()
}

/// The root key is independent of the model and toolchain salts used for
/// index stores. Processes sharing this cache serialize the whole usage
/// calculation, not just its individual LMDB writes.
fn usage_lock_paths(roots: &[PathBuf], cache: &Path) -> Vec<PathBuf> {
    let mut keys: Vec<_> = roots
        .iter()
        .map(|root| {
            let root = Vfs::canonical_path(root);
            let key = ContentHash::of_bytes(root.as_os_str().as_encoded_bytes());
            cache.join("usage-collection").join(format!("{key}.lock"))
        })
        .collect();
    keys.sort();
    keys.dedup();
    keys
}

fn lock_collection(path: &Path, snapshot: &VlieDatabase) -> std::io::Result<File> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let file = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)?;
    loop {
        snapshot.unwind_if_revision_cancelled();
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(10)),
            Err(TryLockError::Error(error)) => return Err(error),
        }
    }
}

/// Folder membership and editor overlays for a write on the analysis pool.
/// The main loop supplies paths and IDs. Only the worker reads disk and Salsa.
pub(crate) struct IndexWrite {
    stores: Vec<WorkspaceStore>,
    reader: DiskReader,
    overlays: Vec<(PathBuf, Vec<FileId>)>,
    collection_gates: Vec<Arc<Mutex<()>>>,
    lock_paths: Vec<PathBuf>,
}

impl IndexWrite {
    pub(crate) fn new(state: &ServerState) -> Self {
        Self {
            // The main loop can install another scan while this job runs.
            stores: state.workspace.usages.stores.clone(),
            collection_gates: std::iter::once(state.workspace.usages.local_gate.clone())
                .chain(collection_gates(&state.roots))
                .collect(),
            reader: state.workspace.vfs.disk_reader(),
            lock_paths: usage_lock_paths(&state.roots, &vlie_common::user_cache_dir()),
            overlays: state
                .workspace
                .vfs
                .all_files()
                .filter(|&file| state.workspace.vfs.has_overlay(file))
                .map(|file| {
                    (
                        state.workspace.vfs.file_path(file).to_path_buf(),
                        state.workspace.vfs.ids_of(file),
                    )
                })
                .collect(),
        }
    }

    fn open_views(&self) -> FxHashSet<FileId> {
        self.overlays
            .iter()
            .flat_map(|(_, views)| views.iter().copied())
            .collect()
    }

    /// Record the saved files each folder holds, write the indexes the store
    /// lacks for them, and run the store's daily maintenance.
    pub(crate) fn persist(&self, db: &VlieDatabase) {
        // The saved content of each view of an unsaved buffer, or `None`
        // where the disk holds none.
        let mut unsaved: FxHashMap<FileId, Option<ContentHash>> = FxHashMap::default();
        // Whether every unsaved buffer declares what its saved text does, so
        // the workspace declaration fingerprint is the one the saved files
        // alone give, which the next start computes.
        let mut declarations_saved = true;
        for (path, views) in &self.overlays {
            let saved = match self.reader.read(path) {
                Ok(DiskRead::Loaded { hash, content, .. }) => Some((hash, content)),
                _ => None,
            };
            for &id in views {
                let Some(file) = db.lookup_file(id) else {
                    continue;
                };
                if saved
                    .as_ref()
                    .is_some_and(|(hash, _)| *hash == file.content_hash(db))
                {
                    continue;
                }
                unsaved.insert(id, saved.as_ref().map(|(hash, _)| *hash));
                declarations_saved &= saved.as_ref().is_some_and(|(_, text)| {
                    vlie_service::declarations::declaration_hash_of_text(
                        file.path(db),
                        text,
                        file.language(db),
                    ) == vlie_service::declarations::file_declaration_hash(db, file)
                });
            }
        }
        let indexes = vlie_service::content_indexes();
        let open = self.open_views();
        let usage = [vlie_def::persist::erased::<vlie_service::usages::UsageIndex>()];
        for folder in &self.stores {
            // The database holds no input for a file that left the workspace,
            // so what it held is given up here, while the session runs.
            folder.store.hold(&folder.saved(db, &unsaved));
            let files: Vec<_> = folder
                .files
                .iter()
                .filter(|id| !unsaved.contains_key(*id))
                .filter_map(|&id| db.lookup_file(id))
                .collect();
            let result = vlie_def::persist::persist(db, &folder.store, &files, &indexes).and_then(
                |written| {
                    if !declarations_saved {
                        return Ok(written);
                    }
                    let files: Vec<_> = files
                        .into_iter()
                        .filter(|file| open.contains(&file.file_id(db)))
                        .collect();
                    vlie_def::persist::persist(db, &folder.store, &files, &usage)
                        .map(|usages| written + usages)
                },
            );
            match result {
                Ok(written) => tracing::debug!(written, "workspace indexes flushed"),
                Err(error) => tracing::warn!(%error, "workspace index flush failed"),
            }
            folder.store.reclaim_if_due();
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
enum Collection {
    /// None runs: none started, or the latest delivered its counts.
    #[default]
    Idle,
    /// The latest runs, and no edit landed since it started.
    Running,
    /// An edit requires a collection after the debounce, whether or not a
    /// collection was running.
    Pending,
}

impl Collector {
    /// Whether this workspace has any mapped indexes to reclaim.
    pub(crate) fn has_stores(&self) -> bool {
        !self.stores.is_empty()
    }

    /// Let the kernel reclaim workspace index pages before evicting memos.
    pub(crate) fn release_pages(&self) {
        for folder in &self.stores {
            folder.store.release_pages();
        }
    }

    /// Forget every store, before the workspace is indexed again, which
    /// collects once it ends.
    pub(crate) fn clear(&mut self) {
        self.stores.clear();
        self.collection = Collection::Idle;
    }

    /// Match the same canonical paths as the workspace scan, even if a
    /// watcher and the editor reach the folder through different links.
    pub(crate) fn track(&mut self, vfs: &Vfs, file: FileId) {
        let path = vfs.file_path(file);
        for folder in &mut self.stores {
            if path.starts_with(&folder.root) && !folder.files.contains(&file) {
                folder.files.push(file);
            }
        }
    }

    /// Remember the folder whose saved content and open-file usage indexes are persisted.
    pub(crate) fn add_store(
        &mut self,
        root: &std::path::Path,
        store: Arc<CheckoutStore>,
        files: Vec<FileId>,
    ) {
        self.stores.push(WorkspaceStore {
            root: Vfs::canonical_path(root),
            store,
            files,
        });
    }

    /// Whether the latest collection runs, so its snapshot may come back.
    pub(crate) fn is_running(&self) -> bool {
        self.collection == Collection::Running
    }

    /// An edit requires fresh counts once edits pause.
    pub(crate) fn edited(&mut self) {
        self.collection = Collection::Pending;
    }
}

/// A collection finished with these counts, and with what each folder's
/// store holds now for the files whose handles lacked a table.
struct UsageCollected(Arc<UsageCounts>, Vec<Refreshed>);

/// The probe of one folder's store after a collection wrote to it.
struct Refreshed {
    store: Arc<CheckoutStore>,
    files: Vec<FileId>,
    presence: vlie_def::persist::Presence,
}

impl IndexWrite {
    /// Collect counts and persist indexes on the worker's snapshot.
    fn collect(&self, snapshot: &VlieDatabase) -> std::io::Result<UsageCollected> {
        let _guards: Vec<_> = self
            .collection_gates
            .iter()
            .map(|gate| {
                loop {
                    snapshot.unwind_if_revision_cancelled();
                    if let Some(guard) = gate.try_lock_for(Duration::from_millis(10)) {
                        break guard;
                    }
                }
            })
            .collect();
        let _process_guards = self
            .lock_paths
            .iter()
            .map(|path| lock_collection(path, snapshot))
            .collect::<std::io::Result<Vec<_>>>()?;
        // Subtype warmup walks every item tree. Keep fully persisted
        // workspaces lazy until a hierarchy request actually needs them.
        if self.stores.is_empty()
            || self.stores.iter().any(|folder| {
                folder.files.iter().any(|&id| {
                    snapshot
                        .lookup_file(id)
                        .is_some_and(|file| file.persisted(snapshot).is_none())
                })
            })
        {
            vlie_service::hierarchy::warm_subtypes(snapshot);
        }
        let open = self.open_views();
        let counts = vlie_service::usages::usage_counts_for(snapshot, |file| {
            open.contains(&file.file_id(snapshot))
        });
        self.persist(snapshot);
        Ok(UsageCollected(Arc::new(counts), self.refreshed(snapshot)))
    }

    /// Probe each folder's store for the files whose handle misses a table
    /// the collection may have written, on the job's thread, so the main
    /// loop only attaches the result (REQ-6049).
    fn refreshed(&self, db: &VlieDatabase) -> Vec<Refreshed> {
        let indexes = vlie_service::workspace_indexes();
        let content_indexes = vlie_service::content_indexes();
        let open = self.open_views();
        self.stores
            .iter()
            .map(|folder| {
                let (files, sources): (Vec<FileId>, Vec<_>) = folder
                    .files
                    .iter()
                    .filter_map(|&id| Some((id, db.lookup_file(id)?)))
                    .filter(|&(id, file)| {
                        !file.persisted(db).is_some_and(|handle| {
                            handle.content_hash == file.content_hash(db)
                                && content_indexes
                                    .iter()
                                    .all(|index| handle.has_table(index.table().bit()))
                                && (!open.contains(&id)
                                    || handle.has_table(vlie_store::Table::Usage.bit()))
                        })
                    })
                    .unzip();
                let presence = vlie_def::persist::probe(db, &folder.store, &sources, &indexes);
                Refreshed {
                    store: folder.store.clone(),
                    files,
                    presence,
                }
            })
            .collect()
    }
}

/// Start a collection on a snapshot of the current revision. Edits schedule
/// a new collection through the debounce or save. An internal change retries
/// on the newer revision.
pub(crate) fn collect(state: &mut ServerState) {
    if state.workspace.db.availability() < vlie_salsa::AvailabilityLevel::FullSemantic {
        return;
    }
    state.workspace.usages.collection = Collection::Running;
    let reruns = crate::executor::Reruns::AFTER_INTERNAL;
    crate::executor::spawn_prepared(state, "usage collection", reruns, |state| {
        let write = IndexWrite::new(state);
        move |snapshot: &VlieDatabase| write.collect(snapshot)
    });
}

/// Collect fresh open-file usages once the diagnostic debounce settles.
pub(crate) fn edits_paused(state: &mut ServerState) {
    if state.workspace.usages.collection == Collection::Pending {
        collect(state);
    }
}

/// Install a delivered result only when its revision is still wanted.
fn deliver(state: &mut ServerState, UsageCollected(counts, refreshed): UsageCollected) -> bool {
    if state.workspace.usages.collection != Collection::Running {
        return false;
    }
    state.workspace.usages.collection = Collection::Idle;
    let attachments: Vec<_> = refreshed
        .into_iter()
        .filter_map(|refreshed| {
            if !state
                .workspace
                .usages
                .stores
                .iter()
                .any(|folder| Arc::ptr_eq(&folder.store, &refreshed.store))
            {
                return None;
            }
            let files: Vec<_> = refreshed
                .files
                .iter()
                .filter_map(|&id| state.workspace.db.lookup_file(id))
                .filter(|&file| refreshed.presence.needs_attach(&state.workspace.db, file))
                .collect();
            (!files.is_empty()).then_some((refreshed.store, files, refreshed.presence))
        })
        .collect();
    let counts_changed = state
        .workspace
        .db
        .completion_stats()
        .is_none_or(|stats| stats.counts(&state.workspace.db) != &counts);
    if !counts_changed && attachments.is_empty() {
        return true;
    }
    state.internal_change();
    state.before_db_mutation(Update::UsageCounts);
    for (store, files, presence) in attachments {
        vlie_def::persist::attach(&mut state.workspace.db, &store, &files, &presence);
    }
    if counts_changed {
        match state.workspace.db.completion_stats() {
            Some(stats) => {
                stats.set_counts(&mut state.workspace.db).to(counts);
            }
            None => {
                let stats = CompletionStats::new(&state.workspace.db, counts);
                state.workspace.db.set_completion_stats(stats);
            }
        }
    }
    // Evict full CST and HIR body memos while the database is already mutable.
    state.workspace.db.gc_sweep();
    crate::refresh::request(state, crate::refresh::Cause::UsagesCollected);
    true
}

/// Register the collection's result, the latest collection's alone.
pub fn register(router: &mut Router<ServerState>) {
    crate::executor::on_job_if::<std::io::Result<UsageCollected>>(router, |state, result| {
        match result {
            Ok(collected) => deliver(state, collected),
            Err(error) => {
                if state.workspace.usages.collection == Collection::Running {
                    state.workspace.usages.collection = Collection::Idle;
                }
                tracing::warn!(%error, "could not lock background usage collection");
                false
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// REQ-0773: collectors with a common canonical root have one work permit.
    #[test]
    fn collectors_share_a_permit_for_canonical_workspace_roots() {
        let first = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let gates = collection_gates(&[first.path().to_path_buf()]);
        let aliases = collection_gates(&[first.path().join(".")]);
        let unrelated = collection_gates(&[other.path().to_path_buf()]);
        let _running = gates[0].lock();
        assert!(aliases[0].try_lock().is_none());
        assert!(unrelated[0].try_lock().is_some());
    }

    /// REQ-0773: another engine process waits for the collection permit.
    #[test]
    fn collectors_wait_for_the_same_workspace_across_processes() {
        const CHILD_PATH: &str = "VLIE_TEST_USAGE_LOCK";
        if let Some(path) = std::env::var_os(CHILD_PATH) {
            let path = PathBuf::from(path);
            let held = File::options().read(true).write(true).open(&path).unwrap();
            assert!(matches!(held.try_lock(), Err(TryLockError::WouldBlock)));
            std::fs::write(path.with_extension("waiting"), "").unwrap();
            let _permit = lock_collection(&path, &VlieDatabase::new()).unwrap();
            return;
        }
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("workspace");
        std::fs::create_dir(&root).unwrap();
        let paths = usage_lock_paths(&[root], temp.path());
        let path = &paths[0];
        let permit = lock_collection(path, &VlieDatabase::new()).unwrap();
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "usages::tests::collectors_wait_for_the_same_workspace_across_processes",
            ])
            .env(CHILD_PATH, path)
            .spawn()
            .unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while !path.with_extension("waiting").exists() {
            assert!(child.try_wait().unwrap().is_none());
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(child.try_wait().unwrap().is_none());
        drop(permit);
        assert!(child.wait().unwrap().success());
    }

    /// An edit schedules fresh counts after the debounce, whether or not a
    /// collection was running (REQ-3988).
    #[test]
    fn an_edit_schedules_collection_after_the_pause() {
        let mut collector = Collector::default();
        collector.edited();
        assert_eq!(collector.collection, Collection::Pending);
        collector.collection = Collection::Running;
        collector.edited();
        assert_eq!(collector.collection, Collection::Pending);
        collector.edited();
        assert_eq!(collector.collection, Collection::Pending);
        collector.clear();
        assert_eq!(collector.collection, Collection::Idle);
    }

    #[tokio::test]
    async fn a_finished_collection_after_an_edit_leaves_the_debounce_pending() {
        let mut state = ServerState::for_test();
        state
            .workspace
            .db
            .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
        state.workspace.usages.collection = Collection::Running;
        state.workspace.usages.edited();
        let before = state.workspace.internal_changes;
        assert!(!deliver(
            &mut state,
            UsageCollected(Arc::new(UsageCounts::default()), vec![])
        ));
        assert!(state.workspace.db.completion_stats().is_none());
        assert_eq!(state.workspace.internal_changes, before);
        assert_eq!(state.workspace.usages.collection, Collection::Pending);
        let jobs = state.workspace.jobs.started("usage collection");
        edits_paused(&mut state);
        assert_eq!(state.workspace.jobs.started("usage collection"), jobs + 1);
        assert_eq!(state.workspace.usages.collection, Collection::Running);
    }

    #[tokio::test]
    async fn unchanged_usage_counts_do_not_change_the_database_revision() {
        let mut state = ServerState::for_test();
        let counts = Arc::new(UsageCounts::default());
        let stats = CompletionStats::new(&state.workspace.db, counts.clone());
        state.workspace.db.set_completion_stats(stats);
        state.workspace.usages.collection = Collection::Running;
        let before = (
            state.workspace.internal_changes,
            state.workspace.db_mutations,
        );
        assert!(deliver(&mut state, UsageCollected(counts, vec![])));
        assert_eq!(
            (
                state.workspace.internal_changes,
                state.workspace.db_mutations
            ),
            before
        );
        assert_eq!(state.workspace.usages.collection, Collection::Idle);
    }

    /// A state with the workspace at `root` indexed and its store in `cache`,
    /// as an index installs them.
    fn indexed(root: &std::path::Path, cache: &std::path::Path) -> ServerState {
        let mut state = ServerState::for_test();
        let report = vlie_workspace::bootstrap_workspace(
            &mut state.workspace.db,
            &mut state.workspace.vfs,
            root,
        );
        state
            .workspace
            .db
            .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
        let indexes = vlie_service::workspace_indexes();
        let store = vlie_def::persist::open_workspace_store_in(root, cache, &indexes).unwrap();
        state
            .workspace
            .usages
            .add_store(root, store, report.files_indexed);
        state
    }

    /// REQ-6223: a file deleted while the session runs gives up its entries
    /// at the next collection, and a file with an unsaved buffer keeps those
    /// of its saved text.
    #[tokio::test]
    async fn a_live_deletion_releases_the_files_entries() {
        use crate::server::OpenDocument;

        let dir = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let names = ["Gone.java", "Open.java", "Kept.java"];
        let paths = names.map(|name| root.join(name));
        for path in &paths {
            let class = path.file_stem().unwrap().to_str().unwrap();
            std::fs::write(path, format!("class {class} {{}}")).unwrap();
        }
        let mut state = indexed(&root, cache.path());
        let ids = paths
            .each_ref()
            .map(|path| state.workspace.vfs.lookup(path).unwrap());
        let entries = ids.map(|id| {
            StoreEntry::of(
                &state.workspace.db,
                state.workspace.db.lookup_file(id).unwrap(),
            )
        });
        let store = state.workspace.usages.stores[0].store.clone();
        let stored = || {
            let indexes = vlie_service::content_indexes();
            let masks = vlie_def::persist::present_masks(&store, &entries, &indexes);
            masks.iter().map(|&mask| mask != 0).collect::<Vec<_>>()
        };
        IndexWrite::new(&state)
            .collect(&state.workspace.db)
            .unwrap();
        assert_eq!(stored(), [true; 3]);

        let edited = "class Open { int unsaved; }";
        let source = state.workspace.db.lookup_file(ids[1]).unwrap();
        source
            .set_content(&mut state.workspace.db)
            .to(Arc::from(edited));
        source
            .set_content_hash(&mut state.workspace.db)
            .to(ContentHash::of(edited));
        state.workspace.vfs.set_overlay(ids[1], edited);
        let open = OpenDocument {
            file: ids[1],
            version: 1,
        };
        state.open.insert(paths[1].clone(), open);
        std::fs::remove_file(&paths[0]).unwrap();
        crate::workspace::sync_source(&mut state, &paths[0], vlie_vfs::ChangeKind::Deleted);
        assert!(state.workspace.db.lookup_file(ids[0]).is_none());

        IndexWrite::new(&state)
            .collect(&state.workspace.db)
            .unwrap();
        store.reclaim(std::time::Duration::ZERO).unwrap();
        assert_eq!(stored(), [false, true, true]);
    }

    /// Only User is a collection target. Its omitted-return dependency can
    /// require the full CST, while an explicit return type needs only the header.
    #[tokio::test]
    async fn open_kotlin_usage_collection_reads_implicit_return_dependencies() {
        use crate::idle::tests::{full_parses, log_queries};
        use crate::server::OpenDocument;

        for (callee, expected_parses) in [
            ("class K { fun f(): Int { return 1 } }", 1),
            ("class K { fun f() = 1 }", 2),
        ] {
            let root = tempfile::tempdir().unwrap();
            let path = root.path().join("User.kt");
            let text = "class User { fun g(k: K) { k.f() } }";
            std::fs::write(&path, "class User { fun g(k: K) {} }").unwrap();
            std::fs::write(root.path().join("K.kt"), callee).unwrap();
            std::fs::write(
                root.path().join("Unrelated.java"),
                "class Unrelated { int f() { return 1; } }",
            )
            .unwrap();
            let mut state = ServerState::for_test();
            let report = vlie_workspace::bootstrap_workspace(
                &mut state.workspace.db,
                &mut state.workspace.vfs,
                root.path(),
            );
            state
                .workspace
                .db
                .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
            let store = vlie_def::persist::open_workspace_store(
                root.path(),
                &vlie_service::workspace_indexes(),
            )
            .unwrap();
            state
                .workspace
                .usages
                .add_store(root.path(), store, report.files_indexed);
            let file = state.workspace.vfs.lookup(&path).unwrap();
            let source = state.workspace.db.lookup_file(file).unwrap();
            source
                .set_content(&mut state.workspace.db)
                .to(Arc::from(text));
            source
                .set_content_hash(&mut state.workspace.db)
                .to(vlie_common::ContentHash::of(text));
            state.workspace.vfs.set_overlay(file, text);
            state
                .open
                .insert(path.clone(), OpenDocument { file, version: 1 });
            let logs = log_queries(&mut state);
            let UsageCollected(counts, _) = IndexWrite::new(&state)
                .collect(&state.workspace.db)
                .unwrap();
            assert_eq!(counts.overall.get("K#f()"), Some(&1), "{callee}");
            assert_eq!(
                logs.lock()
                    .as_ref()
                    .unwrap()
                    .iter()
                    .filter(|event| event.contains("file_usages("))
                    .count(),
                1,
                "{callee}"
            );
            assert_eq!(full_parses(&logs), expected_parses, "{callee}");
            // The unsaved overlay has no usage archive. Closing it restores the
            // saved text and removes its usage counts from the next collection.
            state.did_close(gen_lsp_types::DidCloseTextDocumentParams {
                text_document: gen_lsp_types::TextDocumentIdentifier {
                    uri: crate::uri::from_path(&path),
                },
            });
            assert!(state.open.is_empty());
            let UsageCollected(closed, _) = IndexWrite::new(&state)
                .collect(&state.workspace.db)
                .unwrap();
            assert!(closed.overall.is_empty());
            assert_eq!(full_parses(&logs), 0);
        }
    }
}
