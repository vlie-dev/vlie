// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! One indexed folder backed by in-memory [`Vfs`] / [`VlieDatabase`] seeding
//! and [`MockUsageStore`] (without `bootstrap_workspace` or LMDB).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rustc_hash::FxHashMap;
use salsa::Setter as _;
use vlie_core::{ContentHash, Language};
use vlie_lsp_disk_changes::Membership;
use vlie_lsp_disk_changes::membership::{Discovered, DiscoveredOutcome, reconcile};
use vlie_lsp_usage_collection::{Collector, UsageStore};
use vlie_salsa::{
    Db as _, Durability, FileId, VfsChange, VlieDatabase, Workspace as WorkspaceInput,
    apply_vfs_changes,
};
use vlie_test_mocks::usages::{MockUsageStore, covered_mock};
use vlie_vfs::{ChangeKind, FileLanguage, RawFileEvent, Vfs};
use vlie_workspace::{Discovery, SourceLayout};

/// The watch generation of each workspace here.
pub const GENERATION: u64 = 3;

pub struct Workspace {
    pub root: PathBuf,
    pub db: VlieDatabase,
    pub vfs: Vfs,
    pub layout: SourceLayout,
    pub usages: Collector,
    pub membership: Membership,
    /// In-memory usage store of the folder, with no LMDB on disk.
    store: Arc<MockUsageStore>,
    /// Every file a test wrote, also one that is gone since.
    written: BTreeSet<PathBuf>,
    _dir: tempfile::TempDir,
}

impl Workspace {
    /// Seed a folder holding `files`, each a name and its text, directly into
    /// `Vfs`, `VlieDatabase`, and `MockUsageStore` without calling
    /// `bootstrap_workspace` or opening LMDB.
    pub fn of(files: &[(&str, &str)]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap().join("app");
        std::fs::create_dir(&root).unwrap();
        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let mut sorted: Vec<(&str, &str)> = files.to_vec();
        sorted.sort_by_key(|(name, _)| *name);

        let mut indexed = Vec::new();
        let mut changes = Vec::new();
        let mut seen_hashes: FxHashMap<ContentHash, FileId> = FxHashMap::default();
        let mut copy_keepers: BTreeSet<FileId> = BTreeSet::new();

        for (name, text) in &sorted {
            let path = root.join(name);
            write(&path, text);
            let file_lang = FileLanguage::from_path(&path);
            let hash = ContentHash::of(text);
            if let Some(&keeper) = seen_hashes.get(&hash) {
                copy_keepers.insert(keeper);
                continue;
            }
            let file = vfs.intern_file(&path, file_lang);
            vfs.load_file(file).unwrap();
            seen_hashes.insert(hash, file);
            indexed.push(file);
            let language = match file_lang {
                FileLanguage::Java => Language::Java,
                FileLanguage::Kotlin => Language::Kotlin,
                _ => Language::Unknown,
            };
            changes.push(VfsChange::create(
                file,
                (*text).into(),
                language,
                vlie_core::logical_path(&path),
                Durability::MEDIUM,
            ));
        }
        apply_vfs_changes(&mut db, &changes);
        let ws = WorkspaceInput::new(&db, Arc::from(indexed.as_slice()));
        if !copy_keepers.is_empty() {
            ws.set_copy_keepers(&mut db).to(copy_keepers);
        }
        db.set_workspace_handle(ws);

        let store = MockUsageStore::new(&root);
        let mut usages = Collector::default();
        usages.add_usage_store(&root, Arc::clone(&store) as Arc<dyn UsageStore>, indexed);
        let written = files.iter().map(|(name, _)| root.join(name)).collect();
        Workspace {
            root,
            db,
            vfs,
            layout: SourceLayout::default(),
            usages,
            membership: Membership::default(),
            store,
            written,
            _dir: dir,
        }
    }

    /// Write `text` at `name`, with the directories it needs.
    pub fn write(&mut self, name: &str, text: &str) -> PathBuf {
        let path = self.root.join(name);
        write(&path, text);
        self.written.insert(path.clone());
        path
    }

    pub fn remove(&self, name: &str) -> PathBuf {
        let path = self.root.join(name);
        std::fs::remove_file(&path).unwrap();
        path
    }

    /// The file the VFS holds at `name`.
    pub fn file(&self, name: &str) -> FileId {
        self.vfs.lookup(&self.root.join(name)).unwrap()
    }

    /// Hold `name` in the VFS with the text on the disk, as a reader other
    /// than the workspace's scan does.
    pub fn hold(&mut self, name: &str) -> FileId {
        let path = self.root.join(name);
        let file = self.vfs.intern_file(&path, FileLanguage::from_path(&path));
        self.vfs.load_file(file).unwrap();
        file
    }

    /// The text the database has for `name`, if it is an input.
    pub fn text(&self, name: &str) -> Option<String> {
        let file = self
            .db
            .lookup_file(self.vfs.lookup(&self.root.join(name))?)?;
        Some(file.content(&self.db).to_string())
    }

    /// The names of the workspace's files, in the order of its list.
    pub fn members(&self) -> Vec<String> {
        let workspace = self.db.workspace().unwrap();
        self.names(workspace.files(&self.db).iter())
    }

    /// The names of the files whose usages are collected, sorted.
    pub fn tracked(&self) -> Vec<String> {
        let known: Vec<(FileId, &Path)> = self
            .written
            .iter()
            .filter_map(|path| Some((self.vfs.lookup(path)?, path.as_path())))
            .collect();
        let stores = std::slice::from_ref(&self.store);
        self.names(covered_mock(&self.usages, stores, &known)[0].iter())
    }

    fn names<'a>(&self, files: impl Iterator<Item = &'a FileId>) -> Vec<String> {
        files
            .map(|&file| {
                let path = self.vfs.file_path(file).strip_prefix(&self.root).unwrap();
                path.to_str().unwrap().to_owned()
            })
            .collect()
    }

    /// Validate and apply `events` as the writer does, and leave what
    /// arrived to a discovery.
    pub fn report(&mut self, events: &[RawFileEvent]) {
        let validated = self
            .vfs
            .validate_disk_events(events, |_| vlie_vfs::FileDurability::Medium);
        let summary = vlie_lsp_disk_changes::apply_validated(
            &mut self.db,
            &mut self.vfs,
            &mut self.usages,
            validated.changes,
        );
        if summary.needs_reconcile() {
            self.membership.begin_discovery(summary.arrived);
        }
    }

    /// Walk the folder as the disk is now.
    pub fn discovery(&self) -> Discovery {
        Discovery::of(std::slice::from_ref(&self.root), &self.vfs.disk_reader())
    }

    /// Apply `discovery` to the workspace, as the session does.
    pub fn apply(&mut self, discovery: Discovery) -> DiscoveredOutcome {
        let discovered = Discovered {
            generation: GENERATION,
            discovery,
        };
        let reconciled = reconcile(
            &mut self.membership,
            &mut self.db,
            &mut self.vfs,
            GENERATION,
            discovered,
        )
        .unwrap();
        let changed = reconciled.changed();
        let outcome = reconciled.finish(
            &mut self.membership,
            &self.db,
            &self.vfs,
            &mut self.layout,
            &mut self.usages,
        );
        assert_eq!(outcome.changed, changed);
        outcome
    }

    /// Discover the folder and apply what the walk found.
    pub fn discover(&mut self) -> DiscoveredOutcome {
        let discovery = self.discovery();
        self.apply(discovery)
    }
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

pub fn event(path: impl Into<PathBuf>, kind: ChangeKind) -> RawFileEvent {
    RawFileEvent {
        path: path.into(),
        kind,
    }
}

/// The paths and kinds of `events`, in their order.
pub fn told(events: &[RawFileEvent]) -> Vec<(&Path, ChangeKind)> {
    events
        .iter()
        .map(|event| (event.path.as_path(), event.kind))
        .collect()
}
