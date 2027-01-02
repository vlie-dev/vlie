// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use vlie_salsa::SourceFile;
use vlie_syntax_kind::SyntaxKind;
use vlie_test_mocks::TestDb;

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

/// REQ-1315: filtering uses the same identifier key as Java resolution.
#[test]
fn java_word_filter_uses_translated_and_ignorable_names() {
    use vlie_salsa::Language;
    use vlie_source_index::word_filter::words;
    let source = r"cl\u200Bass C { int f\u200Bo; int \u0062ar = f\u200Bo; }";
    let (db, file) = TestDb::single_java(source);
    let filter = file_word_filter(db.db(), file);
    let spelled = words(source, Language::Java);
    for name in ["class", "C", "fo", "bar"] {
        assert!(filter.may_contain(name), "{name}");
        assert!(spelled.contains(name), "{name}");
    }
    assert!(!spelled.contains(r"f\u200Bo"));
    let kotlin = words(r"fun `a\u0042`() {}", Language::Kotlin);
    assert!(kotlin.contains(r"a\u0042"));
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
            spelled_name(SyntaxKind::IDENT, name, vlie_salsa::Language::Java).as_deref(),
            Some(name),
            "spelled_name must accept Java identifier {name:?}"
        );
        assert_eq!(
            spelled_name(SyntaxKind::WHITESPACE, name, vlie_salsa::Language::Java).as_deref(),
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

/// Covers zero-copy `ArchivedWordFilter::may_contain` on warm-start databases,
/// `SyntaxKind::STRING_REF` (including empty/malformed `$`), `called_words`
/// trailing lambdas and destructuring, `filter_word` component edge cases,
/// `KotlinScript`/`Unknown` languages, empty `WordFilter::new`, and shared-cache
/// language mismatch isolation.
#[test]
fn archived_word_filter_and_string_refs_match_without_deserializing() {
    use smol_str::SmolStr;
    use vlie_core::{ContentHash, FileId};
    use vlie_item_tree::persist::PerFileIndex as _;
    use vlie_salsa::{
        AvailabilityLevel, Language, Persisted, SharedArtifacts, SharedContent, SourceFile,
        VlieDatabase,
    };
    use vlie_source_index::word_filter::{called_words, filter_word, words};
    use vlie_test_mocks::MemoryPersistedReader;

    // 1. Zero-copy archived path in `may_spell` (warm DB backed by `MemoryPersistedReader`
    //    with no shared cache). Put a sentinel word in the persisted filter that does NOT
    //    appear in `text` and omit `alpha`, proving `may_spell` hits `ArchivedWordFilter`
    //    without falling back to live lexing.
    let text = "fun f(p: Pair) { val (a, b) = p; val s = \"$alpha $`beta name`\"; g { it } }";
    let table = WordFilterIndex::TABLE;
    let hash = ContentHash::of(text);
    let key = vlie_store::content_key(hash.as_bytes(), 3).to_vec(); // Kotlin reading = 3

    let archived_filter =
        WordFilter::new(["archivedOnlySentinel", "beta name", "component#", "invoke"]);
    let encoded = rkyv::to_bytes::<rkyv::rancor::Error>(&archived_filter).unwrap();
    let reader = Arc::new(MemoryPersistedReader::new());
    reader.insert(table.name(), key, encoded.to_vec());

    let logs = Arc::new(parking_lot::Mutex::new(Some(Vec::new())));
    let mut warm = vlie_test_mocks::database_with_logs(Arc::clone(&logs));
    warm.set_availability(AvailabilityLevel::FullyParsed);
    let warm_file = SourceFile::builder(
        FileId::new(1),
        vlie_salsa::SourceText::from(text),
        hash,
        Language::Kotlin,
        SmolStr::new("p/Warm.kt"),
    )
    .persisted(Some(Persisted {
        content_hash: hash,
        tables_mask: table.bit(),
        reader: Arc::clone(&reader) as Arc<dyn vlie_salsa::PersistedReader>,
    }))
    .new(&warm);
    // Exercises `ArchivedWordFilter::may_contain` directly without `file_word_filter`.
    assert!(may_spell(
        &warm,
        warm_file,
        &[SmolStr::new("archivedOnlySentinel")]
    ));
    assert!(
        !may_spell(&warm, warm_file, &[SmolStr::new("alpha")]),
        "live text word absent from persisted filter proves archived read"
    );
    assert!(may_spell(&warm, warm_file, &[SmolStr::new("beta name")]));
    assert!(may_spell(&warm, warm_file, &[SmolStr::new("component1")]));
    assert!(may_spell(&warm, warm_file, &[SmolStr::new("invoke")]));
    assert!(!may_spell(&warm, warm_file, &[]));
    let ran = logs.lock().take().unwrap();
    assert!(
        !ran.iter().any(|event| event.contains("file_word_filter")),
        "zero-copy archived probe must not execute file_word_filter: {ran:?}"
    );

    // Live Kotlin word filter covers `$alpha` and `` $`beta name` `` string template refs.
    let (live_db, live_file) = TestDb::single_kotlin(text);
    assert!(may_spell(live_db.db(), live_file, &[SmolStr::new("alpha")]));
    assert!(may_spell(
        live_db.db(),
        live_file,
        &[SmolStr::new("beta name")]
    ));

    // 2. `spelled_name` for `SyntaxKind::STRING_REF`, empty backticks, and empty ident.
    assert_eq!(
        spelled_name(SyntaxKind::STRING_REF, "$foo", Language::Kotlin).as_deref(),
        Some("foo")
    );
    assert_eq!(
        spelled_name(SyntaxKind::STRING_REF, "$`my var`", Language::Kotlin).as_deref(),
        Some("my var")
    );
    assert_eq!(
        spelled_name(SyntaxKind::STRING_REF, "$", Language::Kotlin).as_deref(),
        None
    );
    assert_eq!(
        spelled_name(SyntaxKind::STRING_REF, "$``", Language::Kotlin).as_deref(),
        None
    );
    assert_eq!(
        spelled_name(SyntaxKind::IDENT, "``", Language::Kotlin).as_deref(),
        None
    );
    assert_eq!(
        spelled_name(SyntaxKind::IDENT, "", Language::Kotlin).as_deref(),
        None
    );
    assert_eq!(
        spelled_name(SyntaxKind::PLUS, "+", Language::Kotlin).as_deref(),
        None
    );

    // 3. `filter_word` component name boundary cases.
    assert_eq!(filter_word("component1"), "component#");
    assert_eq!(filter_word("component42"), "component#");
    assert_eq!(filter_word("component0"), "component0");
    assert_eq!(filter_word("component01"), "component01");
    assert_eq!(filter_word("component"), "component");
    assert_eq!(filter_word("regularName"), "regularName");

    // 4. `called_words` destructuring, trailing lambda, `for`, `by`, and non-destructuring `[`.
    for prev in [
        SyntaxKind::KT_VAL_KW,
        SyntaxKind::KT_VAR_KW,
        SyntaxKind::L_BRACE,
        SyntaxKind::L_PAREN,
        SyntaxKind::COMMA,
    ] {
        let with_bracket: Vec<_> = called_words(prev, SyntaxKind::L_BRACKET, "[").collect();
        assert!(
            with_bracket.contains(&"component#"),
            "prev={prev:?}: {with_bracket:?}"
        );
        let with_paren: Vec<_> = called_words(prev, SyntaxKind::L_PAREN, "(").collect();
        assert!(
            with_paren.contains(&"component#") && with_paren.contains(&"invoke"),
            "prev={prev:?}: {with_paren:?}"
        );
    }
    let idx_only: Vec<_> = called_words(SyntaxKind::IDENT, SyntaxKind::L_BRACKET, "[").collect();
    assert!(!idx_only.contains(&"component#"));
    assert!(
        called_words(SyntaxKind::IDENT, SyntaxKind::L_BRACE, "{")
            .collect::<Vec<_>>()
            .contains(&"invoke")
    );
    assert_eq!(
        called_words(SyntaxKind::WHITESPACE, SyntaxKind::KT_FOR_KW, "for").collect::<Vec<_>>(),
        ["iterator", "hasNext", "next"]
    );
    assert_eq!(
        called_words(SyntaxKind::IDENT, SyntaxKind::IDENT, "by").collect::<Vec<_>>(),
        ["getValue", "setValue", "provideDelegate"]
    );

    // 5. `words` for `KotlinScript` vs `Unknown`, and empty `WordFilter::new`.
    let kts_words = words("val x = a + b", Language::KotlinScript);
    assert!(kts_words.contains("x") && kts_words.contains("plus"));
    assert!(words("class Ignored {}", Language::Unknown).is_empty());

    let empty_filter = WordFilter::new(std::iter::empty());
    assert_eq!(empty_filter.bit_capacity(), 2048);
    assert!(!empty_filter.may_contain("anything"));

    // 6. Shared cache does not reuse a Java filter for a Kotlin file with identical text.
    let shared_text: Arc<str> = Arc::from("val x = a + b");
    let shared_hash = ContentHash::of(&shared_text);
    let slot: Arc<dyn SharedArtifacts> =
        Arc::new(vlie_test_mocks::MemorySharedArtifacts::default());
    let shared_java = SharedContent {
        content_hash: shared_hash,
        language: Language::Java,
        artifacts: Arc::clone(&slot),
    };
    let db_java = VlieDatabase::new();
    let f_java = SourceFile::builder(
        FileId::new(10),
        vlie_salsa::SourceText::Loaded(Arc::clone(&shared_text)),
        shared_hash,
        Language::Java,
        SmolStr::new("Same.java"),
    )
    .shared(Some(shared_java.clone()))
    .new(&db_java);
    let java_filter = file_word_filter(&db_java, f_java);
    assert!(!java_filter.may_contain("plus"));

    let db_kt = VlieDatabase::new();
    let f_kt = SourceFile::builder(
        FileId::new(11),
        vlie_salsa::SourceText::Loaded(shared_text),
        shared_hash,
        Language::Kotlin,
        SmolStr::new("Same.kt"),
    )
    .shared(Some(shared_java))
    .new(&db_kt);
    let kt_filter = file_word_filter(&db_kt, f_kt);
    assert!(!Arc::ptr_eq(&java_filter, &kt_filter));
    assert!(kt_filter.may_contain("plus"));
}

/// Exercises `MemoryPersistedReader` from `vlie-test-mocks` for zero-copy
/// `WordFilterIndex` reads, corrupt persisted payload quarantine and fallback,
/// and conservative matching on archived filters with empty or non-power-of-two
/// bit arrays.
#[test]
fn memory_persisted_word_filter_handles_hits_corrupt_bytes_and_malformed_archived_bits() {
    use smol_str::SmolStr;
    use vlie_core::{ContentHash, FileId};
    use vlie_item_tree::persist::PerFileIndex as _;
    use vlie_salsa::{Language, Persisted, PersistedReader as _, SourceFile, VlieDatabase};
    use vlie_test_mocks::MemoryPersistedReader;

    let table = WordFilterIndex::TABLE;
    let text = "package p; class PersistedBox { int alphaField; }";
    let hash = ContentHash::of(text);
    let key = vlie_store::content_key(hash.as_bytes(), 2).to_vec();

    // 1. Valid rkyv payload in `MemoryPersistedReader` serves `may_spell` without LMDB.
    //    Include a sentinel word absent from `text` and omit `alphaField` to prove
    //    zero-copy archived probing rather than live fallback.
    let reader = Arc::new(MemoryPersistedReader::new());
    let live = WordFilter::new(["PersistedBox", "persistedOnlyToken"]);
    let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&live).unwrap();
    reader.insert(table.name(), key.clone(), bytes.to_vec());

    let logs = Arc::new(parking_lot::Mutex::new(Some(Vec::new())));
    let db = vlie_test_mocks::database_with_logs(Arc::clone(&logs));
    let file = SourceFile::builder(
        FileId::new(20),
        vlie_salsa::SourceText::from(text),
        hash,
        Language::Java,
        SmolStr::new("p/PersistedBox.java"),
    )
    .persisted(Some(Persisted {
        content_hash: hash,
        tables_mask: table.bit(),
        reader: Arc::clone(&reader) as Arc<dyn vlie_salsa::PersistedReader>,
    }))
    .new(&db);

    assert!(may_spell(&db, file, &[SmolStr::new("persistedOnlyToken")]));
    assert!(!may_spell(&db, file, &[SmolStr::new("alphaField")]));
    assert!(!reader.is_corrupt());
    let ran = logs.lock().take().unwrap();
    assert!(
        !ran.iter().any(|event| event.contains("file_word_filter")),
        "zero-copy persisted probe must skip file_word_filter deserialization: {ran:?}"
    );

    // 2. Corrupt bytes quarantine `MemoryPersistedReader` and fall back to live lexing.
    let bad_reader = Arc::new(MemoryPersistedReader::new());
    bad_reader.insert(table.name(), key.clone(), vec![0xFF, 0x00, 0x01]);
    let db_bad = VlieDatabase::new();
    let file_bad = SourceFile::builder(
        FileId::new(21),
        vlie_salsa::SourceText::from(text),
        hash,
        Language::Java,
        SmolStr::new("p/PersistedBox.java"),
    )
    .persisted(Some(Persisted {
        content_hash: hash,
        tables_mask: table.bit(),
        reader: Arc::clone(&bad_reader) as Arc<dyn vlie_salsa::PersistedReader>,
    }))
    .new(&db_bad);

    assert!(may_spell(&db_bad, file_bad, &[SmolStr::new("alphaField")]));
    assert!(bad_reader.is_corrupt());

    // 3. Decoded and archived `WordFilter` with empty or non-power-of-two `bits`
    //    both match conservatively without panicking.
    for malformed_json in [
        serde_json::json!({"bits": []}),
        serde_json::json!({"bits": [0, 0, 0]}),
    ] {
        let malformed: WordFilter = serde_json::from_value(malformed_json).unwrap();
        assert!(
            malformed.may_contain("neverInFileName"),
            "decoded malformed WordFilter must match conservatively"
        );
        let archived_bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&malformed).unwrap();
        let malformed_reader = Arc::new(MemoryPersistedReader::new());
        malformed_reader.insert(table.name(), key.clone(), archived_bytes.to_vec());
        let db_mal = VlieDatabase::new();
        let file_mal = SourceFile::builder(
            FileId::new(22),
            vlie_salsa::SourceText::from(text),
            hash,
            Language::Java,
            SmolStr::new("p/PersistedBox.java"),
        )
        .persisted(Some(Persisted {
            content_hash: hash,
            tables_mask: table.bit(),
            reader: malformed_reader,
        }))
        .new(&db_mal);
        assert!(may_spell(
            &db_mal,
            file_mal,
            &[SmolStr::new("neverInFileName")]
        ));
    }
}
