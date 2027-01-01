// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Validate source replay against the current compilation membership.

use std::path::{Path, PathBuf};
use vlie_salsa::{Db as _, VlieDatabase};
use vlie_vfs::{ChangeKind, DiskValidation, FileDurability, RawFileEvent, ValidatedChange, Vfs};

/// Reread reports that preceded installation of the workspace scan.
pub fn validate_replay(
    db: &VlieDatabase,
    vfs: &mut Vfs,
    events: &[RawFileEvent],
) -> DiskValidation {
    let mut validated = vfs.validate_disk_events(events, |_| FileDurability::Medium);
    // The scan may have changed compilation membership between the original
    // event and this reread, even if the VFS already contains the disk text.
    let mut reported: rustc_hash::FxHashSet<_> =
        validated.changes.iter().map(|change| change.file).collect();
    let unread: rustc_hash::FxHashSet<&Path> =
        validated.unread.iter().map(PathBuf::as_path).collect();
    let workspace_files: Option<rustc_hash::FxHashSet<vlie_core::FileId>> = db
        .workspace()
        .map(|w| w.files(db).iter().copied().collect());
    let missing_from_db_or_workspace = |file: vlie_core::FileId| {
        vfs.ids_of(file).into_iter().any(|id| {
            db.lookup_file(id).is_none()
                || workspace_files
                    .as_ref()
                    .is_some_and(|files| !files.contains(&id))
        })
    };
    let reader = vfs.disk_reader();
    for event in events {
        let Some(file) = vfs.lookup(&event.path) else {
            continue;
        };
        let canonical = vfs.file_path(file);
        if reported.contains(&file)
            || unread.contains(canonical)
            || event.kind == ChangeKind::Deleted
            || !reader.admits_path(canonical)
            || vfs.has_overlay(file)
            || vfs.is_deleted(file)
            || !missing_from_db_or_workspace(file)
        {
            continue;
        }
        if let Some(content) = vfs.disk_content(file) {
            reported.insert(file);
            validated.changes.push(ValidatedChange {
                file,
                new_content: content,
                new_hash: vfs.content_hash(file),
                kind: ChangeKind::Created,
                language: vfs.language(file),
                path: vlie_core::logical_path(vfs.file_path(file)),
                durability: FileDurability::Medium,
                undecodable: vfs.undecodable(file),
            });
        }
    }
    for change in &mut validated.changes {
        if change.kind != ChangeKind::Deleted && missing_from_db_or_workspace(change.file) {
            change.kind = ChangeKind::Created;
        }
    }
    validated
}
