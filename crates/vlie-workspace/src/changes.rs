// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Applies validated VFS changes (from `ChangePipeline`) to the Salsa workspace.

use std::path::PathBuf;
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use salsa::{Durability, Setter};
use vlie_salsa::{Db, FileId, VfsChange, VlieDatabase, apply_vfs_changes};
use vlie_vfs::{ChangeKind, ContentHash, FileDurability, ValidatedChange, Vfs};

use crate::bootstrap::{SourceLayout, map_language, place_new_file};
use crate::placement::{Discovery, reconcile_membership};

/// What applying a batch of changes did to the workspace.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChangeSummary {
    /// Files, views included, that joined the workspace: new on disk, back
    /// after a deletion, or selected again once the copy that displaced
    /// them left.
    pub added: Vec<FileId>,
    /// Files, views included, that left the workspace: deleted on disk, or
    /// displaced by a byte-identical copy discovery now selects.
    pub removed: Vec<FileId>,
    /// Files, views included, that were in the workspace before the batch
    /// and took new text, whatever kind the event that changed them had, so
    /// a delete-and-recreate of an indexed file counts here.
    pub modified: Vec<FileId>,
    /// Files that arrived on disk but that the workspace's discovery would
    /// not index, so they stay out of it.
    pub rejected: Vec<FileId>,
    /// Files the workspace doesn't hold that changed on disk, which wait
    /// for [`reconcile_membership`] to place or reject them; after a
    /// reconciliation, the files it left to wait for a later one: an
    /// arrival or a member the discovery doesn't select that an editor
    /// holds, and an arrival under a directory the discovery couldn't read.
    pub arrived: Vec<FileId>,
    /// Whether a member took text that may form or break a group of
    /// byte-identical copies (REQ-7029): it kept a copy out of the
    /// workspace, or it now holds the text another member holds.
    pub regrouped: bool,
    /// Whether a reconciliation changed the order of the workspace's file
    /// list or the metadata of a file, which changes results though no file
    /// joined or left: where two files declare one type, the earlier wins.
    pub rearranged: bool,
    /// Sources and directories that could not be read while reconciling.
    pub unread: Vec<PathBuf>,
}

impl ChangeSummary {
    /// Whether the workspace's membership may have changed, so it must be
    /// reconciled with a fresh discovery: a file arrived, one left, which
    /// may bring back a copy it displaced, or an edit formed or broke a
    /// group of byte-identical copies.
    pub fn needs_reconcile(&self) -> bool {
        !self.arrived.is_empty() || !self.removed.is_empty() || self.regrouped
    }

    /// Whether the batch changed which files the workspace lists, their
    /// order or their metadata, so every result that reads the list is
    /// stale, not only those of the files that took new text.
    pub fn changed_membership(&self) -> bool {
        !self.added.is_empty() || !self.removed.is_empty() || self.rearranged
    }

    /// Add what a reconciliation did, which places this batch's arrivals
    /// but those it leaves to wait.
    pub fn merge(&mut self, reconciled: ChangeSummary) {
        self.added.extend(reconciled.added);
        self.removed.extend(reconciled.removed);
        self.modified.extend(reconciled.modified);
        self.rejected.extend(reconciled.rejected);
        self.arrived = reconciled.arrived;
        self.regrouped = reconciled.regrouped;
        self.rearranged |= reconciled.rearranged;
        self.unread.extend(reconciled.unread);
    }
}

/// Validated VFS changes expanded across all compilation views, ready to inspect
/// or apply to the database.
#[derive(Debug, Default)]
pub struct PendingChanges {
    vfs_changes: Vec<VfsChange>,
    summary: ChangeSummary,
}

impl PendingChanges {
    /// Expand `changes` across primary files and secondary compilation views in
    /// `vfs`, determining which files are added or removed relative to `db`.
    /// Duplicate events for the same physical file keep only the last change.
    pub fn prepare(
        db: &VlieDatabase,
        vfs: &vlie_vfs::Vfs,
        changes: Vec<ValidatedChange>,
    ) -> PendingChanges {
        let mut summary = ChangeSummary::default();
        if changes.is_empty() {
            return PendingChanges {
                vfs_changes: Vec::new(),
                summary,
            };
        }
        let changes = last_change_per_file(vfs, changes);
        let mut vfs_changes = Vec::with_capacity(changes.len());
        let mut workspace_members: Option<FxHashSet<FileId>> = None;

        for change in changes {
            let durability = map_durability(change.durability);
            let ids = vfs.ids_of(change.file);
            match change.kind {
                ChangeKind::Created => {
                    let language = map_language(change.language);
                    for id in ids {
                        if db.lookup_file(id).is_none() {
                            summary.added.push(id);
                            vfs_changes.push(
                                VfsChange::create(
                                    id,
                                    change.new_content.clone(),
                                    language,
                                    change.path.clone(),
                                    durability,
                                )
                                .decoded_from_disk(change.undecodable.clone()),
                            );
                        } else {
                            let members = workspace_members.get_or_insert_with(|| {
                                db.workspace()
                                    .map(|w| w.files(db).iter().copied().collect())
                                    .unwrap_or_default()
                            });
                            if db.workspace().is_some() && !members.contains(&id) {
                                summary.added.push(id);
                            }
                            vfs_changes.push(
                                VfsChange::modify(id, change.new_content.clone(), durability)
                                    .decoded_from_disk(change.undecodable.clone()),
                            );
                        }
                    }
                }
                ChangeKind::Modified => {
                    for id in ids {
                        summary.modified.push(id);
                        vfs_changes.push(
                            VfsChange::modify(id, change.new_content.clone(), durability)
                                .decoded_from_disk(change.undecodable.clone()),
                        );
                    }
                }
                ChangeKind::Deleted => {
                    for id in ids {
                        summary.removed.push(id);
                        vfs_changes.push(VfsChange::delete(id));
                    }
                }
            }
        }

        PendingChanges {
            vfs_changes,
            summary,
        }
    }

    /// Whether [`Self::apply`] writes any input of `db` across all primary
    /// files, secondary compilation views, and the [`Workspace`](vlie_salsa::Workspace)
    /// file list.
    pub fn writes(&self, db: &VlieDatabase) -> bool {
        if self.vfs_changes.iter().any(|change| change.writes(db)) {
            return true;
        }
        if !self.summary.added.is_empty() {
            return true;
        }
        if self.summary.removed.is_empty() {
            return false;
        }
        let Some(workspace) = db.workspace() else {
            return false;
        };
        let removed: FxHashSet<FileId> = self.summary.removed.iter().copied().collect();
        workspace.files(db).iter().any(|f| removed.contains(f))
    }

    /// Apply these prepared changes to `db` and keep the workspace file list
    /// synchronized.
    pub fn apply(
        mut self,
        db: &mut VlieDatabase,
        vfs: &vlie_vfs::Vfs,
        layout: &SourceLayout,
    ) -> ChangeSummary {
        apply_vfs_changes(db, &self.vfs_changes);
        if !self.summary.added.is_empty() {
            let reader = vfs.disk_reader();
            self.summary
                .added
                .retain(|&file| layout.admits(vfs.file_path(file), &reader));
        }
        sync_workspace(db, vfs, layout, &self.summary);
        self.summary
    }
}

/// Translates `ChangePipeline::process`/`drain` output into Salsa input mutations,
/// keeping the [`Workspace`](vlie_salsa::Workspace) file list in sync with files created/deleted on disk.
///
/// `db` must already have a [`Workspace`](vlie_salsa::Workspace) set (via [`crate::bootstrap_workspace`]) —
/// this function updates that existing input rather than creating a new one, so the
/// dependent query graph only re-runs for the workspace's actual changed dependencies.
///
/// A change to a file several compilations compile reaches each of its views
/// in `vfs` too (ADR-0437). A file created that the database doesn't hold
/// first gets the views and records `layout` gives a file at its path, so
/// it belongs to every compilation that compiles it (REQ-9906).
pub fn apply_validated_changes(
    db: &mut VlieDatabase,
    vfs: &mut vlie_vfs::Vfs,
    layout: &SourceLayout,
    changes: Vec<ValidatedChange>,
) -> ChangeSummary {
    let reader = vfs.disk_reader();
    let changes: Vec<_> = changes
        .into_iter()
        .filter(|change| {
            change.kind != ChangeKind::Created
                || vfs.has_overlay(change.file)
                || layout.admits(vfs.file_path(change.file), &reader)
        })
        .collect();
    for change in &changes {
        if change.kind == ChangeKind::Created
            && db.lookup_file(change.file).is_none()
            && layout.admits(vfs.file_path(change.file), &reader)
        {
            place_new_file(db, vfs, layout, change.file);
        }
    }
    PendingChanges::prepare(db, vfs, changes).apply(db, vfs, layout)
}

fn sync_workspace(
    db: &mut VlieDatabase,
    vfs: &vlie_vfs::Vfs,
    layout: &SourceLayout,
    summary: &ChangeSummary,
) {
    if summary.added.is_empty() && summary.removed.is_empty() {
        return;
    }
    let Some(workspace) = db.workspace() else {
        return;
    };
    let removed: FxHashSet<FileId> = summary.removed.iter().copied().collect();
    let mut files: Vec<FileId> = workspace
        .files(db)
        .iter()
        .copied()
        .filter(|f| !removed.contains(f))
        .collect();
    // Keep the scan's order: when two files declare the same type the
    // earlier one wins (REQ-8540), and the next start must see the order
    // this one does (REQ-9895).
    layout.insert_files(vfs, &mut files, &summary.added);
    let updated: Arc<[FileId]> = files.into();
    if updated.as_ref() != workspace.files(db).as_ref() {
        workspace.set_files(db).to(updated);
    }
}

fn map_durability(durability: FileDurability) -> Durability {
    match durability {
        FileDurability::Low => Durability::LOW,
        FileDurability::Medium => Durability::MEDIUM,
        FileDurability::High => Durability::HIGH,
    }
}

/// Apply `changes` and bring the workspace's membership into line with a
/// discovery of `roots` when they may change it, in one call: the
/// synchronous form of [`apply_disk_changes`] followed by
/// [`reconcile_membership`], for a caller with no main loop to keep
/// responsive, such as `vlie check --watch`.
pub fn apply_watch_changes(
    db: &mut VlieDatabase,
    vfs: &mut Vfs,
    roots: &[PathBuf],
    changes: Vec<ValidatedChange>,
) -> ChangeSummary {
    let mut summary = apply_disk_changes(db, vfs, changes);
    if summary.needs_reconcile() {
        let discovery = Discovery::of(roots, &vfs.disk_reader());
        let reconciled = reconcile_membership(db, vfs, &discovery, &summary.arrived);
        summary.merge(reconciled);
    }
    summary
}

/// Translates `ChangePipeline::process`/`drain` output into Salsa input
/// mutations for the files the [`Workspace`](vlie_salsa::Workspace) holds.
///
/// `db` must already have a [`Workspace`](vlie_salsa::Workspace) set (via
/// [`crate::bootstrap_workspace`]). A file's last change in the batch wins,
/// so a rename chain that names one path twice applies its final text once.
/// Each change is classified by whether its file is in the workspace's file
/// list, not by the kind of event that reported it, nor by whether an
/// editor gave it a Salsa input of its own: a deletion removes the file and
/// each of its views, a member takes the new text with each of its views
/// (ADR-0437), and any other file is listed in
/// [`ChangeSummary::arrived`] for [`reconcile_membership`] to place.
pub fn apply_disk_changes(
    db: &mut VlieDatabase,
    vfs: &Vfs,
    changes: Vec<ValidatedChange>,
) -> ChangeSummary {
    if changes.is_empty() {
        return ChangeSummary::default();
    }
    let members: FxHashSet<FileId> = db
        .workspace()
        .map(|w| w.files(db).iter().copied().collect())
        .unwrap_or_default();
    let mut summary = ChangeSummary::default();
    let mut vfs_changes = Vec::with_capacity(changes.len());
    let mut edited: Vec<(FileId, ContentHash)> = Vec::new();

    for change in last_change_per_file(vfs, changes) {
        let durability = map_durability(change.durability);
        let file = vfs.file_of(change.file);
        let ids = vfs.ids_of(file);
        match change.kind {
            ChangeKind::Deleted => {
                for id in ids.into_iter().filter(|&id| db.lookup_file(id).is_some()) {
                    if members.contains(&id) {
                        summary.removed.push(id);
                    }
                    vfs_changes.push(VfsChange::delete(id));
                }
            }
            ChangeKind::Created | ChangeKind::Modified if members.contains(&file) => {
                edited.push((file, change.new_hash));
                for id in ids.into_iter().filter(|id| members.contains(id)) {
                    summary.modified.push(id);
                    vfs_changes.push(
                        VfsChange::modify(id, change.new_content.clone(), durability)
                            .decoded_from_disk(change.undecodable.clone()),
                    );
                }
            }
            ChangeKind::Created | ChangeKind::Modified => summary.arrived.push(file),
        }
    }

    summary.regrouped = regroups(db, vfs, &members, &edited);
    apply_vfs_changes(db, &vfs_changes);
    remove_members(db, &summary.removed);
    summary
}

/// Whether one of `edited`, the members that took new text with the hash of
/// each one's text, may form or break a group of byte-identical copies, of
/// which discovery keeps the first and leaves the rest out (REQ-7029): the
/// member kept a copy out, which its new text may bring back, or another
/// member holds the text it took, so discovery may leave one of the two out.
///
/// The hashes are of decoded text, as discovery's are, so two files with
/// different bytes that decode alike count as copies here and in discovery,
/// which leaves all but the first out (a file's undecodable bytes, which
/// discovery also compares, are the one difference this check can't see, and
/// so it may ask for a reconciliation that changes nothing).
fn regroups(
    db: &VlieDatabase,
    vfs: &Vfs,
    members: &FxHashSet<FileId>,
    edited: &[(FileId, ContentHash)],
) -> bool {
    if edited.is_empty() {
        return false;
    }
    let keeps_a_copy_out = db.workspace().is_some_and(|w| {
        let keepers = w.copy_keepers(db);
        edited.iter().any(|(file, _)| keepers.contains(file))
    });
    if keeps_a_copy_out {
        return true;
    }
    if let &[(file, hash)] = edited {
        return !hash.is_unknown()
            && members
                .iter()
                .any(|&id| id != file && vfs.file_of(id) == id && vfs.content_hash(id) == hash);
    }
    let mut target_hashes: FxHashMap<ContentHash, Option<FileId>> =
        FxHashMap::with_capacity_and_hasher(edited.len(), Default::default());
    for &(file, hash) in edited {
        if hash.is_unknown() {
            continue;
        }
        if let Some(prev) = target_hashes.insert(hash, Some(file))
            && prev != Some(file)
        {
            return true;
        }
    }
    members.iter().any(|&id| {
        vfs.file_of(id) == id
            && target_hashes
                .get(&vfs.content_hash(id))
                .is_some_and(|&editor| editor != Some(id))
    })
}

/// `changes` collapsed to one effective change per physical file, in the order
/// of each file's first change. A `Created` followed by `Modified` stays
/// `Created` with the latest text so a brand-new file is never lost.
fn last_change_per_file(vfs: &Vfs, changes: Vec<ValidatedChange>) -> Vec<ValidatedChange> {
    let mut at: FxHashMap<FileId, usize> = FxHashMap::default();
    let mut out: Vec<ValidatedChange> = Vec::with_capacity(changes.len());
    for mut change in changes {
        let file = vfs.file_of(change.file);
        match at.get(&file) {
            Some(&index) => {
                if out[index].kind == ChangeKind::Created && change.kind == ChangeKind::Modified {
                    change.kind = ChangeKind::Created;
                }
                out[index] = change;
            }
            None => {
                at.insert(file, out.len());
                out.push(change);
            }
        }
    }
    out
}

/// Take `removed` out of the workspace's file list, keeping the order of
/// the rest (REQ-8540).
pub(crate) fn remove_members(db: &mut VlieDatabase, removed: &[FileId]) {
    if removed.is_empty() {
        return;
    }
    let Some(workspace) = db.workspace() else {
        return;
    };
    let removed: FxHashSet<FileId> = removed.iter().copied().collect();
    let kept: Arc<[FileId]> = workspace
        .files(db)
        .iter()
        .copied()
        .filter(|f| !removed.contains(f))
        .collect();
    workspace.set_files(db).to(kept);
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_salsa::VlieDatabase;
    use vlie_vfs::{ChangeEvent, ChangePipeline, RawFileEvent, SourceRootId, SourceRootRegistry};

    #[test]
    fn applies_creation_modification_and_deletion_and_syncs_workspace() {
        let tmp = tempfile::TempDir::new().unwrap();
        let kept_path = tmp.path().join("Kept.java");
        let deleted_path = tmp.path().join("Deleted.java");
        std::fs::write(&kept_path, "class Kept {}").unwrap();
        std::fs::write(&deleted_path, "class Deleted {}").unwrap();

        let mut db = VlieDatabase::new();
        let mut vfs = vlie_vfs::Vfs::new();
        let layout = crate::bootstrap_workspace(&mut db, &mut vfs, tmp.path()).layout;
        let kept_id = vfs.lookup(&kept_path).unwrap();
        let deleted_id = vfs.lookup(&deleted_path).unwrap();
        // Canonicalize while the files still exist: a watcher reports the canonical
        // path it was watching, but `Path::canonicalize` fails once a file is gone, so
        // a deletion event built from a non-canonical path would fail VFS lookup.
        let kept_path = kept_path.canonicalize().unwrap();
        let deleted_path = deleted_path.canonicalize().unwrap();

        let mut registry = SourceRootRegistry::new();
        registry.add(
            tmp.path().to_path_buf(),
            SourceRootId::new(0),
            FileDurability::Medium,
        );
        let (mut pipeline, _senders) = ChangePipeline::new(vfs, registry);

        // Modify an existing file, delete another, and create a new one.
        std::fs::write(&kept_path, "class Kept { int x; }").unwrap();
        std::fs::remove_file(&deleted_path).unwrap();
        let new_path = tmp.path().join("New.java");
        std::fs::write(&new_path, "class New {}").unwrap();

        pipeline.submit(ChangeEvent::Disk(RawFileEvent {
            path: kept_path,
            kind: ChangeKind::Modified,
        }));
        pipeline.submit(ChangeEvent::Disk(RawFileEvent {
            path: deleted_path,
            kind: ChangeKind::Deleted,
        }));
        pipeline.submit(ChangeEvent::Disk(RawFileEvent {
            path: new_path,
            kind: ChangeKind::Created,
        }));

        let changes = pipeline.drain();
        let summary = apply_validated_changes(&mut db, pipeline.vfs_mut(), &layout, changes);

        assert_eq!(summary.removed, vec![deleted_id]);
        assert_eq!(summary.added.len(), 1);
        let new_id = summary.added[0];

        // REQ-8540: the kept file stays ahead of the added one.
        let workspace = db.workspace().unwrap();
        assert_eq!(workspace.files(&db).as_ref(), [kept_id, new_id]);

        let kept_sf = db.lookup_file(kept_id).unwrap();
        assert_eq!(kept_sf.content(&db).as_ref(), "class Kept { int x; }");
        assert!(db.lookup_file(deleted_id).is_none());
    }

    /// REQ-9895, REQ-8540: a file created after the scan joins where the
    /// next scan lists it, and a file the scan excludes, such as build
    /// output or a build script, never joins.
    #[test]
    fn a_created_file_joins_in_scan_order_unless_the_scan_excludes_it() {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        std::fs::write(root.join("Z.java"), "class Z {}").unwrap();
        let mut db = VlieDatabase::new();
        let mut vfs = vlie_vfs::Vfs::new();
        let layout = crate::bootstrap_workspace(&mut db, &mut vfs, &root).layout;
        let z = vfs.lookup(&root.join("Z.java")).unwrap();

        let mut registry = SourceRootRegistry::new();
        registry.add(root.clone(), SourceRootId::new(0), FileDurability::Medium);
        let (mut pipeline, _senders) = ChangePipeline::new(vfs, registry);
        std::fs::create_dir(root.join("build")).unwrap();
        let created = [
            root.join("A.java"),
            root.join("build").join("Out.java"),
            root.join("build.gradle.kts"),
        ];
        for path in &created {
            std::fs::write(path, "class A {}").unwrap();
            pipeline.submit(ChangeEvent::Disk(RawFileEvent {
                path: path.clone(),
                kind: ChangeKind::Created,
            }));
        }
        let changes = pipeline.drain();
        let summary = apply_validated_changes(&mut db, pipeline.vfs_mut(), &layout, changes);
        let a = pipeline.vfs_mut().lookup(&created[0]).unwrap();
        assert_eq!(summary.added, [a]);
        assert_eq!(db.workspace().unwrap().files(&db).as_ref(), [a, z]);

        // A fresh scan agrees on both the files and their order.
        let mut fresh = VlieDatabase::new();
        let mut vfs = vlie_vfs::Vfs::new();
        crate::bootstrap_workspace(&mut fresh, &mut vfs, &root);
        let paths: Vec<_> = fresh
            .workspace()
            .unwrap()
            .files(&fresh)
            .iter()
            .map(|&f| vfs.file_path(f).to_path_buf())
            .collect();
        assert_eq!(paths, [root.join("A.java"), root.join("Z.java")]);
    }

    #[test]
    fn pending_changes_writes_only_when_primary_view_or_workspace_differs() {
        let tmp = tempfile::TempDir::new().unwrap();
        let path = tmp.path().join("A.java");
        std::fs::write(&path, "class A {}").unwrap();

        let mut db = VlieDatabase::new();
        let mut vfs = vlie_vfs::Vfs::new();
        let layout = crate::bootstrap_workspace(&mut db, &mut vfs, tmp.path()).layout;
        let primary = vfs.lookup(&path).unwrap();
        let view = vfs.add_view(primary);
        let create_view = VfsChange::create(
            view,
            Arc::from("class A {}"),
            vlie_common::Language::Java,
            path.to_string_lossy().as_ref().into(),
            Durability::MEDIUM,
        );
        apply_vfs_changes(&mut db, &[create_view]);

        let make_change = |kind: ChangeKind, text: &str| ValidatedChange {
            file: primary,
            new_content: Arc::from(text),
            new_hash: vlie_common::ContentHash::of(text),
            kind,
            language: vlie_vfs::FileLanguage::Java,
            path: path.to_string_lossy().as_ref().into(),
            durability: FileDurability::Medium,
            undecodable: None,
        };

        // Unchanged primary and view write nothing.
        let same = PendingChanges::prepare(
            &db,
            &vfs,
            vec![make_change(ChangeKind::Modified, "class A {}")],
        );
        assert!(!same.writes(&db));

        // Changing only the secondary view makes the batch write.
        let stale_view = VfsChange::modify(view, Arc::from("class Old {}"), Durability::MEDIUM);
        apply_vfs_changes(&mut db, &[stale_view]);
        let repair_view = PendingChanges::prepare(
            &db,
            &vfs,
            vec![make_change(ChangeKind::Modified, "class A {}")],
        );
        assert!(repair_view.writes(&db));
        repair_view.apply(&mut db, &vfs, &layout);
        assert_eq!(
            db.lookup_file(view).unwrap().content(&db).as_ref(),
            "class A {}"
        );

        // Deleting writes once; a duplicate delete writes nothing.
        let delete = PendingChanges::prepare(&db, &vfs, vec![make_change(ChangeKind::Deleted, "")]);
        assert!(delete.writes(&db));
        delete.apply(&mut db, &vfs, &layout);
        let duplicate_delete =
            PendingChanges::prepare(&db, &vfs, vec![make_change(ChangeKind::Deleted, "")]);
        assert!(!duplicate_delete.writes(&db));
    }

    /// REQ-8259, REQ-1097: `Vfs::notify_disk_change` -> `submit` -> `drain` ->
    /// `apply_validated_changes` removes the deleted file from VFS, Salsa, and
    /// `Workspace::files` exactly once, and a repeat notification deduplicates.
    #[test]
    fn notify_submit_drain_apply_deletes_once_and_deduplicates_repeat() {
        let tmp = tempfile::TempDir::new().unwrap();
        let path = tmp.path().join("Gone.java");
        std::fs::write(&path, "class Gone {}").unwrap();

        let mut db = VlieDatabase::new();
        let mut vfs = vlie_vfs::Vfs::new();
        let layout = crate::bootstrap_workspace(&mut db, &mut vfs, tmp.path()).layout;
        let id = vfs.lookup(&path).unwrap();
        let canonical = path.canonicalize().unwrap();

        let mut registry = SourceRootRegistry::new();
        registry.add(
            tmp.path().to_path_buf(),
            SourceRootId::new(0),
            FileDurability::Medium,
        );
        let (mut pipeline, _senders) = ChangePipeline::new(vfs, registry);

        std::fs::remove_file(&canonical).unwrap();
        let first = pipeline
            .vfs_mut()
            .notify_disk_change(&canonical, ChangeKind::Deleted)
            .expect("first delete emits disk event");
        pipeline.submit(first);
        let changes = pipeline.drain();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].kind, ChangeKind::Deleted);
        let summary = apply_validated_changes(&mut db, pipeline.vfs_mut(), &layout, changes);
        assert_eq!(summary.removed, vec![id]);
        assert!(pipeline.vfs().is_deleted(id));
        assert!(db.lookup_file(id).is_none());
        assert!(db.workspace().unwrap().files(&db).is_empty());

        // A second notify -> submit -> drain -> apply is deduplicated.
        if let Some(second) = pipeline
            .vfs_mut()
            .notify_disk_change(&canonical, ChangeKind::Deleted)
        {
            pipeline.submit(second);
        }
        let repeat_changes = pipeline.drain();
        assert!(repeat_changes.is_empty());
        let repeat_summary =
            apply_validated_changes(&mut db, pipeline.vfs_mut(), &layout, repeat_changes);
        assert!(repeat_summary.removed.is_empty());
    }

    /// REQ-9906: deleting and recreating a shared source restores every
    /// compilation view in Salsa and `Workspace::files`.
    #[test]
    fn deleted_shared_source_recreation_restores_all_views() {
        let tmp = tempfile::TempDir::new().unwrap();
        let shared = tmp.path().join("Shared.java");
        std::fs::write(&shared, "class Shared { int a; }").unwrap();

        let mut db = VlieDatabase::new();
        let mut vfs = vlie_vfs::Vfs::new();
        let layout = crate::bootstrap_workspace(&mut db, &mut vfs, tmp.path()).layout;
        let primary = vfs.lookup(&shared).unwrap();
        let secondary = vfs.add_view(primary);
        let path = vlie_common::logical_path(vfs.file_path(primary));

        // Seed the secondary view in Salsa and Workspace::files, as bootstrap does
        // for a source root shared across two compilations.
        apply_vfs_changes(
            &mut db,
            &[VfsChange::create(
                secondary,
                vfs.content(secondary),
                vlie_salsa::Language::Java,
                path.clone(),
                Durability::MEDIUM,
            )],
        );
        let ws = db.workspace().unwrap();
        ws.set_files(&mut db).to(Arc::from([primary, secondary]));

        let delete = ValidatedChange {
            file: primary,
            new_content: Arc::from(""),
            new_hash: vlie_common::ContentHash::UNKNOWN,
            kind: ChangeKind::Deleted,
            language: vlie_vfs::FileLanguage::Java,
            path: path.clone(),
            durability: FileDurability::Medium,
            undecodable: None,
        };
        let removed = apply_validated_changes(&mut db, &mut vfs, &layout, vec![delete]);
        assert_eq!(removed.removed, vec![primary, secondary]);
        assert!(db.lookup_file(primary).is_none());
        assert!(db.lookup_file(secondary).is_none());
        assert!(db.workspace().unwrap().files(&db).is_empty());

        let recreate = ValidatedChange {
            file: primary,
            new_content: Arc::from("class Shared { int b; }"),
            new_hash: vlie_common::ContentHash::of("class Shared { int b; }"),
            kind: ChangeKind::Created,
            language: vlie_vfs::FileLanguage::Java,
            path,
            durability: FileDurability::Medium,
            undecodable: None,
        };
        let added = apply_validated_changes(&mut db, &mut vfs, &layout, vec![recreate]);
        assert_eq!(added.added, vec![primary, secondary]);
        assert_eq!(
            db.lookup_file(primary).unwrap().content(&db).as_ref(),
            "class Shared { int b; }"
        );
        assert_eq!(
            db.lookup_file(secondary).unwrap().content(&db).as_ref(),
            "class Shared { int b; }"
        );
        assert_eq!(
            db.workspace().unwrap().files(&db).as_ref(),
            [primary, secondary]
        );
    }

    #[test]
    fn coalesced_create_then_delete_leaves_no_dangling_file_id_and_merge_clears_regrouped() {
        let tmp = tempfile::TempDir::new().unwrap();
        let path = tmp.path().join("Transient.java");
        std::fs::write(&path, "class Transient {}").unwrap();

        let mut db = VlieDatabase::new();
        let mut vfs = vlie_vfs::Vfs::new();
        let layout = crate::bootstrap_workspace(&mut db, &mut vfs, tmp.path()).layout;

        let new_path = tmp.path().join("Gone.java");
        let id = vfs.intern_file(new_path.clone(), vlie_vfs::FileLanguage::Java);
        let logical = vlie_common::logical_path(&new_path);
        let created = ValidatedChange {
            file: id,
            new_content: Arc::from("class Gone {}"),
            new_hash: vlie_common::ContentHash::of("class Gone {}"),
            kind: ChangeKind::Created,
            language: vlie_vfs::FileLanguage::Java,
            path: logical.clone(),
            durability: FileDurability::Medium,
            undecodable: None,
        };
        let deleted = ValidatedChange {
            file: id,
            new_content: Arc::from(""),
            new_hash: vlie_common::ContentHash::UNKNOWN,
            kind: ChangeKind::Deleted,
            language: vlie_vfs::FileLanguage::Java,
            path: logical,
            durability: FileDurability::Medium,
            undecodable: None,
        };
        let summary = apply_validated_changes(&mut db, &mut vfs, &layout, vec![created, deleted]);
        assert!(summary.added.is_empty(), "{summary:?}");
        assert!(db.lookup_file(id).is_none());
        assert!(!db.workspace().unwrap().files(&db).contains(&id));

        // Created followed by Modified in the same batch must stay Created with
        // the latest text so the brand-new file is not dropped.
        let new_path2 = tmp.path().join("src/NewThenEdited.java");
        let id2 = vfs.intern_file(new_path2.clone(), vlie_vfs::FileLanguage::Java);
        let logical2 = vlie_common::logical_path(&new_path2);
        let created2 = ValidatedChange {
            file: id2,
            new_content: Arc::from("class NewThenEdited { int v = 1; }"),
            new_hash: vlie_common::ContentHash::of("class NewThenEdited { int v = 1; }"),
            kind: ChangeKind::Created,
            language: vlie_vfs::FileLanguage::Java,
            path: logical2.clone(),
            durability: FileDurability::Medium,
            undecodable: None,
        };
        let modified2 = ValidatedChange {
            file: id2,
            new_content: Arc::from("class NewThenEdited { int v = 2; }"),
            new_hash: vlie_common::ContentHash::of("class NewThenEdited { int v = 2; }"),
            kind: ChangeKind::Modified,
            language: vlie_vfs::FileLanguage::Java,
            path: logical2,
            durability: FileDurability::Medium,
            undecodable: None,
        };
        let summary2 =
            apply_validated_changes(&mut db, &mut vfs, &layout, vec![created2, modified2]);
        assert_eq!(summary2.added, vec![id2]);
        assert_eq!(
            db.lookup_file(id2).unwrap().content(&db).as_ref(),
            "class NewThenEdited { int v = 2; }"
        );
        assert!(db.workspace().unwrap().files(&db).contains(&id2));

        let mut first = ChangeSummary {
            regrouped: true,
            ..ChangeSummary::default()
        };
        first.merge(ChangeSummary::default());
        assert!(!first.regrouped);
    }
}
