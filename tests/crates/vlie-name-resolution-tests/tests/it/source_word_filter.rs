// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use vlie_salsa::{SourceFile, TestDb};
use vlie_syntax_kind::SyntaxKind;

use vlie_source_index::word_filter::{
    BITS_PER_WORD, WordFilter, WordFilterIndex, file_word_filter, may_spell, spelled_name,
};

/// REQ-1315: the filter accepts every identifier the file spells,
/// backticked and soft-keyword names included.
#[test]
fn the_filter_never_omits_a_word() {
    let (db, file) = TestDb::single_kotlin("class A(val value: Int) { fun `odd name`() = value }");
    let filter = file_word_filter(db.db(), file);
    for word in ["A", "value", "Int", "odd name", "class", "fun"] {
        assert!(filter.may_contain(word), "{word} must be accepted");
    }
}

/// REQ-1315: a Kotlin file refers to a function through its operator, so
/// the filter accepts the function's name, and a Java file doesn't.
#[test]
fn a_kotlin_operator_spells_the_functions_it_calls() {
    let (db, file) = TestDb::single_kotlin("fun f(a: A, b: A) { a += b; a[1]; a !in b }");
    let filter = file_word_filter(db.db(), file);
    for word in ["plus", "plusAssign", "get", "set", "contains"] {
        assert!(filter.may_contain(word), "{word} must be accepted");
    }
    let java = "class A { int f(int[] a) { a[0] += 1; return a[1]; } }";
    let (db, file) = TestDb::single_java(java);
    assert!(!file_word_filter(db.db(), file).may_contain("plusAssign"));
}

/// REQ-1315: a `for` loop, a delegate, a destructuring declaration and a
/// call of a value name no function they call.
#[test]
fn a_kotlin_construct_spells_the_functions_it_calls() {
    let cases: [(&str, &[&str]); 6] = [
        (
            "fun f(b: B) { for (e in b) {} }",
            &["iterator", "hasNext", "next"],
        ),
        ("val x by d", &["getValue", "setValue", "provideDelegate"]),
        (
            "fun f(p: P) { val (a, b) = p }",
            &["component1", "component12"],
        ),
        ("fun f(l: L) { for ((a, b) in l) {} }", &["component2"]),
        ("val g = { x: Int, (a, b): P -> a }", &["component1"]),
        ("fun f(g: G) = g()", &["invoke"]),
    ];
    for (source, names) in cases {
        let (db, file) = TestDb::single_kotlin(source);
        for name in names {
            let names = [smol_str::SmolStr::new(name)];
            assert!(may_spell(db.db(), file, &names), "{source}: {name}");
        }
    }
    let (db, file) = TestDb::single_java("class A { void f() { for (;;) {} } }");
    for name in ["iterator", "component1", "invoke"] {
        let names = [smol_str::SmolStr::new(name)];
        assert!(!may_spell(db.db(), file, &names), "{name}");
    }
}

/// A filter of a few hundred words rejects all but about one in a
/// hundred words it doesn't hold.
#[test]
fn the_filter_rejects_most_absent_words() {
    let present: Vec<String> = (0..300).map(|i| format!("present{i}")).collect();
    let filter = WordFilter::new(present.iter().map(String::as_str));
    assert!(present.iter().all(|w| filter.may_contain(w)));
    let accepted = (0..10_000)
        .filter(|i| filter.may_contain(&format!("absent{i}")))
        .count();
    assert!(accepted < 300, "{accepted} of 10000 absent words accepted");
}

/// ADR-0452: a warm start reads the stored filter of an unchanged file,
/// which equals the one a cold start builds.
#[test]
fn a_stored_filter_serves_the_unchanged_file() {
    use vlie_core::{ContentHash, FileId};
    use vlie_salsa::{AvailabilityLevel, Language, VlieDatabase};

    let text = "package p; class A { int size; }";
    let file = |db: &VlieDatabase| {
        SourceFile::new(
            db,
            FileId::new(1),
            vlie_salsa::SourceText::from(text),
            ContentHash::of(text),
            Language::Java,
            "p/A.java".into(),
        )
    };
    let dir = tempfile::tempdir().unwrap();
    let store = vlie_item_tree::persist::CheckoutStore::new(
        vlie_store::Store::shared(dir.path()).unwrap(),
        dir.path(),
    );
    let indexes = [vlie_item_tree::persist::erased::<WordFilterIndex>()];

    let mut cold = VlieDatabase::new();
    cold.set_availability(AvailabilityLevel::FullyParsed);
    let a = file(&cold);
    let expected = file_word_filter(&cold, a);
    assert_eq!(
        vlie_item_tree::persist::persist(&cold, &store, &[a], &indexes).unwrap(),
        1
    );

    let mut warm = VlieDatabase::new();
    warm.set_availability(AvailabilityLevel::FullyParsed);
    let a = file(&warm);
    assert_eq!(
        vlie_item_tree::persist::load(&mut warm, &store, &[a], &indexes),
        1
    );
    let stored = vlie_item_tree::persist::stored::<WordFilterIndex>(&warm, a);
    assert_eq!(stored.as_deref(), Some(&*expected));
    assert_eq!(file_word_filter(&warm, a), expected);
}

#[test]
fn shared_word_filter_is_reused_across_databases_and_invalidated_on_edit() {
    use std::any::Any;
    use std::sync::OnceLock;

    use salsa::Setter as _;
    use vlie_core::{ContentHash, FileId};
    use vlie_salsa::{Language, SharedArtifacts, SharedContent, SourceFile, VlieDatabase};

    #[derive(Default)]
    struct Slot {
        word_filter: OnceLock<Arc<dyn Any + Send + Sync>>,
    }
    impl SharedArtifacts for Slot {
        fn item_tree(&self, _module_info: bool) -> Option<Arc<dyn Any + Send + Sync>> {
            None
        }
        fn set_item_tree(&self, _module_info: bool, _tree: Arc<dyn Any + Send + Sync>) {}
        fn word_filter(&self) -> Option<Arc<dyn Any + Send + Sync>> {
            self.word_filter.get().map(Arc::clone)
        }
        fn set_word_filter(&self, filter: Arc<dyn Any + Send + Sync>) {
            drop(self.word_filter.set(filter));
        }
    }

    let text: Arc<str> = Arc::from("class Alpha { void targetMethod() {} }");
    let hash = ContentHash::of(&text);
    let slot: Arc<dyn SharedArtifacts> = Arc::new(Slot::default());
    let shared = SharedContent {
        content_hash: hash,
        language: Language::Java,
        artifacts: Arc::clone(&slot),
    };

    let mut db_a = VlieDatabase::new();
    let file_a = SourceFile::builder(
        FileId::new(0),
        vlie_salsa::SourceText::Loaded(Arc::clone(&text)),
        hash,
        Language::Java,
        smol_str::SmolStr::new("Alpha.java"),
    )
    .shared(Some(shared.clone()))
    .new(&db_a);
    db_a.insert_file(FileId::new(0), file_a);

    let filter_a = file_word_filter(&db_a, file_a);
    assert!(filter_a.may_contain("targetMethod"));

    let mut db_b = VlieDatabase::new();
    let file_b = SourceFile::builder(
        FileId::new(1),
        vlie_salsa::SourceText::Loaded(Arc::clone(&text)),
        hash,
        Language::Java,
        smol_str::SmolStr::new("Alpha.java"),
    )
    .shared(Some(shared))
    .new(&db_b);
    db_b.insert_file(FileId::new(1), file_b);

    let filter_b = file_word_filter(&db_b, file_b);
    assert!(Arc::ptr_eq(&filter_a, &filter_b));

    // Mutating file_b invalidates the shared cache for db_b without affecting db_a.
    let edited: Arc<str> = Arc::from("class Alpha { void renamedOnly() {} }");
    file_b
        .set_text(&mut db_b)
        .to(vlie_salsa::SourceText::Loaded(Arc::clone(&edited)));
    file_b
        .set_content_hash(&mut db_b)
        .to(ContentHash::of(&edited));
    let filter_b2 = file_word_filter(&db_b, file_b);
    assert!(!Arc::ptr_eq(&filter_a, &filter_b2));
    assert!(filter_b2.may_contain("renamedOnly"));
    assert!(!filter_b2.may_contain("targetMethod"));
    assert!(file_word_filter(&db_a, file_a).may_contain("targetMethod"));
}

#[test]
fn shared_word_filter_cache_hit_after_persisted_attach_does_not_violate_backdate() {
    use std::any::Any;
    use std::sync::OnceLock;

    use vlie_core::{ContentHash, FileId};
    use vlie_item_tree::persist::{CheckoutStore, TypeIndexPersist, erased, load, persist};
    use vlie_salsa::{Language, SharedArtifacts, SharedContent, SourceFile, VlieDatabase};
    use vlie_store::Store;

    #[derive(Default)]
    struct Slot {
        word_filter: OnceLock<Arc<dyn Any + Send + Sync>>,
    }
    impl SharedArtifacts for Slot {
        fn item_tree(&self, _module_info: bool) -> Option<Arc<dyn Any + Send + Sync>> {
            None
        }
        fn set_item_tree(&self, _module_info: bool, _tree: Arc<dyn Any + Send + Sync>) {}
        fn word_filter(&self) -> Option<Arc<dyn Any + Send + Sync>> {
            self.word_filter.get().map(Arc::clone)
        }
        fn set_word_filter(&self, filter: Arc<dyn Any + Send + Sync>) {
            drop(self.word_filter.set(filter));
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let store = CheckoutStore::new(Store::shared(dir.path()).unwrap(), dir.path());
    let type_only = [erased::<TypeIndexPersist>()];
    let both = [erased::<TypeIndexPersist>(), erased::<WordFilterIndex>()];
    let text: Arc<str> = Arc::from("class Alpha { void targetMethod() {} }");
    let hash = ContentHash::of(&text);

    let mut cold = VlieDatabase::new();
    let cold_file = SourceFile::builder(
        FileId::new(0),
        vlie_salsa::SourceText::Loaded(Arc::clone(&text)),
        hash,
        Language::Java,
        smol_str::SmolStr::new("Alpha.java"),
    )
    .new(&cold);
    cold.insert_file(FileId::new(0), cold_file);
    assert_eq!(persist(&cold, &store, &[cold_file], &both).unwrap(), 2);

    let mut db = VlieDatabase::new();
    let file = SourceFile::builder(
        FileId::new(0),
        vlie_salsa::SourceText::Loaded(Arc::clone(&text)),
        hash,
        Language::Java,
        smol_str::SmolStr::new("Alpha.java"),
    )
    .shared(Some(SharedContent {
        content_hash: hash,
        language: Language::Java,
        artifacts: Arc::new(Slot::default()),
    }))
    .new(&db);
    db.insert_file(FileId::new(0), file);

    // Attach an unrelated table first so `file.persisted` has a newer
    // revision than `file.shared`, then populate the shared `OnceLock`.
    assert_eq!(load(&mut db, &store, &[file], &type_only), 1);
    assert!(file_word_filter(&db, file).may_contain("targetMethod"));

    // Updating `file.persisted` triggers re-execution of `file_word_filter`,
    // which now hits the populated `OnceLock` and must not backdate.
    assert_eq!(load(&mut db, &store, &[file], &both), 1);
    assert!(file_word_filter(&db, file).may_contain("targetMethod"));
    assert!(may_spell(
        &db,
        file,
        &[smol_str::SmolStr::new("targetMethod")]
    ));
}

/// A file with many identifiers gets a larger filter, so its false
/// positive rate stays near the small file's.
#[test]
fn a_large_file_gets_a_larger_filter() {
    let words: Vec<String> = (0..5_000).map(|i| format!("w{i}")).collect();
    let filter = WordFilter::new(words.iter().map(String::as_str));
    assert!(filter.bit_capacity() >= 5_000 * BITS_PER_WORD);
    let accepted = (0..10_000)
        .filter(|i| filter.may_contain(&format!("absent{i}")))
        .count();
    assert!(accepted < 300, "{accepted} of 10000 absent words accepted");
}

#[test]
fn corrupted_empty_word_filter_does_not_panic_and_matches_conservatively() {
    let empty: WordFilter = serde_json::from_value(serde_json::json!({"bits": []})).unwrap();
    assert!(empty.may_contain("anything"));
    let non_pow2: WordFilter =
        serde_json::from_value(serde_json::json!({"bits": [0, 0, 0]})).unwrap();
    assert!(non_pow2.may_contain("anything"));
}

#[test]
fn backticked_digit_identifier_is_included_in_word_filter() {
    let (db, file) = TestDb::single_kotlin("class A { fun `123`() {} fun `1st test`() {} }");
    let filter = file_word_filter(db.db(), file);
    assert!(filter.may_contain("123"), "`123` must be accepted");
    assert!(
        filter.may_contain("1st test"),
        "`1st test` must be accepted"
    );
}

#[test]
fn java_unicode_currency_connector_letter_number_and_combining_identifiers_are_accepted() {
    let names = [
        "$dollar",
        "€euro",
        "£pound",
        "¥yen",
        "‿connector",
        "Ⅰroman",
        "a\u{0301}comb",
    ];
    for name in names {
        assert_eq!(
            spelled_name(SyntaxKind::IDENT, name),
            Some(name),
            "spelled_name must accept Java identifier {name:?}"
        );
        assert_eq!(
            spelled_name(SyntaxKind::WHITESPACE, name),
            Some(name),
            "is_java_identifier fallback must accept {name:?}"
        );
    }
    let java_source = "class A { int $dollar; int €euro; int £pound; int ¥yen; int ‿connector; int Ⅰroman; int a\u{0301}comb; }";
    let (db, file) = TestDb::single_java(java_source);
    let filter = file_word_filter(db.db(), file);
    for name in names {
        assert!(
            filter.may_contain(name),
            "word filter must accept Java identifier {name:?}"
        );
        assert!(
            may_spell(db.db(), file, &[smol_str::SmolStr::new(name)]),
            "may_spell must accept Java identifier {name:?}"
        );
    }
}
