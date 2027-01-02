// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::atomic::{AtomicUsize, Ordering};

use salsa::{Durability, Setter};
use smol_str::SmolStr;
use std::sync::Arc;
use vlie_core::{ContentHash, FileId, Undecodable};
use vlie_salsa::VlieDatabase;
use vlie_salsa::{Db, Language, LazyText, SharedContent, VfsChange, apply_vfs_changes};
use vlie_test_mocks::{MemoryPersistedReader, MemoryTextLoader, database_with_validation_count};

use crate::support::NoArtifacts;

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

    let (loader, hash) = MemoryTextLoader::with_text(secret);
    let loader = Arc::new(loader);
    let lazy = LazyText::try_new(hash, loader.clone()).unwrap();
    let create_lazy = VfsChange::create_lazy(
        FileId::new(1),
        lazy,
        Language::Java,
        SmolStr::new("Secret.java"),
        Durability::MEDIUM,
    );
    let lazy_dbg = format!("{create_lazy:?}");
    assert!(lazy_dbg.contains("CreateLazy") && lazy_dbg.contains("loaded: false"));
    assert!(lazy_dbg.contains("Secret.java") && !lazy_dbg.contains(secret));
    assert_eq!(loader.load_count(), 0, "a debug dump reads no file");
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
fn read_file_fields(db: &dyn Db, file: vlie_salsa::SourceFile) {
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
fn read_saved_file(db: &dyn Db, file: vlie_salsa::SourceFile) {
    read_file_fields(db, file);
}

fn assert_low_write_uses_fast_path(
    db: &mut VlieDatabase,
    file: vlie_salsa::SourceFile,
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
    for (language, text) in [
        (Language::Java, "class Reloaded {}"),
        (Language::Kotlin, "class Reloaded"),
    ] {
        let validated = Arc::new(AtomicUsize::new(0));
        let mut db = database_with_validation_count(validated.clone());
        let file_id = FileId::new(1);
        let other_id = FileId::new(2);
        let create = |id| {
            VfsChange::create(
                id,
                Arc::from("class Original {}"),
                language,
                SmolStr::default(),
                Durability::LOW,
            )
        };
        apply_vfs_changes(&mut db, &[create(file_id), create(other_id)]);
        let file = db.lookup_file(file_id).unwrap();
        file.set_reparse_base(&mut db).to(Some(reparse_base()));

        let reload = VfsChange::modify(file_id, Arc::from(text), Durability::MEDIUM)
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
    let reader = Arc::new(MemoryPersistedReader::new());
    old.set_reparse_base(&mut db).to(Some(base.clone()));
    old.set_persisted(&mut db).to(Some(vlie_salsa::Persisted {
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
        sequences: Box::from([vlie_core::UndecodableSequence {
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
    let decoded =
        VfsChange::modify(file_id, text, Durability::LOW).decoded_from_disk(undecodable(0xFF));
    assert!(decoded.writes(&db), "new undecodable bytes are written");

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
    let mut db = database_with_validation_count(validated.clone());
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
    let persisted = vlie_salsa::Persisted {
        content_hash: ContentHash::of(&text),
        tables_mask: 1,
        reader: Arc::new(MemoryPersistedReader::new()),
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
    let mut db = database_with_validation_count(validated.clone());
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

fn reparse_base() -> Arc<vlie_salsa::ReparseBase> {
    Arc::new(vlie_salsa::ReparseBase {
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
    let mut db = database_with_validation_count(validated.clone());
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
    let mut db = database_with_validation_count(validated.clone());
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
    let mut db = database_with_validation_count(validated.clone());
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

fn shared_of(text: &str) -> SharedContent {
    SharedContent {
        content_hash: ContentHash::of(text),
        language: Language::Java,
        artifacts: Arc::new(NoArtifacts),
    }
}

/// The artifacts shared for a file's text stay while the text does, so
/// raising its durability alone keeps them, and go with the text on an edit
/// or a deletion.
#[test]
fn shared_artifacts_last_as_long_as_the_text_they_were_made_from() {
    let mut db = VlieDatabase::new();
    let file_id = FileId::new(50);
    let text = "class A {}";
    apply_vfs_changes(
        &mut db,
        &[VfsChange::create(
            file_id,
            Arc::from(text),
            Language::Java,
            SmolStr::new("A.java"),
            Durability::LOW,
        )],
    );
    let file = db.lookup_file(file_id).unwrap();
    let shared = shared_of(text);
    file.set_shared(&mut db).to(Some(shared.clone()));

    let modify = |text: &str, durability| VfsChange::modify(file_id, Arc::from(text), durability);
    apply_vfs_changes(&mut db, &[modify(text, Durability::MEDIUM)]);
    assert_eq!(db.file_durability(file_id), Some(Durability::MEDIUM));
    assert_eq!(file.shared(&db), Some(shared));

    apply_vfs_changes(&mut db, &[modify("class B {}", Durability::MEDIUM)]);
    assert_eq!(file.shared(&db), None);

    file.set_shared(&mut db).to(Some(shared_of("class B {}")));
    apply_vfs_changes(&mut db, &[VfsChange::delete(file_id)]);
    assert_eq!(file.shared(&db), None);
}

/// Only a change that carries text carries what decoding it found: a deletion
/// has none, and a lazy file's record comes from its own load.
#[test]
fn a_change_without_text_takes_no_undecodable_record() {
    let (loader, hash) = MemoryTextLoader::with_text("class A {}");
    let lazy = LazyText::try_new(hash, Arc::new(loader)).unwrap();
    let file_id = FileId::new(51);
    let mut db = VlieDatabase::new();
    let create = VfsChange::create_lazy(
        file_id,
        lazy,
        Language::Java,
        SmolStr::new("A.java"),
        Durability::MEDIUM,
    );
    apply_vfs_changes(&mut db, &[create.decoded_from_disk(undecodable(0xFF))]);
    let file = db.lookup_file(file_id).unwrap();
    assert_eq!(file.raw_undecodable(&db), None);
    assert_eq!(file.undecodable(&db), None);

    let delete = VfsChange::delete(file_id).decoded_from_disk(undecodable(0xFF));
    assert!(matches!(delete, VfsChange::Delete { file_id: id } if id == file_id));
}

/// Steps through a fixed sequence of 400 mixed changes to four files. After
/// each, the database holds what a plain map of the same changes holds, and
/// `VfsChange::writes` has said whether a held input would change.
#[test]
fn a_sequence_of_changes_leaves_what_the_last_change_to_each_file_gave() {
    use std::collections::BTreeMap;

    const TEXTS: [&str; 3] = ["class A {}", "class B {}", "a\u{fffd}b"];
    const DURABILITIES: [Durability; 3] = [Durability::LOW, Durability::MEDIUM, Durability::HIGH];
    let mut state = 0x2545_F491_u32;
    let mut draw = |bound: usize| {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state >> 16) as usize % bound
    };

    let mut db = VlieDatabase::new();
    let mut model: BTreeMap<FileId, (&str, Option<u8>, Durability)> = BTreeMap::new();
    let mut counts = [0; 3];
    for step in 0..400 {
        let id = FileId::new(u32::try_from(draw(4)).unwrap());
        let (text, durability) = (TEXTS[draw(3)], DURABILITIES[draw(3)]);
        let record = (text == TEXTS[2]).then(|| [0xFE, 0xFF][draw(2)]);
        let bytes = record.and_then(undecodable);
        let held = model.get(&id).copied();
        let action = draw(5);
        let (change, effect) = match action {
            0 => {
                model.remove(&id);
                (VfsChange::delete(id), held.is_some())
            }
            1 => {
                let create = VfsChange::create(
                    id,
                    Arc::from(text),
                    Language::Java,
                    SmolStr::new("A.java"),
                    durability,
                );
                model.insert(id, (text, record, durability));
                (create.decoded_from_disk(bytes), true)
            }
            _ => {
                let modify = VfsChange::modify(id, Arc::from(text), durability);
                let differs = held.is_some_and(|(old, old_record, old_durability)| {
                    old != text || old_record != record || old_durability < durability
                });
                if differs {
                    model.insert(id, (text, record, durability));
                }
                (modify.decoded_from_disk(bytes), differs)
            }
        };
        counts[action.min(2)] += usize::from(effect);

        let before = salsa::plumbing::current_revision(&db);
        assert_eq!(change.writes(&db), effect, "step {step}: {change:?}");
        apply_vfs_changes(&mut db, std::slice::from_ref(&change));
        // A new input is no write of a held one, so it opens no revision.
        let written = effect && held.is_some();
        let revision = salsa::plumbing::current_revision(&db);
        assert_eq!(revision > before, written, "step {step}: {change:?}");

        for id in (0..4).map(FileId::new) {
            let found = db.lookup_file(id).map(|file| {
                assert_eq!(file.content_hash(&db), ContentHash::of(file.content(&db)));
                (
                    file.content(&db).to_string(),
                    file.undecodable(&db),
                    db.file_durability(id),
                )
            });
            let expected = model.get(&id).map(|&(text, record, durability)| {
                let record = record.and_then(undecodable);
                (text.to_owned(), record, Some(durability))
            });
            assert_eq!(found, expected, "step {step}: {change:?}");
        }
    }
    assert!(counts.iter().all(|&count| count > 20), "{counts:?}");
}
