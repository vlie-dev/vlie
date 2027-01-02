// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The database that tests analyze in keeps what its callers rely on.

use std::sync::Arc;

use salsa::Setter;
use vlie_salsa::{AvailabilityLevel, ContentHash, Language};
use vlie_test_mocks::TestDb;

#[test]
fn single_java_creates_db_with_file() {
    let (db, sf) = TestDb::single_java("public class Foo {}");
    assert_eq!(sf.language(db.db()), Language::Java);
    assert_eq!(sf.content(db.db()).as_ref(), "public class Foo {}");
}

#[test]
fn single_kotlin_creates_db_with_file() {
    let (db, sf) = TestDb::single_kotlin("class Foo");
    assert_eq!(sf.language(db.db()), Language::Kotlin);
    assert_eq!(sf.content(db.db()).as_ref(), "class Foo");
}

#[test]
fn add_multiple_files() {
    let mut db = TestDb::new();
    let (sf1, id1) = db.add_java("class A {}");
    let (sf2, id2) = db.add_kotlin("class B");
    assert_ne!(id1, id2);
    assert_eq!(sf1.language(db.db()), Language::Java);
    assert_eq!(sf2.language(db.db()), Language::Kotlin);
}

#[test]
fn availability_defaults_to_full_semantics() {
    let db = TestDb::new();
    assert_eq!(db.db().availability(), AvailabilityLevel::FullSemantic);
    let db = TestDb::at_availability(AvailabilityLevel::OpenFilesParsed);
    assert_eq!(db.db().availability(), AvailabilityLevel::OpenFilesParsed);
}

#[test]
fn setter_invalidates_properly() {
    let (mut db, sf) = TestDb::single_java("class A {}");
    let new_content: Arc<str> = Arc::from("class B {}");
    sf.set_text(db.db_mut())
        .to(vlie_salsa::SourceText::Loaded(new_content.clone()));
    sf.set_content_hash(db.db_mut())
        .to(ContentHash::of(&new_content));
    assert_eq!(sf.content(db.db()).as_ref(), "class B {}");
}

#[test]
fn set_file_text_clears_transient_state_and_load_fixture_splits_files() {
    struct DummyArtifacts;
    impl vlie_salsa::SharedArtifacts for DummyArtifacts {
        fn item_tree(&self, _: bool) -> Option<Arc<dyn std::any::Any + Send + Sync>> {
            None
        }
        fn set_item_tree(&self, _: bool, _: Arc<dyn std::any::Any + Send + Sync>) {}
        fn word_filter(&self) -> Option<Arc<dyn std::any::Any + Send + Sync>> {
            None
        }
        fn set_word_filter(&self, _: Arc<dyn std::any::Any + Send + Sync>) {}
    }

    let mut db = TestDb::new();
    let (sf, _) = db.add_java("class A {}");
    db.set_file_undecodable(
        sf,
        Some(Arc::new(vlie_core::Undecodable {
            encoding: smol_str::SmolStr::new("UTF-8"),
            sequences: Box::new([]),
        })),
    );
    sf.set_reparse_base(db.db_mut())
        .to(Some(Arc::new(vlie_salsa::ReparseBase {
            language: Language::Java,
            green: rowan::GreenNode::new(rowan::SyntaxKind(0), []),
            errors: Arc::from([]),
            diet_green: rowan::GreenNode::new(rowan::SyntaxKind(0), []),
            diet_errors: Arc::from([]),
            old_text: Arc::from("class A {}"),
            edit_range: rowan::TextRange::default(),
            inserted: Arc::from(""),
            tokens: None,
        })));
    sf.set_shared(db.db_mut())
        .to(Some(vlie_salsa::SharedContent {
            content_hash: ContentHash::of("class A {}"),
            language: Language::Java,
            artifacts: Arc::new(DummyArtifacts),
        }));
    assert!(sf.undecodable(db.db()).is_some());
    assert!(sf.reparse_base(db.db()).is_some());
    assert!(sf.shared(db.db()).is_some());

    db.set_file_text(sf, "class B {}");
    assert_eq!(sf.content(db.db()).as_ref(), "class B {}");
    assert!(sf.undecodable(db.db()).is_none());
    assert!(sf.reparse_base(db.db()).is_none());
    assert!(sf.shared(db.db()).is_none());

    let fixture = "// ===== file: A.java =====\nclass A {}\n// ===== file: B.kt =====\nclass B\n";
    let files = db.load_fixture(fixture, Language::Java);
    assert_eq!(files.len(), 2);
    assert_eq!(files[0].path(db.db()), "A.java");
    assert_eq!(files[0].language(db.db()), Language::Java);
    assert_eq!(files[1].path(db.db()), "B.kt");
    assert_eq!(files[1].language(db.db()), Language::Kotlin);
    db.seal_workspace();
    assert_eq!(db.db().workspace_handle().unwrap().files(db.db()).len(), 3);
}
