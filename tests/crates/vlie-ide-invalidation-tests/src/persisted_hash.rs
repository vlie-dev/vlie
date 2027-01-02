// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use salsa::Setter as _;
use vlie_core::ContentHash;
use vlie_ide_invalidation::declarations::{
    DeclarationHash, DeclarationHashIndex, declaration_hash_of_text, file_declaration_hash,
};
use vlie_item_tree::persist::PerFileIndex;
use vlie_salsa::{Db as _, Language, Persisted, PersistedReader, TestDb};
use vlie_store::{Table, content_key};
use vlie_test_mocks::MemoryPersistedReader;

const TEXT: &str = "class A {}";
const JAVA_READING: u8 = 2;

fn fixture(
    bytes: Option<Vec<u8>>,
    hash: ContentHash,
    tables_mask: u16,
) -> (TestDb, vlie_salsa::SourceFile, Arc<MemoryPersistedReader>) {
    let (mut db, file) = TestDb::single_java(TEXT);
    let reader = Arc::new(MemoryPersistedReader::new());
    if let Some(bytes) = bytes {
        reader.insert(
            Table::DeclarationHash.name(),
            content_key(ContentHash::of(TEXT).as_bytes(), JAVA_READING).to_vec(),
            bytes,
        );
    }
    file.set_persisted(db.db_mut()).to(Some(Persisted {
        content_hash: hash,
        tables_mask,
        reader: reader.clone(),
    }));
    (db, file, reader)
}

#[test]
fn matching_content_reuses_the_stored_declaration_hash() {
    let stored = DeclarationHash(42);
    let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&stored).unwrap();
    let (mut db, file, reader) = fixture(
        Some(bytes.to_vec()),
        ContentHash::of(TEXT),
        Table::DeclarationHash.bit(),
    );
    assert_eq!(file_declaration_hash(db.db(), file), stored);
    assert_eq!(*DeclarationHashIndex::current(db.db(), file), stored);
    db.set_file_text(file, "class B {}");
    assert_eq!(
        file_declaration_hash(db.db(), file),
        declaration_hash_of_text("B.java", "class B {}", Language::Java)
    );
    assert!(!reader.is_corrupt());
}

#[test]
fn missing_stale_and_unadvertised_hashes_fall_back_to_the_source() {
    let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&DeclarationHash(42)).unwrap();
    let expected = declaration_hash_of_text("A.java", TEXT, Language::Java);
    for (bytes, hash, mask) in [
        (None, ContentHash::of(TEXT), Table::DeclarationHash.bit()),
        (
            Some(bytes.to_vec()),
            ContentHash::of("class Old {}"),
            Table::DeclarationHash.bit(),
        ),
        (
            Some(bytes.to_vec()),
            ContentHash::of(TEXT),
            Table::ItemTree.bit(),
        ),
        (
            Some(bytes.to_vec()),
            ContentHash::UNKNOWN,
            Table::DeclarationHash.bit(),
        ),
    ] {
        let (db, file, reader) = fixture(bytes, hash, mask);
        assert_eq!(file_declaration_hash(db.db(), file), expected);
        assert!(!reader.is_corrupt());
    }
}

#[test]
fn corrupt_hashes_are_rejected_and_the_source_is_used() {
    let (db, file, reader) = fixture(
        Some(vec![0]),
        ContentHash::of(TEXT),
        Table::DeclarationHash.bit(),
    );
    assert_eq!(
        file_declaration_hash(db.db(), file),
        declaration_hash_of_text("A.java", TEXT, Language::Java)
    );
    assert!(reader.is_corrupt());
}

#[test]
fn a_warm_hash_does_not_load_the_closed_files_source() {
    use vlie_salsa::SourceText;
    use vlie_test_mocks::MemoryTextLoader;

    let hash = ContentHash::of(TEXT);
    let cached = DeclarationHash(42);
    let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&cached).unwrap();
    let (mut db, file, _) = fixture(Some(bytes.to_vec()), hash, Table::DeclarationHash.bit());
    let (loader, _) = MemoryTextLoader::with_text(TEXT);
    let loader = Arc::new(loader);
    file.set_text(db.db_mut())
        .to(SourceText::try_lazy(hash, loader.clone()).unwrap());
    assert_eq!(file_declaration_hash(db.db(), file), cached);
    assert_eq!(loader.load_count(), 0);
    assert!(!file.text(db.db()).is_loaded());
    file.set_persisted(db.db_mut()).to(None);
    assert_eq!(
        file_declaration_hash(db.db(), file),
        declaration_hash_of_text("A.java", TEXT, Language::Java)
    );
    assert_eq!(loader.load_count(), 1);
    assert!(file.text(db.db()).is_loaded());
    assert_eq!(
        file_declaration_hash(db.db(), file),
        declaration_hash_of_text("A.java", TEXT, Language::Java)
    );
    assert_eq!(loader.load_count(), 1);
}

#[test]
fn stale_lazy_source_cancellation_propagates_through_hashing() {
    use vlie_salsa::SourceText;
    use vlie_test_mocks::MemoryTextLoader;

    let (mut db, file) = TestDb::single_java(TEXT);
    let loader = Arc::new(MemoryTextLoader::missing());
    file.set_text(db.db_mut())
        .to(SourceText::try_lazy(ContentHash::of(TEXT), loader.clone()).unwrap());
    let caught = salsa::Cancelled::catch(std::panic::AssertUnwindSafe(|| {
        file_declaration_hash(db.db(), file)
    }));
    assert!(matches!(caught, Err(salsa::Cancelled::Local)));
    assert_eq!(loader.load_count(), 1);
    assert!(db.db().has_stale_load());
}

#[test]
fn changing_the_reading_mode_uses_a_different_content_cache_entry() {
    let (mut db, file) = TestDb::single_java("module m {}");
    let hash = file.content_hash(db.db());
    let reader = Arc::new(MemoryPersistedReader::new());
    for (reading, value) in [(1, 21), (2, 22), (3, 23), (4, 24)] {
        let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&DeclarationHash(value)).unwrap();
        reader.insert(
            Table::DeclarationHash.name(),
            content_key(hash.as_bytes(), reading).to_vec(),
            bytes.to_vec(),
        );
    }
    file.set_persisted(db.db_mut()).to(Some(Persisted {
        content_hash: hash,
        tables_mask: Table::DeclarationHash.bit(),
        reader: reader.clone(),
    }));
    assert_eq!(file_declaration_hash(db.db(), file), DeclarationHash(22));
    file.set_path(db.db_mut()).to("module-info.java".into());
    assert_eq!(file_declaration_hash(db.db(), file), DeclarationHash(21));
    file.set_path(db.db_mut()).to("p/Again.java".into());
    assert_eq!(file_declaration_hash(db.db(), file), DeclarationHash(22));
    file.set_language(db.db_mut()).to(Language::Kotlin);
    assert_eq!(file_declaration_hash(db.db(), file), DeclarationHash(23));
    file.set_language(db.db_mut()).to(Language::KotlinScript);
    assert_eq!(file_declaration_hash(db.db(), file), DeclarationHash(24));
    assert!(!reader.is_corrupt());
}

#[test]
fn encoded_declaration_hashes_use_the_content_only_index() {
    let (db, file) = TestDb::single_java(TEXT);
    let index = vlie_item_tree::persist::erased::<DeclarationHashIndex>();
    assert_eq!(index.table(), Table::DeclarationHash);
    assert!(index.content_only());
    assert!(index.retire().is_none());
    let expected = declaration_hash_of_text("A.java", TEXT, Language::Java);
    let encoded = index.encode(db.db(), file).unwrap();
    assert_eq!(encoded, expected.0.to_le_bytes());
}
