// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! VFS bridge: apply VFS changes to the database.

use std::sync::Arc;

use salsa::{Durability, Setter};
use smol_str::SmolStr;
use vlie_common::{ContentHash, FileId, Undecodable};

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

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::VlieDatabase;

    /// A cloned change shares its content with the original rather than
    /// copying the text, so a batch handed to several consumers costs one
    /// allocation per file.
    #[test]
    fn vfs_change_clone() {
        let change = VfsChange::create(
            FileId::new(5),
            Arc::from("content"),
            Language::Kotlin,
            SmolStr::new("src/A.kt"),
            Durability::HIGH,
        );
        let cloned = change.clone();
        let (
            VfsChange::Create {
                file_id,
                content,
                language,
                path,
                durability,
                undecodable,
            },
            VfsChange::Create {
                file_id: cloned_id,
                content: cloned_content,
                language: cloned_language,
                path: cloned_path,
                durability: cloned_durability,
                undecodable: cloned_undecodable,
            },
        ) = (&change, &cloned)
        else {
            panic!("a cloned Create must stay a Create");
        };
        assert!(Arc::ptr_eq(content, cloned_content));
        assert_eq!(
            (file_id, language, path, durability),
            (cloned_id, cloned_language, cloned_path, cloned_durability)
        );
        assert!(undecodable.is_none() && cloned_undecodable.is_none());
    }

    #[test]
    fn vfs_change_debug_redacts_source_text_to_length() {
        let secret = "class SecretSource {}";
        let create = VfsChange::create(
            FileId::new(1),
            Arc::from(secret),
            Language::Java,
            SmolStr::new("Secret.java"),
            Durability::MEDIUM,
        );
        let create_dbg = format!("{create:?}");
        assert!(create_dbg.contains("Create") && create_dbg.contains("content_len"));
        assert!(!create_dbg.contains(secret));

        let modify = VfsChange::modify(FileId::new(1), Arc::from(secret), Durability::LOW);
        let modify_dbg = format!("{modify:?}");
        assert!(modify_dbg.contains("Modify") && !modify_dbg.contains(secret));

        let delete_dbg = format!("{:?}", VfsChange::delete(FileId::new(1)));
        assert!(delete_dbg.contains("Delete"));
    }

    /// REQ-1032: creating a file the database already holds rewrites its one
    /// input through the setters instead of minting a second `SourceFile`.
    #[test]
    fn create_of_a_held_file_updates_its_input_in_place() {
        let mut db = VlieDatabase::new();
        let file_id = FileId::new(30);
        apply_vfs_changes(
            &mut db,
            &[VfsChange::create(
                file_id,
                Arc::from("class A {}"),
                Language::Java,
                SmolStr::new("a/A.java"),
                Durability::LOW,
            )],
        );
        let first = db.lookup_file(file_id).expect("the file is created");

        apply_vfs_changes(
            &mut db,
            &[VfsChange::create(
                file_id,
                Arc::from("class B {}"),
                Language::Kotlin,
                SmolStr::new("b/B.kt"),
                Durability::MEDIUM,
            )],
        );
        let second = db.lookup_file(file_id).expect("the file is held");

        assert!(first == second, "no second input for the same FileId");
        assert_eq!(second.content(&db).to_string(), "class B {}");
        assert_eq!(second.content_hash(&db), ContentHash::of("class B {}"));
        assert_eq!(second.language(&db), Language::Kotlin);
        assert_eq!(second.path(&db), "b/B.kt");
        assert_eq!(db.file_durability(file_id), Some(Durability::MEDIUM));
    }

    #[salsa::tracked]
    fn read_file_fields(db: &dyn Db, file: inputs::SourceFile) {
        let _fields = (
            file.file_id(db),
            file.content(db),
            file.content_hash(db),
            file.language(db),
            file.path(db),
            file.reparse_base(db),
            file.persisted(db),
            file.undecodable(db),
            file.shared(db),
        );
    }

    #[salsa::tracked]
    fn read_saved_file(db: &dyn Db, file: inputs::SourceFile) {
        read_file_fields(db, file);
    }

    fn assert_low_write_uses_fast_path(
        db: &mut VlieDatabase,
        file: inputs::SourceFile,
        validated: &AtomicUsize,
        write: impl FnOnce(&mut VlieDatabase),
    ) {
        read_saved_file(db, file);
        let before = validated.load(Ordering::Relaxed);
        write(db);
        read_saved_file(db, file);
        // Salsa marks the outer memo verified without visiting the inner memo.
        assert_eq!(validated.load(Ordering::Relaxed) - before, 1);
    }

    #[test]
    fn written_fields_keep_disk_durability_after_modify() {
        for (original, language, text) in [
            (Language::Kotlin, Language::Java, "class Reloaded {}"),
            (Language::Java, Language::Kotlin, "class Reloaded"),
        ] {
            let validated = Arc::new(AtomicUsize::new(0));
            let mut db = VlieDatabase::with_validation_count(validated.clone());
            let file_id = FileId::new(1);
            let other_id = FileId::new(2);
            let create = |id| {
                VfsChange::create(
                    id,
                    Arc::from("class Original {}"),
                    original,
                    SmolStr::default(),
                    Durability::LOW,
                )
            };
            apply_vfs_changes(&mut db, &[create(file_id), create(other_id)]);
            let file = db.lookup_file(file_id).unwrap();
            file.set_reparse_base(&mut db).to(Some(reparse_base()));

            let reload = VfsChange::modify_with_language(
                file_id,
                Arc::from(text),
                language,
                Durability::MEDIUM,
            )
            .decoded_from_disk(undecodable(0xFF));
            apply_vfs_changes(&mut db, &[reload]);
            assert_eq!(file.content_hash(&db), ContentHash::of(text));
            assert_eq!(file.language(&db), language);
            assert_eq!(file.content(&db).as_ref(), text);
            assert_eq!(file.undecodable(&db), undecodable(0xFF));
            assert!(file.reparse_base(&db).is_none());
            assert_low_write_uses_fast_path(&mut db, file, &validated, |db| {
                apply_vfs_changes(
                    db,
                    &[VfsChange::modify(
                        other_id,
                        Arc::from(text),
                        Durability::LOW,
                    )],
                );
            });
        }
    }

    #[test]
    fn apply_vfs_changes_modify_unknown_file() {
        let mut db = VlieDatabase::new();
        let changes = vec![VfsChange::modify(
            FileId::new(999),
            Arc::from("content"),
            Durability::MEDIUM,
        )];
        apply_vfs_changes(&mut db, &changes);
        assert!(db.lookup_file(FileId::new(999)).is_none());
    }

    struct EmptyReader;

    impl inputs::PersistedReader for EmptyReader {
        fn read_bytes(&self, _: &str, _: &[u8], _: &mut dyn FnMut(&[u8]) -> bool) -> bool {
            false
        }

        fn identity(&self, _: &str, _: Option<&inputs::CompilationId>) -> [u8; 16] {
            [0; 16]
        }

        fn is_corrupt(&self) -> bool {
            false
        }
    }

    #[test]
    fn deletion_clears_the_old_handle_before_recreation() {
        let mut db = VlieDatabase::new();
        let file_id = FileId::new(1);
        let text = "class A {}";
        let create = || {
            VfsChange::create(
                file_id,
                Arc::from(text),
                Language::Java,
                SmolStr::new("A.java"),
                Durability::MEDIUM,
            )
        };
        apply_vfs_changes(&mut db, &[create().decoded_from_disk(undecodable(0xFF))]);
        let old = db.lookup_file(file_id).unwrap();
        let base = reparse_base();
        let reader = Arc::new(EmptyReader);
        old.set_reparse_base(&mut db).to(Some(base.clone()));
        old.set_persisted(&mut db).to(Some(inputs::Persisted {
            content_hash: ContentHash::of(text),
            tables_mask: 1,
            reader: reader.clone(),
        }));

        apply_vfs_changes(&mut db, &[VfsChange::delete(file_id)]);
        assert!(db.lookup_file(file_id).is_none());
        assert!(old.content(&db).is_empty());
        assert_eq!(old.content_hash(&db), ContentHash::UNKNOWN);
        assert!(old.undecodable(&db).is_none());
        assert_eq!(
            (
                old.reparse_base(&db).is_some(),
                old.persisted(&db).is_some()
            ),
            (false, false),
            "deletion must clear the reparse base and persisted reader"
        );
        assert_eq!(Arc::strong_count(&base), 1);
        assert_eq!(Arc::strong_count(&reader), 1);

        apply_vfs_changes(&mut db, &[create()]);
        let new = db.lookup_file(file_id).unwrap();
        assert!(old != new, "recreation must register a fresh input");
        assert_eq!(new.content(&db).as_ref(), text);
        assert!(new.reparse_base(&db).is_none() && new.persisted(&db).is_none());
    }

    #[test]
    fn apply_vfs_changes_multiple() {
        let mut db = VlieDatabase::new();
        let changes = vec![
            VfsChange::create(
                FileId::new(100),
                Arc::from("class A {}"),
                Language::Java,
                SmolStr::default(),
                Durability::MEDIUM,
            ),
            VfsChange::create(
                FileId::new(101),
                Arc::from("class B {}"),
                Language::Java,
                SmolStr::default(),
                Durability::MEDIUM,
            ),
            VfsChange::create(
                FileId::new(102),
                Arc::from("fun main() {}"),
                Language::Kotlin,
                SmolStr::default(),
                Durability::MEDIUM,
            ),
        ];

        apply_vfs_changes(&mut db, &changes);
        assert!(db.lookup_file(FileId::new(100)).is_some());
        assert!(db.lookup_file(FileId::new(101)).is_some());
        assert!(db.lookup_file(FileId::new(102)).is_some());
    }

    fn undecodable(byte: u8) -> Option<Arc<Undecodable>> {
        Some(Arc::new(Undecodable {
            encoding: SmolStr::new("UTF-8"),
            sequences: Box::from([vlie_common::UndecodableSequence {
                offset: 1,
                bytes: Box::from([byte].as_slice()),
            }]),
        }))
    }

    /// REQ-8271: the record travels with the text from disk, changes when
    /// only a byte the encoding can't map changes, and an editor's text
    /// clears it.
    #[test]
    fn the_undecodable_record_follows_the_text_from_disk() {
        let mut db = VlieDatabase::new();
        let file_id = FileId::new(70);
        let text: Arc<str> = Arc::from("a\u{fffd}b");
        let create = VfsChange::create(
            file_id,
            text.clone(),
            Language::Java,
            SmolStr::default(),
            Durability::MEDIUM,
        )
        .decoded_from_disk(undecodable(0xFF));
        apply_vfs_changes(&mut db, &[create]);
        let sf = db.lookup_file(file_id).unwrap();
        assert_eq!(sf.undecodable(&db), undecodable(0xFF));

        let reread = VfsChange::modify(file_id, text.clone(), Durability::MEDIUM)
            .decoded_from_disk(undecodable(0xFE));
        apply_vfs_changes(&mut db, &[reread]);
        assert_eq!(sf.undecodable(&db), undecodable(0xFE));

        let edited = VfsChange::modify(file_id, text, Durability::LOW);
        apply_vfs_changes(&mut db, &[edited]);
        assert_eq!(sf.undecodable(&db), None);
    }

    /// A change writes only when it changes what the database holds, so
    /// the language server guards and cancels nothing for the same text.
    #[test]
    fn a_change_writes_only_what_differs() {
        let mut db = VlieDatabase::new();
        let file_id = FileId::new(80);
        let text: Arc<str> = Arc::from("class A {}");
        let create = VfsChange::create(
            file_id,
            text.clone(),
            Language::Java,
            SmolStr::default(),
            Durability::LOW,
        );
        assert!(create.writes(&db));
        apply_vfs_changes(&mut db, &[create]);

        let same = VfsChange::modify(file_id, text.clone(), Durability::LOW);
        assert!(
            !same.writes(&db),
            "the same text and decoding write nothing"
        );
        let other = VfsChange::modify(file_id, Arc::from("class B {}"), Durability::LOW);
        assert!(other.writes(&db));
        let decoded = VfsChange::modify(file_id, text.clone(), Durability::LOW)
            .decoded_from_disk(undecodable(0xFF));
        assert!(decoded.writes(&db), "new undecodable bytes are written");
        let language =
            VfsChange::modify_with_language(file_id, text, Language::Kotlin, Durability::LOW);
        assert!(language.writes(&db));

        let unknown = FileId::new(81);
        assert!(!VfsChange::modify(unknown, Arc::from(""), Durability::LOW).writes(&db));
        assert!(!VfsChange::delete(unknown).writes(&db));
        assert!(VfsChange::delete(file_id).writes(&db));
    }

    /// REQ-1033, REQ-8388: the same text from a more durable source, as a
    /// closed document's text on disk, is written again at that durability;
    /// the same text from a less durable source writes nothing and leaves
    /// the recorded durability as Salsa's field has it.
    #[test]
    fn the_same_text_is_written_again_only_to_raise_its_durability() {
        let validated = Arc::new(AtomicUsize::new(0));
        let mut db = VlieDatabase::with_validation_count(validated.clone());
        let file_id = FileId::new(71);
        let text: Arc<str> = Arc::from("class Same {}");
        let create = VfsChange::create(
            file_id,
            text.clone(),
            Language::Java,
            SmolStr::new("Same.java"),
            Durability::LOW,
        );
        apply_vfs_changes(&mut db, &[create]);
        assert_eq!(db.file_durability(file_id), Some(Durability::LOW));
        let file = db.lookup_file(file_id).unwrap();
        let persisted = inputs::Persisted {
            content_hash: ContentHash::of(&text),
            tables_mask: 1,
            reader: Arc::new(EmptyReader),
        };
        file.set_persisted(&mut db).to(Some(persisted.clone()));

        let before = salsa::plumbing::current_revision(&db);
        apply_vfs_changes(&mut db, &[]);
        apply_vfs_changes(
            &mut db,
            &[VfsChange::modify(file_id, text.clone(), Durability::LOW)],
        );
        assert_eq!(salsa::plumbing::current_revision(&db), before);

        let more_durable = VfsChange::modify(file_id, text.clone(), Durability::MEDIUM);
        assert!(more_durable.writes(&db));
        apply_vfs_changes(&mut db, &[more_durable]);
        assert!(salsa::plumbing::current_revision(&db) > before);
        assert_eq!(db.file_durability(file_id), Some(Durability::MEDIUM));

        let raised = salsa::plumbing::current_revision(&db);
        apply_vfs_changes(
            &mut db,
            &[VfsChange::modify(file_id, text, Durability::LOW)],
        );
        assert_eq!(salsa::plumbing::current_revision(&db), raised);
        assert_eq!(db.file_durability(file_id), Some(Durability::MEDIUM));

        assert_eq!(file.file_id(&db), file_id);
        assert_eq!(file.content_hash(&db), ContentHash::of("class Same {}"));
        assert_eq!(file.language(&db), Language::Java);
        assert_eq!(file.path(&db), "Same.java");
        assert!(file.reparse_base(&db).is_none());
        assert_eq!(file.persisted(&db), Some(persisted));
        assert_low_write_uses_fast_path(&mut db, file, &validated, |db| {
            salsa::Database::synthetic_write(db, Durability::LOW);
        });
    }

    #[test]
    fn successive_overlay_modifications_keep_unrelated_disk_memos_on_the_fast_path() {
        let validated = Arc::new(AtomicUsize::new(0));
        let mut db = VlieDatabase::with_validation_count(validated.clone());
        let saved_id = FileId::new(90);
        let open_id = FileId::new(91);
        let create = |id| {
            VfsChange::create(
                id,
                Arc::from("class A {}"),
                Language::Java,
                SmolStr::default(),
                Durability::MEDIUM,
            )
        };
        apply_vfs_changes(&mut db, &[create(saved_id), create(open_id)]);

        let modify = |text| VfsChange::modify(open_id, Arc::from(text), Durability::LOW);
        apply_vfs_changes(&mut db, &[modify("class B {}")]);
        let saved = db.lookup_file(saved_id).unwrap();
        assert_low_write_uses_fast_path(&mut db, saved, &validated, |db| {
            apply_vfs_changes(db, &[modify("class C {}")]);
        });
    }

    fn reparse_base() -> Arc<inputs::ReparseBase> {
        Arc::new(inputs::ReparseBase {
            language: Language::Java,
            green: rowan::GreenNode::new(rowan::SyntaxKind(0), []),
            errors: Arc::from([]),
            diet_green: rowan::GreenNode::new(rowan::SyntaxKind(0), []),
            diet_errors: Arc::from([]),
            old_text: Arc::from(""),
            edit_range: rowan::TextRange::default(),
            inserted: Arc::from(""),
            tokens: None,
        })
    }

    /// REQ-1032: a `Create` for a held file clears the undecodable record
    /// and the reparse base of an earlier read.
    #[test]
    fn create_of_a_held_file_clears_undecodable_and_reparse_base() {
        let validated = Arc::new(AtomicUsize::new(0));
        let mut db = VlieDatabase::with_validation_count(validated.clone());
        let file_id = FileId::new(31);
        let create = |text: &str| {
            VfsChange::create(
                file_id,
                Arc::from(text),
                Language::Java,
                SmolStr::new("A.java"),
                Durability::MEDIUM,
            )
        };
        apply_vfs_changes(
            &mut db,
            &[create("class A {}").decoded_from_disk(undecodable(0xFF))],
        );
        let sf = db.lookup_file(file_id).unwrap();
        assert_eq!(sf.undecodable(&db), undecodable(0xFF));
        sf.set_reparse_base(&mut db)
            .with_durability(Durability::LOW)
            .to(Some(reparse_base()));
        assert!(sf.reparse_base(&db).is_some());

        apply_vfs_changes(&mut db, &[create("class B {}")]);
        assert!(sf.undecodable(&db).is_none());
        assert!(sf.reparse_base(&db).is_none());
        assert_low_write_uses_fast_path(&mut db, sf, &validated, |db| {
            salsa::Database::synthetic_write(db, Durability::LOW);
        });
    }

    #[test]
    fn lowering_undecodable_durability_then_raising_restores_fast_path() {
        let validated = Arc::new(AtomicUsize::new(0));
        let mut db = VlieDatabase::with_validation_count(validated.clone());
        let file_id = FileId::new(72);
        let text: Arc<str> = Arc::from("a\u{fffd}b");
        apply_vfs_changes(
            &mut db,
            &[VfsChange::create(
                file_id,
                text.clone(),
                Language::Java,
                SmolStr::new("U.java"),
                Durability::MEDIUM,
            )
            .decoded_from_disk(undecodable(0xFF))],
        );
        // Editor opens the same decoded text without undecodable bytes at LOW.
        apply_vfs_changes(
            &mut db,
            &[VfsChange::modify(file_id, text.clone(), Durability::LOW)],
        );
        assert_eq!(db.file_durability(file_id), Some(Durability::LOW));
        // Editor closes onto saved text at MEDIUM: must restore fast path.
        apply_vfs_changes(
            &mut db,
            &[VfsChange::modify(file_id, text, Durability::MEDIUM)],
        );
        let sf = db.lookup_file(file_id).unwrap();
        assert_low_write_uses_fast_path(&mut db, sf, &validated, |db| {
            salsa::Database::synthetic_write(db, Durability::LOW);
        });
    }

    #[test]
    fn create_of_a_held_file_at_higher_durability_restores_fast_path() {
        let validated = Arc::new(AtomicUsize::new(0));
        let mut db = VlieDatabase::with_validation_count(validated.clone());
        let file_id = FileId::new(73);
        apply_vfs_changes(
            &mut db,
            &[VfsChange::create(
                file_id,
                Arc::from("class A {}"),
                Language::Java,
                SmolStr::new("A.java"),
                Durability::LOW,
            )],
        );
        apply_vfs_changes(
            &mut db,
            &[VfsChange::create(
                file_id,
                Arc::from("class B {}"),
                Language::Java,
                SmolStr::new("A.java"),
                Durability::MEDIUM,
            )],
        );
        let sf = db.lookup_file(file_id).unwrap();
        assert_low_write_uses_fast_path(&mut db, sf, &validated, |db| {
            salsa::Database::synthetic_write(db, Durability::LOW);
        });
    }
}
