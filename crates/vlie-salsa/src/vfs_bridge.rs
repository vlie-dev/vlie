// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! VFS bridge: apply VFS changes to the database.

use std::sync::Arc;

use salsa::{Durability, Setter};
use smol_str::SmolStr;
use vlie_common::{ContentHash, FileId, Undecodable};

use crate::{Db, Language, inputs};

#[derive(Debug, Clone)]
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
            VfsChange::Create { .. } => true,
            VfsChange::Modify {
                file_id,
                content,
                new_language,
                durability,
                undecodable,
            } => db.lookup_file(*file_id).is_some_and(|sf| {
                new_language.is_some()
                    || sf.undecodable(db) != *undecodable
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
            VfsChange::Delete { .. } => {}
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
            } => {
                // One `SourceFile` per `FileId` (REQ-1032): a file the
                // database already holds, such as an open document that a
                // scan reaches again, is rewritten through its setters, so
                // queries that read it see one input and one revision.
                if let Some(sf) = db.lookup_file(*file_id) {
                    sf.set_content(db)
                        .with_durability(*durability)
                        .to(content.clone());
                    sf.set_content_hash(db)
                        .with_durability(*durability)
                        .to(ContentHash::of(content));
                    sf.set_language(db)
                        .with_durability(*durability)
                        .to(*language);
                    sf.set_path(db)
                        .with_durability(*durability)
                        .to(path.clone());
                    sf.set_undecodable(db)
                        .with_durability(*durability)
                        .to(undecodable.clone());
                    if sf.reparse_base(db).is_some() {
                        sf.set_reparse_base(db)
                            .with_durability(*durability)
                            .to(None);
                    }
                    db.set_file_durability(*file_id, *durability);
                    continue;
                }
                // Every field takes the source's durability: library files
                // are HIGH so their parses are not re-verified, a saved file
                // MEDIUM and an editor's text LOW (REQ-1033).
                let sf = inputs::SourceFile::builder(
                    *file_id,
                    content.clone(),
                    ContentHash::of(content),
                    *language,
                    path.clone(),
                )
                .undecodable(undecodable.clone())
                .durability(*durability)
                .new(db);
                db.insert_file(*file_id, sf);
                db.set_file_durability(*file_id, *durability);
            }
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
                // Only a write changes a field's durability, and Salsa
                // reports the write at the durability the field had, so
                // every memo that read the less durable text is invalidated
                // and none is verified across the rise (REQ-8388). Text that
                // becomes more durable, as an editor's text does once its
                // document closes onto the same text on disk, is written
                // again so it carries its source's durability (REQ-1033).
                let raised = db
                    .file_durability(*file_id)
                    .is_some_and(|recorded| recorded < *durability);
                // A byte changed for another the encoding can't map decodes
                // to the same text, so the record is compared on its own.
                if raised || sf.undecodable(db) != *undecodable {
                    sf.set_undecodable(db)
                        .with_durability(*durability)
                        .to(undecodable.clone());
                }
                if sf.content_hash(db) == hash && new_language.is_none() && !raised {
                    // Salsa leaves the field's durability as it was when the
                    // text didn't change, so the record does too.
                    continue;
                }
                db.set_file_durability(*file_id, *durability);
                sf.set_content(db)
                    .with_durability(*durability)
                    .to(content.clone());
                sf.set_content_hash(db)
                    .with_durability(*durability)
                    .to(hash);
                // A change from the VFS isn't one editor edit, so the next full
                // parse starts fresh rather than from an editor's base.
                if sf.reparse_base(db).is_some() {
                    sf.set_reparse_base(db)
                        .with_durability(*durability)
                        .to(None);
                }
                if let Some(lang) = *new_language {
                    sf.set_language(db).with_durability(*durability).to(lang);
                }
            }
            VfsChange::Delete { file_id } => {
                let Some(sf) = db.lookup_file(*file_id) else {
                    continue;
                };
                let durability = Durability::LOW;
                sf.set_content(db)
                    .with_durability(durability)
                    .to(Arc::from(""));
                sf.set_content_hash(db)
                    .with_durability(durability)
                    .to(ContentHash::UNKNOWN);
                if sf.undecodable(db).is_some() {
                    sf.set_undecodable(db).with_durability(durability).to(None);
                }
                if sf.reparse_base(db).is_some() {
                    sf.set_reparse_base(db).with_durability(durability).to(None);
                }
                if sf.persisted(db).is_some() {
                    sf.set_persisted(db).with_durability(durability).to(None);
                }
                db.remove_file(file_id);
            }
        }
    }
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
    fn vfs_change_debug() {
        let change = VfsChange::create(
            FileId::new(1),
            Arc::from("test"),
            Language::Java,
            SmolStr::default(),
            Durability::MEDIUM,
        );
        let debug_str = format!("{:?}", change);
        assert!(debug_str.contains("Create"));
    }

    #[test]
    fn apply_vfs_changes_create() {
        let mut db = VlieDatabase::new();
        let changes = vec![VfsChange::create(
            FileId::new(10),
            Arc::from("class A {}"),
            Language::Java,
            SmolStr::default(),
            Durability::MEDIUM,
        )];

        apply_vfs_changes(&mut db, &changes);
        assert!(db.lookup_file(FileId::new(10)).is_some());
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

    #[salsa::tracked(returns(copy))]
    fn file_fields(
        db: &dyn salsa::Database,
        file: inputs::SourceFile,
    ) -> (ContentHash, Language, bool, bool, bool) {
        (
            file.content_hash(db),
            file.language(db),
            !file.content(db).is_empty(),
            file.undecodable(db).is_some(),
            file.reparse_base(db).is_some(),
        )
    }

    #[salsa::tracked(returns(copy))]
    fn has_disk_fields(
        db: &dyn salsa::Database,
        file: inputs::SourceFile,
        hash: ContentHash,
        language: Language,
    ) -> bool {
        file_fields(db, file) == (hash, language, true, true, false)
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
            let hash = ContentHash::of(text);
            assert!(has_disk_fields(&db, file, hash, language));
            assert_eq!(file.content(&db).as_ref(), text);

            let before = validated.load(Ordering::Relaxed);
            apply_vfs_changes(
                &mut db,
                &[VfsChange::modify(
                    other_id,
                    Arc::from(text),
                    Durability::LOW,
                )],
            );
            assert!(has_disk_fields(&db, file, hash, language));
            // The outer memo is marked verified without visiting the inner memo.
            assert_eq!(
                validated.load(Ordering::Relaxed) - before,
                1,
                "{language:?} disk fields should use the durability fast path after editor edits"
            );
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
            SmolStr::default(),
            Durability::LOW,
        );
        apply_vfs_changes(&mut db, &[create]);
        assert_eq!(db.file_durability(file_id), Some(Durability::LOW));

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

        let file = db.lookup_file(file_id).unwrap();
        assert_eq!(saved_hash(&db, file), ContentHash::of("class Same {}"));
        let before = validated.load(Ordering::Relaxed);
        salsa::Database::synthetic_write(&mut db, Durability::LOW);
        assert_eq!(saved_hash(&db, file), ContentHash::of("class Same {}"));
        assert_eq!(validated.load(Ordering::Relaxed) - before, 1);
    }

    #[salsa::tracked(returns(copy))]
    fn saved_hash(db: &dyn salsa::Database, file: inputs::SourceFile) -> ContentHash {
        file_hash(db, file)
    }

    #[salsa::tracked(returns(copy))]
    fn file_hash(db: &dyn salsa::Database, file: inputs::SourceFile) -> ContentHash {
        file.content_hash(db)
    }

    #[salsa::tracked(returns(copy))]
    fn is_java(db: &dyn salsa::Database, file: inputs::SourceFile) -> bool {
        language_of(db, file) == Language::Java
    }

    #[salsa::tracked(returns(copy))]
    fn language_of(db: &dyn salsa::Database, file: inputs::SourceFile) -> Language {
        file.language(db)
    }

    /// REQ-1033: every field of a file takes its source's durability, so a
    /// memo that reads a saved file's language is not verified through its
    /// inputs after a write to an editor's text.
    #[test]
    fn a_saved_files_fields_are_as_durable_as_its_source() {
        let validated_after_low_write = |durability: Durability| {
            let counter = Arc::new(AtomicUsize::new(0));
            let mut db = VlieDatabase::with_validation_count(counter.clone());
            let saved = FileId::new(90);
            let open = FileId::new(91);
            let create = |id, durability| {
                VfsChange::create(
                    id,
                    Arc::from("class A {}"),
                    Language::Java,
                    SmolStr::new("A.java"),
                    durability,
                )
            };
            apply_vfs_changes(
                &mut db,
                &[create(saved, durability), create(open, Durability::LOW)],
            );
            let file = db.lookup_file(saved).unwrap();
            assert!(is_java(&db, file));

            let before = counter.load(Ordering::Relaxed);
            apply_vfs_changes(
                &mut db,
                &[VfsChange::modify(
                    open,
                    Arc::from("class B {}"),
                    Durability::LOW,
                )],
            );
            assert!(is_java(&db, file));
            counter.load(Ordering::Relaxed) - before
        };
        let saved = validated_after_low_write(Durability::MEDIUM);
        let open = validated_after_low_write(Durability::LOW);
        assert!(
            saved < open,
            "a saved file's memos are verified without walking their inputs: {saved} vs {open}"
        );
    }

    fn reparse_base() -> Arc<inputs::ReparseBase> {
        Arc::new(inputs::ReparseBase {
            green: rowan::GreenNode::new(rowan::SyntaxKind(0), []),
            errors: Arc::from([]),
            diet_green: rowan::GreenNode::new(rowan::SyntaxKind(0), []),
            diet_errors: Arc::from([]),
            old_text: Arc::from(""),
            edit_range: rowan::TextRange::default(),
            inserted: Arc::from(""),
        })
    }

    /// REQ-1032: a `Create` for a held file clears the undecodable record
    /// and the reparse base of an earlier read.
    #[test]
    fn create_of_a_held_file_clears_undecodable_and_reparse_base() {
        let mut db = VlieDatabase::new();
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
        sf.set_reparse_base(&mut db).to(Some(reparse_base()));
        assert!(sf.reparse_base(&db).is_some());

        apply_vfs_changes(&mut db, &[create("class B {}")]);
        assert!(sf.undecodable(&db).is_none());
        assert!(sf.reparse_base(&db).is_none());
    }
}
