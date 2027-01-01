// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! VFS bridge: apply VFS changes to the database.

use std::sync::Arc;

use salsa::{Durability, Setter};
use smol_str::SmolStr;
use vlie_core::{ContentHash, FileId, Undecodable};

use crate::{Db, Language, LazyText, SourceText, inputs};

#[derive(Clone)]
pub enum VfsChange {
    Create {
        file_id: FileId,
        content: Arc<str>,
        language: Language,
        /// Logical workspace path (see [`inputs::SourceFile::path`]); drives
        /// source-root / module attribution. May be empty for synthetic files.
        path: SmolStr,
        durability: Durability,
        /// The byte sequences `content`'s encoding couldn't map (see
        /// [`inputs::SourceFile::undecodable`]).
        undecodable: Option<Arc<Undecodable>>,
    },
    CreateLazy {
        file_id: FileId,
        /// Shared on-demand text handle carrying its known expected hash.
        lazy: LazyText,
        language: Language,
        /// Logical workspace path (see [`crate::SourceFile::path`]).
        path: SmolStr,
        durability: Durability,
    },
    Modify {
        file_id: FileId,
        content: Arc<str>,
        /// If `Some`, also updates the file's language (e.g. on rename from .java to .kt).
        new_language: Option<Language>,
        durability: Durability,
        /// The byte sequences `content`'s encoding couldn't map.
        undecodable: Option<Arc<Undecodable>>,
    },
    Delete {
        file_id: FileId,
    },
}

impl std::fmt::Debug for VfsChange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Create {
                file_id,
                content,
                language,
                path,
                durability,
                undecodable,
            } => f
                .debug_struct("Create")
                .field("file_id", file_id)
                .field("content_len", &content.len())
                .field("language", language)
                .field("path", path)
                .field("durability", durability)
                .field("undecodable", &undecodable.is_some())
                .finish(),
            Self::CreateLazy {
                file_id,
                lazy,
                language,
                path,
                durability,
            } => f
                .debug_struct("CreateLazy")
                .field("file_id", file_id)
                .field("lazy", lazy)
                .field("language", language)
                .field("path", path)
                .field("durability", durability)
                .finish(),
            Self::Modify {
                file_id,
                content,
                new_language,
                durability,
                undecodable,
            } => f
                .debug_struct("Modify")
                .field("file_id", file_id)
                .field("content_len", &content.len())
                .field("new_language", new_language)
                .field("durability", durability)
                .field("undecodable", &undecodable.is_some())
                .finish(),
            Self::Delete { file_id } => f.debug_struct("Delete").field("file_id", file_id).finish(),
        }
    }
}

impl VfsChange {
    /// A new file with `content`, which an editor or a synthetic source
    /// gave and so has no undecodable bytes; [`Self::decoded_from_disk`]
    /// adds what reading it from disk found.
    pub fn create(
        file_id: FileId,
        content: Arc<str>,
        language: Language,
        path: SmolStr,
        durability: Durability,
    ) -> Self {
        VfsChange::Create {
            file_id,
            content,
            language,
            path,
            durability,
            undecodable: None,
        }
    }

    /// A new file backed by a shared [`LazyText`] handle. Text is not read
    /// from disk until a query calls [`crate::SourceFile::content`] or
    /// [`crate::SourceFile::undecodable`].
    pub fn create_lazy(
        file_id: FileId,
        lazy: LazyText,
        language: Language,
        path: SmolStr,
        durability: Durability,
    ) -> Self {
        VfsChange::CreateLazy {
            file_id,
            lazy,
            language,
            path,
            durability,
        }
    }

    /// `content` for an existing file, with no undecodable bytes, as an
    /// editor's text has none (REQ-8271).
    pub fn modify(file_id: FileId, content: Arc<str>, durability: Durability) -> Self {
        VfsChange::Modify {
            file_id,
            content,
            new_language: None,
            durability,
            undecodable: None,
        }
    }

    /// Modify with an explicit language change (e.g. file rename from .java to .kt).
    pub fn modify_with_language(
        file_id: FileId,
        content: Arc<str>,
        language: Language,
        durability: Durability,
    ) -> Self {
        VfsChange::Modify {
            file_id,
            content,
            new_language: Some(language),
            durability,
            undecodable: None,
        }
    }

    pub fn delete(file_id: FileId) -> Self {
        VfsChange::Delete { file_id }
    }

    /// Whether [`apply_vfs_changes`] writes an input of `db` for this change.
    /// A modification with unchanged text and decoding writes only if it
    /// supplies a language or raises the recorded durability. A modification
    /// or deletion of an unknown file leaves the revision unchanged.
    pub fn writes<D: Db>(&self, db: &D) -> bool {
        match self {
            VfsChange::Create { .. } | VfsChange::CreateLazy { .. } => true,
            VfsChange::Modify {
                file_id,
                content,
                new_language,
                durability,
                undecodable,
            } => db.lookup_file(*file_id).is_some_and(|sf| {
                sf.text(db).is_lazy()
                    || new_language.is_some()
                    || sf.raw_undecodable(db) != *undecodable
                    || sf.content_hash(db) != ContentHash::of(content)
                    || db
                        .file_durability(*file_id)
                        .is_some_and(|recorded| recorded < *durability)
            }),
            VfsChange::Delete { file_id } => db.lookup_file(*file_id).is_some(),
        }
    }

    /// This change's content as read from disk, with the byte sequences its
    /// encoding couldn't map; a deletion is unchanged.
    pub fn decoded_from_disk(mut self, read: Option<Arc<Undecodable>>) -> Self {
        match &mut self {
            VfsChange::Create { undecodable, .. } | VfsChange::Modify { undecodable, .. } => {
                *undecodable = read;
            }
            VfsChange::CreateLazy { .. } | VfsChange::Delete { .. } => {}
        }
        self
    }
}

/// Apply a batch of VFS changes to any database implementing [`Db`].
///
/// Generic over `D` so that test databases and other [`Db`] implementations
/// can reuse the bridge without depending on the concrete [`crate::VlieDatabase`].
pub fn apply_vfs_changes<D: Db>(db: &mut D, changes: &[VfsChange]) {
    for change in changes {
        match change {
            VfsChange::Create {
                file_id,
                content,
                language,
                path,
                durability,
                undecodable,
            } => apply_create(
                db,
                CreateInput {
                    file_id: *file_id,
                    text: SourceText::Loaded(content.clone()),
                    content_hash: ContentHash::of(content),
                    language: *language,
                    path: path.clone(),
                    durability: *durability,
                    undecodable: undecodable.clone(),
                },
            ),
            VfsChange::CreateLazy {
                file_id,
                lazy,
                language,
                path,
                durability,
            } => apply_create(
                db,
                CreateInput {
                    file_id: *file_id,
                    text: SourceText::Lazy(lazy.clone()),
                    content_hash: lazy.expected_hash(),
                    language: *language,
                    path: path.clone(),
                    durability: *durability,
                    undecodable: None,
                },
            ),
            VfsChange::Modify {
                file_id,
                content,
                new_language,
                durability,
                undecodable,
            } => {
                let Some(sf) = db.lookup_file(*file_id) else {
                    continue;
                };
                let hash = ContentHash::of(content);
                // Salsa reports each write at the field's old durability.
                // Rewrite every field on a raise so queries that read any
                // part of the overlay can regain the fast path (REQ-1033).
                let recorded = db.file_durability(*file_id);
                let raised = recorded.is_some_and(|recorded| recorded < *durability);
                let was_lazy = sf.text(db).is_lazy();
                // A byte changed for another the encoding can't map decodes
                // to the same text, so the record is compared on its own.
                let undecodable_changed = sf.raw_undecodable(db) != *undecodable;
                if raised || was_lazy || undecodable_changed {
                    sf.set_raw_undecodable(db)
                        .with_durability(*durability)
                        .to(undecodable.clone());
                    if undecodable_changed
                        && recorded.is_some_and(|recorded| *durability < recorded)
                    {
                        db.set_file_durability(*file_id, *durability);
                    }
                }
                let content_changed =
                    was_lazy || sf.content_hash(db) != hash || new_language.is_some();
                if !content_changed && !raised {
                    // Salsa leaves the text field's durability as it was when
                    // the text didn't change, so only an undecodable-record
                    // lowering above updates the recorded durability.
                    continue;
                }
                db.set_file_durability(*file_id, *durability);
                sf.set_text(db)
                    .with_durability(*durability)
                    .to(SourceText::Loaded(content.clone()));
                sf.set_content_hash(db)
                    .with_durability(*durability)
                    .to(hash);
                // A change from the VFS isn't one editor edit, so the next full
                // parse starts fresh rather than from an editor's base.
                if raised || sf.reparse_base(db).is_some() {
                    sf.set_reparse_base(db)
                        .with_durability(*durability)
                        .to(None);
                }
                if content_changed {
                    if raised || sf.shared(db).is_some() {
                        sf.set_shared(db).with_durability(*durability).to(None);
                    }
                } else if raised {
                    let shared = sf.shared(db);
                    sf.set_shared(db).with_durability(*durability).to(shared);
                }
                if raised || new_language.is_some() {
                    let language = new_language.unwrap_or_else(|| sf.language(db));
                    sf.set_language(db)
                        .with_durability(*durability)
                        .to(language);
                }
                if raised {
                    let id = sf.file_id(db);
                    let path = sf.path(db).clone();
                    let persisted = sf.persisted(db);
                    sf.set_file_id(db).with_durability(*durability).to(id);
                    sf.set_path(db).with_durability(*durability).to(path);
                    sf.set_persisted(db)
                        .with_durability(*durability)
                        .to(persisted);
                }
            }
            VfsChange::Delete { file_id } => {
                let Some(sf) = db.lookup_file(*file_id) else {
                    continue;
                };
                let durability = Durability::LOW;
                sf.set_text(db)
                    .with_durability(durability)
                    .to(SourceText::Loaded(Arc::from("")));
                sf.set_content_hash(db)
                    .with_durability(durability)
                    .to(ContentHash::UNKNOWN);
                if sf.raw_undecodable(db).is_some() {
                    sf.set_raw_undecodable(db)
                        .with_durability(durability)
                        .to(None);
                }
                if sf.reparse_base(db).is_some() {
                    sf.set_reparse_base(db).with_durability(durability).to(None);
                }
                if sf.persisted(db).is_some() {
                    sf.set_persisted(db).with_durability(durability).to(None);
                }
                if sf.shared(db).is_some() {
                    sf.set_shared(db).with_durability(durability).to(None);
                }
                db.remove_file(file_id);
            }
        }
    }
}

struct CreateInput {
    file_id: FileId,
    text: SourceText,
    content_hash: ContentHash,
    language: Language,
    path: SmolStr,
    durability: Durability,
    undecodable: Option<Arc<Undecodable>>,
}

/// Shared create-or-update path for [`VfsChange::Create`] and
/// [`VfsChange::CreateLazy`] so one `FileId` always maps to one `SourceFile`
/// (`REQ-1032`) with uniform durability and cache clearing (`REQ-1033`).
fn apply_create<D: Db>(db: &mut D, input: CreateInput) {
    let CreateInput {
        file_id,
        text,
        content_hash,
        language,
        path,
        durability,
        undecodable,
    } = input;
    if let Some(sf) = db.lookup_file(file_id) {
        let raised = db
            .file_durability(file_id)
            .is_some_and(|recorded| recorded < durability);
        sf.set_text(db).with_durability(durability).to(text);
        sf.set_content_hash(db)
            .with_durability(durability)
            .to(content_hash);
        sf.set_language(db).with_durability(durability).to(language);
        sf.set_path(db).with_durability(durability).to(path);
        sf.set_raw_undecodable(db)
            .with_durability(durability)
            .to(undecodable);
        if raised || sf.reparse_base(db).is_some() {
            sf.set_reparse_base(db).with_durability(durability).to(None);
        }
        if raised || sf.shared(db).is_some() {
            sf.set_shared(db).with_durability(durability).to(None);
        }
        if raised {
            let id = sf.file_id(db);
            let persisted = sf.persisted(db);
            sf.set_file_id(db).with_durability(durability).to(id);
            sf.set_persisted(db)
                .with_durability(durability)
                .to(persisted);
        }
        db.set_file_durability(file_id, durability);
        return;
    }
    let sf = inputs::SourceFile::builder(file_id, text, content_hash, language, path)
        .raw_undecodable(undecodable)
        .durability(durability)
        .new(db);
    db.insert_file(file_id, sf);
    db.set_file_durability(file_id, durability);
}
