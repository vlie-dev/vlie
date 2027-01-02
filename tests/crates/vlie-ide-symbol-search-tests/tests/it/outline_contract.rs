// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use salsa::Setter;
use vlie_core::Language;
use vlie_ide_symbol_queries::{SearchScope, structure::SymbolKind};
use vlie_ide_symbol_search::workspace_symbols::{
    FoundSymbol, all_symbol_matches, declaring_files, file_symbols, symbol_matches,
    workspace_symbols, workspace_types,
};
use vlie_salsa::{AvailabilityLevel, SourceText, TestDb};

#[test]
fn file_outline_preserves_name_ranges_containers_and_deprecation() {
    for (language, text) in [
        (
            Language::Java,
            "package p; class Outer { Outer() {} @Deprecated void old() {} class Child {} }",
        ),
        (
            Language::Kotlin,
            "package p\nclass Outer() { @Deprecated(\"old\") fun old() {}\nclass Child }",
        ),
    ] {
        let mut db = TestDb::new();
        let (file, id) = db.add_file_lang(text, language);
        db.seal_workspace();
        let symbols = file_symbols(db.db(), file);
        assert_eq!(
            symbols
                .iter()
                .map(|symbol| symbol.name.as_str())
                .collect::<Vec<_>>(),
            ["Outer", "old", "Child"]
        );
        for symbol in symbols.iter() {
            assert_eq!(symbol.file, id);
            assert!(symbol.range.contains_range(symbol.selection_range));
            assert_eq!(&text[symbol.selection_range], symbol.name.as_str());
            assert_eq!(symbol.deprecated, symbol.name == "old");
            assert_eq!(
                symbol.container,
                if symbol.name == "Outer" {
                    "p"
                } else {
                    "p.Outer"
                }
            );
        }
        assert_eq!(
            workspace_types(db.db())
                .map(|symbol| symbol.name.as_str())
                .collect::<Vec<_>>(),
            ["Outer", "Child"]
        );
    }
}

#[test]
fn empty_workspace_and_early_availability_have_empty_answers() {
    let mut db = TestDb::at_availability(AvailabilityLevel::Lexical);
    db.seal_workspace();
    assert!(
        symbol_matches(db.db(), "", &SearchScope::Workspace)
            .symbols
            .is_empty()
    );
    assert!(declaring_files(db.db(), "Absent").is_empty());
    assert!(workspace_types(db.db()).next().is_none());
    db.add_java("class A {}");
    db.seal_workspace();
    for level in [
        AvailabilityLevel::Lexical,
        AvailabilityLevel::OpenFilesParsed,
    ] {
        db.set_availability(level);
        assert_eq!(
            symbol_matches(db.db(), "A", &SearchScope::Workspace),
            Default::default()
        );
        assert!(all_symbol_matches(db.db(), "", &SearchScope::Workspace, None).is_empty());
    }
    db.set_availability(AvailabilityLevel::FullyParsed);
    assert_eq!(
        workspace_symbols(db.db(), "A", &SearchScope::Workspace)[0].name(),
        "A"
    );
}

#[test]
fn outline_memo_recomputes_absent_names_after_edits() {
    let mut db = TestDb::new();
    let (file, id) = db.add_java("class Old {}");
    db.seal_workspace();
    let scope = SearchScope::Workspace;
    assert!(symbol_matches(db.db(), "New", &scope).symbols.is_empty());
    assert_eq!(declaring_files(db.db(), "Old"), [id]);
    assert!(declaring_files(db.db(), "old").is_empty());
    file.set_text(db.db_mut())
        .to(SourceText::from("class New {}"));
    assert_eq!(
        symbol_matches(db.db(), "New", &scope).symbols[0].name(),
        "New"
    );
    assert_eq!(declaring_files(db.db(), "New"), [id]);
    assert!(declaring_files(db.db(), "Old").is_empty());
    file.set_text(db.db_mut())
        .to(SourceText::from("// removed"));
    assert!(file_symbols(db.db(), file).is_empty());
    assert!(symbol_matches(db.db(), "New", &scope).symbols.is_empty());
}

#[test]
fn kind_filter_and_unbounded_results_preserve_bounded_ranking() {
    let mut db = TestDb::new();
    let mut source = String::new();
    for n in 0..300 {
        source.push_str(&format!("class Entry{n} {{ void entry() {{}} }}\n"));
    }
    db.add_java(&source);
    db.seal_workspace();
    let scope = SearchScope::Workspace;
    let all = all_symbol_matches(db.db(), "entry", &scope, None);
    let bounded = symbol_matches(db.db(), "entry", &scope);
    assert_eq!(all.len(), 600);
    assert_eq!(bounded.total, all.len());
    assert_eq!(bounded.symbols, all[..256]);
    let classes = all_symbol_matches(db.db(), "entry", &scope, Some(SymbolKind::Class));
    assert_eq!(classes.len(), 300);
    assert!(
        classes
            .iter()
            .all(|symbol| symbol.name().starts_with("Entry"))
    );
}

#[test]
fn workspace_type_kinds_exclude_callables_and_aliases() {
    let mut db = TestDb::new();
    db.add_java("class A {} interface I {} enum E { X } @interface Mark {} record Pair(int x) {} class Outer { void f() {} int field; }");
    db.add_kotlin(
        "object Singleton\nclass K { companion object Named }\ntypealias Alias = K\nfun f() = 0",
    );
    db.seal_workspace();
    let kinds = workspace_types(db.db())
        .map(|s| (s.name.as_str(), s.kind))
        .collect::<Vec<_>>();
    for (name, kind) in [
        ("A", SymbolKind::Class),
        ("I", SymbolKind::Interface),
        ("E", SymbolKind::Enum),
        ("Mark", SymbolKind::Annotation),
        ("Pair", SymbolKind::Record),
        ("Outer", SymbolKind::Class),
        ("Singleton", SymbolKind::Object),
        ("K", SymbolKind::Class),
        ("Named", SymbolKind::Object),
    ] {
        assert!(kinds.contains(&(name, kind)), "{kinds:?}");
    }
    assert!(
        !kinds
            .iter()
            .any(|(name, _)| ["f", "X", "Alias", "field"].contains(name))
    );
}

#[test]
fn ranked_search_observes_cancellation_at_owner_boundary() {
    let mut db = TestDb::new();
    db.add_java("class A {}");
    db.seal_workspace();
    salsa::Database::cancellation_token(db.db()).cancel();
    let run = std::panic::AssertUnwindSafe(|| {
        all_symbol_matches(db.db(), "A", &SearchScope::Workspace, None)
    });
    assert!(salsa::Cancelled::catch(run).is_err());
}

#[test]
fn reducing_ranked_search_memo_capacity_evicts_older_queries() {
    use parking_lot::Mutex;
    use std::sync::Arc;
    use vlie_ide_symbol_search::workspace_symbols::set_memo_capacity;

    let logs = Arc::new(Mutex::new(None));
    let mut db = TestDb::with_logs(logs.clone());
    let (_, names) = db.add_file_at(
        "src/Names.java",
        "class Alpha {} class Beta {}",
        Language::Java,
    );
    let (other, other_id) = db.add_file_at(
        "outside/Other.java",
        "class Other { int value = 0; }",
        Language::Java,
    );
    db.seal_workspace();
    let assignments = vlie_salsa::ModuleAssignments::new(
        db.db(),
        std::collections::BTreeMap::from([(names, "src".into()), (other_id, "outside".into())]),
        Default::default(),
    );
    db.db_mut().set_module_assignments(assignments);
    let scope = SearchScope::SourceRoot("src".into());
    let mut read_after_edit = |flush: bool| {
        if flush {
            set_memo_capacity(db.db_mut(), 1);
        }
        assert_eq!(
            workspace_symbols(db.db(), "Alpha", &scope)[0].name(),
            "Alpha"
        );
        assert_eq!(workspace_symbols(db.db(), "Beta", &scope)[0].name(), "Beta");
        db.set_file_text(
            other,
            if flush {
                "class Other { int value = 2; }"
            } else {
                "class Other { int value = 1; }"
            },
        );
        *logs.lock() = Some(Vec::new());
        assert_eq!(
            workspace_symbols(db.db(), "Alpha", &scope)[0].name(),
            "Alpha"
        );
        logs.lock()
            .take()
            .unwrap()
            .iter()
            .any(|entry| entry.contains("ranked_symbols("))
    };
    // Editing an excluded module advances the revision without reading the
    // candidate files or their persisted outlines again.
    assert!(!read_after_edit(false));
    assert!(read_after_edit(true));
}

#[test]
fn unicode_queries_match_whole_characters_not_utf8_byte_subsequences() {
    let mut db = TestDb::new();
    // é is C3 A9. The false candidate has those bytes separately in
    // à (C3 A0) and ϩ (CF A9), neither of which is é.
    db.add_java("class àϩ {} class éclair {} class éclairX {} class àϩx {}");
    db.add_kotlin("class àϩKotlin\nclass Étoile\nclass Écliar");
    db.seal_workspace();
    let scope = SearchScope::Workspace;
    for (query, expected) in [
        ("é", vec!["Étoile", "éclair", "Écliar", "éclairX"]),
        ("éx", vec!["éclairX"]),
    ] {
        let mut actual = workspace_symbols(db.db(), query, &scope)
            .into_iter()
            .map(|symbol| symbol.name().to_owned())
            .collect::<Vec<_>>();
        actual.sort_unstable();
        let mut expected = expected.into_iter().map(str::to_owned).collect::<Vec<_>>();
        expected.sort_unstable();
        assert_eq!(actual, expected, "{query}");
    }
    let typo = workspace_symbols(db.db(), "éclair", &scope);
    assert!(
        typo.iter().any(|symbol| symbol.name() == "Écliar"),
        "{typo:?}"
    );
    assert!(
        typo.iter().all(|symbol| !symbol.name().starts_with("àϩ")),
        "{typo:?}"
    );
}

#[test]
fn same_name_lexical_ties_use_paths_even_when_file_ids_change() {
    use vlie_ide_symbol_search::workspace_symbols::FoundSymbol;
    for order in [
        ["z/Last.java", "a/First.java"],
        ["a/First.java", "z/Last.java"],
    ] {
        let mut db = TestDb::new();
        for path in order {
            db.add_file_at(
                path,
                "class Owner { void needle() {} void needle(int n) {} }",
                Language::Java,
            );
        }
        db.add_file_at("m/Middle.kt", "fun needle() {}", Language::Kotlin);
        db.seal_workspace();
        let scope = SearchScope::Workspace;
        let hits = all_symbol_matches(db.db(), "needle", &scope, Some(SymbolKind::Method));
        let positions = hits
            .iter()
            .map(|hit| {
                let FoundSymbol::Workspace(symbol) = hit else {
                    panic!("expected workspace declaration")
                };
                let source = db.db().lookup_file(symbol.file).unwrap();
                (source.path(db.db()).as_str(), symbol.range.start())
            })
            .collect::<Vec<_>>();
        assert_eq!(
            positions.iter().map(|(path, _)| *path).collect::<Vec<_>>(),
            ["a/First.java", "a/First.java", "z/Last.java", "z/Last.java"]
        );
        assert!(positions[0].1 < positions[1].1);
        assert!(positions[2].1 < positions[3].1);
        let all_kinds = symbol_matches(db.db(), "needle", &scope);
        assert_eq!(all_kinds.total, 5);
        assert_eq!(all_kinds.symbols.len(), 5);
    }
}

#[test]
fn removing_and_restoring_a_name_changes_exact_and_fuzzy_indexes_together() {
    let mut db = TestDb::new();
    let (a, a_id) = db.add_file_at(
        "a/A.java",
        "class A { void matchName() {} void matchName(int n) {} }",
        Language::Java,
    );
    let (b, b_id) = db.add_file_at("b/B.kt", "fun matchName() = 0", Language::Kotlin);
    db.seal_workspace();
    let scope = SearchScope::Workspace;
    assert_eq!(declaring_files(db.db(), "matchName"), [a_id, b_id]);
    assert_eq!(symbol_matches(db.db(), "matchName", &scope).total, 3);
    db.set_file_text(a, "class A { void newName() {} }");
    assert_eq!(declaring_files(db.db(), "matchName"), [b_id]);
    assert_eq!(symbol_matches(db.db(), "matchName", &scope).total, 1);
    assert_eq!(declaring_files(db.db(), "newName"), [a_id]);
    db.set_file_text(b, "fun matchname() = 0");
    assert!(declaring_files(db.db(), "matchName").is_empty());
    assert_eq!(declaring_files(db.db(), "matchname"), [b_id]);
    assert_eq!(symbol_matches(db.db(), "matchName", &scope).total, 1);
    db.set_file_text(a, "class A { void matchName() {} }");
    let ranked = symbol_matches(db.db(), "matchName", &scope);
    assert_eq!(ranked.total, 2);
    assert_eq!(ranked.symbols[0].name(), "matchName");
}

#[test]
fn mixed_ranked_results_count_unique_library_declarations_and_preserve_the_unbounded_order() {
    use vlie_test_mocks::{MemoryBinaryArchiveReader, abstract_class};
    let mut db = TestDb::new();
    let mut source = String::new();
    for i in 0..180 {
        source.push_str(&format!("class Entry{i} {{ void entry() {{}} }}\n"));
    }
    let (file, _) = db.add_java(&source);
    db.seal_workspace();
    let mut reader = MemoryBinaryArchiveReader::default();
    let encoded = (0..100)
        .map(|i| {
            let binary = format!("lib/Entry{i}");
            let bytes = abstract_class(&binary, &format!("Entry{i}.java"), &[("entry", "()V")]);
            (format!("{binary}.class"), bytes)
        })
        .collect::<Vec<_>>();
    let entries = encoded
        .iter()
        .map(|(path, bytes)| (path.as_str(), bytes.as_slice()))
        .collect::<Vec<_>>();
    let first = reader.insert_zip("/virtual/first.jar".into(), &entries);
    let second = reader.insert_zip("/virtual/second.jar".into(), &entries);
    let count = reader.read_counter();
    reader.install(db.db_mut(), vec![first, second]);
    assert_eq!(
        symbol_matches(db.db(), "entry", &SearchScope::Workspace).total,
        360
    );
    assert_eq!(count.load(std::sync::atomic::Ordering::Relaxed), 0);
    let scope = SearchScope::WorkspaceAndDeps;
    let all = all_symbol_matches(db.db(), "entry", &scope, None);
    assert_eq!(all.len(), 560);
    let bounded = symbol_matches(db.db(), "entry", &scope);
    assert_eq!(bounded.total, all.len());
    assert_eq!(bounded.symbols, all[..256]);
    let methods = all_symbol_matches(db.db(), "entry", &scope, Some(SymbolKind::Method));
    assert_eq!(methods.len(), 280);
    assert_eq!(
        methods
            .iter()
            .filter(|s| matches!(s, FoundSymbol::Library(_)))
            .count(),
        100
    );
    assert!(methods.iter().all(|symbol| symbol.name() == "entry"));
    assert_eq!(count.load(std::sync::atomic::Ordering::Relaxed), 2);
    file.set_text(db.db_mut())
        .to(SourceText::from("class Replacement {}"));
    let changed = symbol_matches(db.db(), "entry", &scope);
    assert_eq!(changed.total, 200);
    assert!(
        changed
            .symbols
            .iter()
            .all(|symbol| matches!(symbol, FoundSymbol::Library(_)))
    );
    assert_eq!(count.load(std::sync::atomic::Ordering::Relaxed), 2);
}

#[test]
fn dependency_symbol_search_checks_cancellation_and_keeps_warm_results() {
    use vlie_salsa::{CallCancellation, Cancelled};
    use vlie_test_mocks::{MemoryBinaryArchiveReader, abstract_class};

    let mut db = TestDb::new();
    db.add_java("class Workspace { int rankedNeedle; }");
    db.seal_workspace();
    let mut reader = MemoryBinaryArchiveReader::default();
    let class = abstract_class(
        "p/RankedNeedle",
        "RankedNeedle.java",
        &[("rankedNeedle", "()I")],
    );
    let jar = reader.insert_zip(
        "virtual/rank.jar".into(),
        &[("p/RankedNeedle.class", &class)],
    );
    reader.install(db.db_mut(), vec![jar]);
    let scope = SearchScope::WorkspaceAndDeps;
    let ranked = all_symbol_matches(db.db(), "rankedNeedle", &scope, None);
    assert_eq!(ranked.len(), 3);
    for bounded in [false, true] {
        let handle = db.db().clone();
        let cancellation = CallCancellation::default();
        cancellation.attach(&handle);
        cancellation.cancel();
        let result = Cancelled::catch(std::panic::AssertUnwindSafe(|| {
            if bounded {
                workspace_symbols(&handle, "rankedNeedle", &scope)
            } else {
                all_symbol_matches(&handle, "rankedNeedle", &scope, None)
            }
        }));
        assert!(result.is_err());
        assert!(cancellation.finish());
        assert_eq!(
            all_symbol_matches(db.db(), "rankedNeedle", &scope, None),
            ranked
        );
    }
}
