// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Writing the indexes the workspace stores lack back to them, after a
//! usage collection and at shutdown (REQ-9909).

use std::path::PathBuf;
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use salsa::Database as _;
use vlie_core::{ContentHash, FileId, Language};
use vlie_ide_invalidation::DeclarationHash;
use vlie_item_tree::persist::{BATCH_FILES, Batch, CheckoutStore, StoreEntry, StoredIndex};
use vlie_salsa::{SourceFile, UsageCounts, VlieDatabase};
use vlie_store::StoreError;
use vlie_vfs::{DiskRead, DiskReader};

use super::permits::Permits;
use super::turns::{Access, Turns};
use super::{Refreshed, UsageCollected};
use crate::executor::Snapshots;
use crate::server::ServerState;

/// One view of an open document, as a snapshot had it.
struct Buffer {
    id: FileId,
    language: Language,
    entry: StoreEntry,
}

/// One file of a folder, as a snapshot had it.
struct Member {
    id: FileId,
    entry: StoreEntry,
    /// Whether the file's handle names every table for its content, so that
    /// only a write to the store can stale it.
    attached: bool,
}

/// What a write needs of the database before it goes to the disk.
struct Prepared {
    /// The views of each open document, by its place in the overlays.
    buffers: Vec<Vec<Buffer>>,
    /// The files of each folder, by its place in the stores.
    folders: Vec<Vec<Member>>,
}

/// The open documents whose text isn't the saved one.
#[derive(Default)]
struct Unsaved {
    /// The saved content of each view, or `None` where the disk holds none.
    ids: FxHashMap<FileId, Option<ContentHash>>,
    /// What each one's saved text declares, or `None` for one with no
    /// readable text on disk.
    declarations: Vec<(FileId, Option<DeclarationHash>)>,
}

impl Unsaved {
    /// What each of `members` holds on disk.
    fn saved(&self, members: &[Member]) -> Vec<StoreEntry> {
        members
            .iter()
            .filter_map(|member| {
                let mut entry = member.entry.clone();
                if let Some(saved) = self.ids.get(&member.id) {
                    entry.content_hash = (*saved)?;
                }
                Some(entry)
            })
            .collect()
    }

    /// Whether every unsaved buffer declares what its saved text does, so
    /// the workspace declaration fingerprint is the one the saved files
    /// alone give, which the next start computes.
    fn declares_as_saved(&self, db: &VlieDatabase) -> bool {
        self.declarations.iter().all(|&(id, saved)| {
            db.lookup_file(id).is_some_and(|file| {
                saved
                    == Some(vlie_ide_invalidation::declarations::file_declaration_hash(
                        db, file,
                    ))
            })
        })
    }
}

/// The ordered live IDs and store a worker reads, without the writer's
/// membership index.
struct FolderSnapshot {
    store: Arc<CheckoutStore>,
    files: Vec<FileId>,
}

/// Folder membership and editor overlays for a write on the analysis pool.
/// The main loop supplies paths and IDs. Only the worker reads disk and Salsa.
pub struct IndexWrite {
    stores: Vec<FolderSnapshot>,
    reader: DiskReader,
    overlays: Vec<(PathBuf, Vec<FileId>)>,
    permits: Permits,
    turns: Arc<Turns>,
}

impl IndexWrite {
    pub fn new(state: &ServerState) -> Self {
        Self {
            // The main loop can install another scan while this job runs.
            stores: state
                .workspace
                .usages
                .stores
                .iter()
                .map(|folder| FolderSnapshot {
                    store: folder.store.clone(),
                    files: folder.files.iter().copied().collect(),
                })
                .collect(),
            permits: Permits::new(state.workspace.usages.local_gate.clone(), &state.roots),
            turns: state.workspace.usages.turns.clone(),
            reader: state.workspace.vfs.disk_reader(),
            overlays: state
                .workspace
                .vfs
                .overlay_files()
                .map(|file| {
                    (
                        state.workspace.vfs.file_path(file).to_path_buf(),
                        state.workspace.vfs.ids_of(file),
                    )
                })
                .collect(),
        }
    }

    /// Collect counts and persist indexes, or `None` when a change ended the
    /// run. The run holds the workspace's permits from before its first query
    /// to its end (REQ-0773).
    ///
    /// # Errors
    ///
    /// Returns `Err` when a permit's lock file can't be opened or locked.
    pub(super) fn collect(
        &self,
        snapshots: &mut Snapshots,
    ) -> Option<std::io::Result<UsageCollected>> {
        let mut access = Access::new(snapshots, &self.turns);
        let started = access.read(|db| {
            let held = self.permits.hold(db)?;
            Ok((held, self.count(db), self.prepare(db)))
        })?;
        let (_held, counts, prepared) = match started {
            Ok(started) => started,
            Err(error) => return Some(Err(error)),
        };
        let rewritten = self.write(&mut access, &prepared)?;
        let refreshed = self.refreshed(prepared, &rewritten);
        Some(Ok(UsageCollected {
            counts: Arc::new(counts),
            refreshed,
            revision: access.revision()?,
        }))
    }

    /// Write what the stores lack, or `None` when a change ended the run,
    /// even one that came during its last write.
    pub fn persist(&self, snapshots: &mut Snapshots) -> Option<()> {
        let mut access = Access::new(snapshots, &self.turns);
        let prepared = access.read(|db| self.prepare(db))?;
        self.write(&mut access, &prepared)?;
        access.revision().map(|_| ())
    }

    /// The usage counts of `db`, with the lists of the open files resolved.
    pub(super) fn count(&self, db: &VlieDatabase) -> UsageCounts {
        // Subtype warmup walks every item tree. Keep fully persisted
        // workspaces lazy until a hierarchy request actually needs them.
        if self.stores.is_empty()
            || self.stores.iter().any(|folder| {
                folder.files.iter().any(|&id| {
                    db.lookup_file(id)
                        .is_some_and(|file| file.persisted(db).is_none())
                })
            })
        {
            vlie_ide_symbol_queries::hierarchy::warm_subtypes(db);
        }
        let open = self.open_views();
        vlie_ide_symbol_queries::usages::usage_counts_for(db, |file| {
            open.contains(&file.file_id(db))
        })
    }

    fn open_views(&self) -> FxHashSet<FileId> {
        self.overlays
            .iter()
            .flat_map(|(_, views)| views.iter().copied())
            .collect()
    }

    /// What `db` tells the write: the open documents' views and the folders'
    /// files.
    fn prepare(&self, db: &VlieDatabase) -> Prepared {
        let content = vlie_ide_workspace_indexes::content_indexes();
        let open = self.open_views();
        let attached = |id: FileId, file: SourceFile, entry: &StoreEntry| {
            file.persisted(db).is_some_and(|handle| {
                handle.content_hash == entry.content_hash
                    && content
                        .iter()
                        .all(|index| handle.has_table(index.table().bit()))
                    && (!open.contains(&id) || handle.has_table(vlie_store::Table::Usage.bit()))
            })
        };
        let buffer = |&id: &FileId| {
            let file = db.lookup_file(id)?;
            Some(Buffer {
                id,
                language: file.language(db),
                entry: StoreEntry::of(db, file),
            })
        };
        let member = |&id: &FileId| {
            // An edit waits for this pass over the workspace otherwise.
            db.unwind_if_revision_cancelled();
            let file = db.lookup_file(id)?;
            let entry = StoreEntry::of(db, file);
            Some(Member {
                id,
                attached: attached(id, file, &entry),
                entry,
            })
        };
        Prepared {
            buffers: self
                .overlays
                .iter()
                .map(|(_, views)| views.iter().filter_map(buffer).collect())
                .collect(),
            folders: self
                .stores
                .iter()
                .map(|folder| folder.files.iter().filter_map(member).collect())
                .collect(),
        }
    }

    /// Compare each open document in `buffers` with its text on disk.
    fn unsaved(&self, buffers: &[Vec<Buffer>]) -> Unsaved {
        let mut unsaved = Unsaved::default();
        for ((path, _), views) in self.overlays.iter().zip(buffers) {
            let saved = match self.reader.read(path) {
                Ok(DiskRead::Loaded { hash, content, .. }) => Some((hash, content)),
                _ => None,
            };
            for view in views {
                if saved
                    .as_ref()
                    .is_some_and(|(hash, _)| *hash == view.entry.content_hash)
                {
                    continue;
                }
                unsaved
                    .ids
                    .insert(view.id, saved.as_ref().map(|(hash, _)| *hash));
                let declarations = saved.as_ref().map(|(_, text)| {
                    vlie_ide_invalidation::declarations::declaration_hash_of_text(
                        &view.entry.path,
                        text,
                        view.language,
                    )
                });
                unsaved.declarations.push((view.id, declarations));
            }
        }
        unsaved
    }

    /// Record the saved files each folder holds, write the values the stores
    /// lack of them, and run the stores' daily maintenance. Returns the files
    /// whose values it wrote, or `None` when a change ended the run.
    fn write(&self, access: &mut Access<'_>, prepared: &Prepared) -> Option<FxHashSet<FileId>> {
        let unsaved = self.unsaved(&prepared.buffers);
        let open: Vec<&Buffer> = prepared
            .buffers
            .iter()
            .flatten()
            .filter(|view| !unsaved.ids.contains_key(&view.id))
            .collect();
        let mut rewritten = FxHashSet::default();
        for (folder, members) in self.stores.iter().zip(&prepared.folders) {
            // The database holds no input for a file that left the workspace,
            // so what it held is given up here, while the session runs.
            access.hold(&folder.store, &unsaved.saved(members))?;
            let mut write = FolderWrite {
                access: &mut *access,
                store: &folder.store,
                rewritten: &mut rewritten,
            };
            match write.folder(members, &unsaved, &open)? {
                Ok(written) => tracing::debug!(written, "workspace indexes flushed"),
                Err(error) => tracing::warn!(%error, "workspace index flush failed"),
            }
            access.reclaim_if_due(&folder.store);
        }
        Some(rewritten)
    }

    /// Probe each folder's store for the files whose handle missed a table
    /// or whose values the run wrote, on the job's thread, so the main loop
    /// only attaches the result (REQ-6049).
    fn refreshed(&self, prepared: Prepared, rewritten: &FxHashSet<FileId>) -> Vec<Refreshed> {
        let indexes = vlie_ide_workspace_indexes::workspace_indexes();
        self.stores
            .iter()
            .zip(prepared.folders)
            .map(|(folder, members)| {
                let stale: Vec<Member> = members
                    .into_iter()
                    .filter(|member| !member.attached || rewritten.contains(&member.id))
                    .collect();
                let entries: Vec<StoreEntry> =
                    stale.iter().map(|member| member.entry.clone()).collect();
                Refreshed {
                    store: folder.store.clone(),
                    files: stale
                        .iter()
                        .map(|member| (member.id, rewritten.contains(&member.id)))
                        .collect(),
                    presence: vlie_item_tree::persist::probe_paths(
                        &folder.store,
                        &entries,
                        &indexes,
                    ),
                }
            })
            .collect()
    }
}

/// The write to one folder's store.
struct FolderWrite<'r, 'a> {
    access: &'r mut Access<'a>,
    store: &'r CheckoutStore,
    rewritten: &'r mut FxHashSet<FileId>,
}

impl FolderWrite<'_, '_> {
    /// Write what the store lacks of the folder's saved files, and the usage
    /// lists of `open`, the open documents whose text is saved. Returns how
    /// many values it wrote, or `None` when a change ended the run.
    ///
    /// The store is asked about every file, whatever its handle says. The
    /// handle tells what a past probe found, and a reclaim can have removed
    /// that since.
    fn folder(
        &mut self,
        members: &[Member],
        unsaved: &Unsaved,
        open: &[&Buffer],
    ) -> Option<Result<usize, StoreError>> {
        let saved: Vec<_> = members
            .iter()
            .filter(|member| !unsaved.ids.contains_key(&member.id))
            .map(|member| (member.id, member.entry.clone()))
            .collect();
        let content = vlie_ide_workspace_indexes::content_indexes();
        let mut written = 0;
        for chunk in saved.chunks(BATCH_FILES) {
            match self.batch(chunk, &content, |_| true)? {
                Ok(values) => written += values,
                Err(error) => return Some(Err(error)),
            }
        }
        // A usage list depends on more than its file's text, so each open
        // file's is checked on the database although the store may hold one.
        let ids: FxHashSet<FileId> = members.iter().map(|member| member.id).collect();
        let listed: Vec<_> = open
            .iter()
            .filter(|view| ids.contains(&view.id))
            .map(|view| (view.id, view.entry.clone()))
            .collect();
        let usage = [vlie_item_tree::persist::erased::<
            vlie_ide_symbol_queries::usages::UsageIndex,
        >()];
        for chunk in listed.chunks(BATCH_FILES) {
            match self.batch(chunk, &usage, |db| unsaved.declares_as_saved(db))? {
                Ok(values) => written += values,
                Err(error) => return Some(Err(error)),
            }
        }
        Some(Ok(written))
    }

    /// Write the values of `indexes` the store lacks for `files`, if `holds`
    /// says the database's values are the saved files'.
    fn batch(
        &mut self,
        files: &[(FileId, StoreEntry)],
        indexes: &[&dyn StoredIndex],
        holds: impl FnOnce(&VlieDatabase) -> bool,
    ) -> Option<Result<usize, StoreError>> {
        let mut batch = Batch::new(files.to_vec());
        if !self.access.probe(self.store, &mut batch, indexes) {
            return Some(Ok(0));
        }
        let fresh = self.access.read_again(|db| {
            if holds(db) {
                batch.encode(db, self.store, indexes)
            } else {
                Ok(Vec::new())
            }
        })?;
        let fresh = match fresh {
            Ok(fresh) => fresh,
            Err(error) => return Some(Err(error)),
        };
        let written = self.access.write(self.store, &batch, &fresh)?;
        if written.is_ok() {
            self.rewritten
                .extend(fresh.iter().map(|value| value.file()));
        }
        Some(written)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_salsa::{Durability, VfsChange, Workspace, apply_vfs_changes};
    use vlie_vfs::FileLanguage;

    #[test]
    fn unsaved_declarations_resolve_the_view_in_the_current_storage() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("A.java");
        std::fs::write(&path, "class A { int value() { return 1; } }").unwrap();
        let overlay = "class A { int value() { return 2; } }";
        let mut state = ServerState::for_test();
        let id = state.workspace.vfs.intern_file(&path, FileLanguage::Java);
        state.workspace.vfs.set_overlay(id, overlay);
        let db = &mut state.workspace.db;
        let workspace = Workspace::new(db, Arc::from([id]));
        db.set_workspace_handle(workspace);
        apply_vfs_changes(
            db,
            &[VfsChange::create(
                id,
                overlay.into(),
                Language::Java,
                vlie_core::logical_path(&path),
                Durability::LOW,
            )],
        );
        let write = IndexWrite::new(&state);
        let prepared = write.prepare(&state.workspace.db);
        let unsaved = write.unsaved(&prepared.buffers);
        assert_eq!(unsaved.ids.len(), 1);
        assert!(unsaved.declares_as_saved(&state.workspace.db));

        crate::idle::rebuild(&mut state);
        assert!(unsaved.declares_as_saved(&state.workspace.db));
    }
}
