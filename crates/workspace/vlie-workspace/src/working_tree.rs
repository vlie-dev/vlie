// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Disk-backed working-tree snapshots for zero-copy sharing with read-only
//! ref overlays.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_core::{ContentHash, Undecodable};
use vlie_salsa::{Db, VlieDatabase};
use vlie_vfs::{SourceEncoding, Vfs};

/// A disk-backed working-tree file whose text and shared artifacts can be
/// reused zero-copy by a read-only ref overlay.
#[derive(Clone)]
pub struct SharedWorkingFile {
    /// Decoded UTF-8 text shared via `Arc<str>`.
    pub content: Arc<str>,
    /// Content hash of `content`.
    pub hash: ContentHash,
    /// Undecodable byte record produced when decoding with `encoding`.
    pub undecodable: Option<Arc<Undecodable>>,
    /// Source encoding that decoded `content`.
    pub encoding: SourceEncoding,
    /// Optional shared-content handle (reusing in-memory item trees and filters).
    pub shared: Option<vlie_salsa::SharedContent>,
}

/// Snapshot of disk-backed working-tree source files, excluding any file with
/// an active editor overlay.
#[derive(Clone, Default)]
pub struct WorkingTreeSnapshot {
    files: FxHashMap<PathBuf, SharedWorkingFile>,
}

impl WorkingTreeSnapshot {
    /// Capture disk-backed source files from an already-loaded workspace `db`
    /// and `vfs`. Files with active editor overlays, unloaded lazy texts, or
    /// stale on-disk content (as detected by [`vlie_vfs::scan_known_files_with_errors`],
    /// including same-timestamp edits per `REQ-0766`) are skipped so unsaved
    /// buffers and outdated retained-session texts never leak into a ref
    /// overlay.
    #[must_use]
    pub fn from_workspace(db: &VlieDatabase, vfs: &Vfs) -> Self {
        let Some(workspace) = db.workspace() else {
            return Self::default();
        };
        let scan_snapshot = vfs.snapshot_for_scanner();
        let scan = vlie_vfs::scan_known_files_with_errors(&scan_snapshot);
        let stale: FxHashSet<PathBuf> = scan
            .events
            .into_iter()
            .map(|event| event.path)
            .chain(scan.unread)
            .collect();
        let reader = vfs.disk_reader();
        let mut files = FxHashMap::default();
        for &file_id in workspace.files(db).iter() {
            let primary = vfs.file_of(file_id);
            if vfs.has_overlay(primary) || !vfs.has_loaded_text(primary) {
                continue;
            }
            let path = vfs.file_path(primary).to_path_buf();
            if stale.contains(&path) || files.contains_key(&path) {
                continue;
            }
            let Some(sf) = db.lookup_file(primary) else {
                continue;
            };
            let encoding = reader.encoding_for(&path);
            files.insert(
                path,
                SharedWorkingFile {
                    content: Arc::clone(sf.content(db)),
                    hash: sf.content_hash(db),
                    undecodable: sf.undecodable(db),
                    encoding,
                    shared: sf.shared(db),
                },
            );
        }
        Self { files }
    }

    /// Look up a captured disk-backed working-tree file by canonical path.
    #[must_use]
    pub fn get(&self, path: &Path) -> Option<&SharedWorkingFile> {
        self.files.get(path)
    }
}
