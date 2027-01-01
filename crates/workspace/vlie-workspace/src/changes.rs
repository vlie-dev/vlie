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
