// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use salsa::Setter;
use vlie_salsa::TestDb;

use smol_str::SmolStr;
use std::sync::Arc;
use vlie_core::FileId;
use vlie_ide_symbol_queries::SearchScope;
use vlie_ide_symbol_search::workspace_symbols::matching::{humps, score};
use vlie_ide_symbol_search::workspace_symbols::*;
use vlie_salsa::{Db as _, SourceFile, VlieDatabase};

/// REQ-8357, REQ-8601: an edit rebuilds its own module's index and no
/// other.
#[test]
fn an_edit_rebuilds_only_its_module() {
    let mut db = TestDb::new();
    let (a_file, a_id) = db.add_java("package a;\nclass Alpha {}");
    let (_, b_id) = db.add_java("package b;\nclass Beta {}");
    db.seal_workspace();
    let by_file = BTreeMap::from([(a_id, SmolStr::new("a")), (b_id, SmolStr::new("b"))]);
    // No module edges stated, so each module sees every other.
    let assignments = vlie_salsa::ModuleAssignments::new(db.db(), by_file, BTreeMap::new());
    db.db_mut().set_module_assignments(assignments);
    let type_names = |db: &TestDb| {
        workspace_types(db.db())
            .map(|s| s.name.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(type_names(&db), ["Alpha", "Beta"]);
    assert_eq!(
        names(&workspace_symbols(db.db(), "Beta", &SearchScope::Workspace)),
        ["Beta"]
    );
    REBUILT.with(|r| r.borrow_mut().clear());

    a_file
        .set_text(db.db_mut())
        .to(vlie_salsa::SourceText::from(
            "package a;\nclass Alpha {}\nclass Gamma {}",
        ));
    assert_eq!(
        names(&workspace_symbols(
            db.db(),
            "Gamma",
            &SearchScope::Workspace
        )),
        ["Gamma"]
    );
    assert_eq!(type_names(&db), ["Alpha", "Gamma", "Beta"]);
    assert_eq!(REBUILT.with(|r| r.borrow().clone()), [SmolStr::new("a")]);
}

fn names(found: &[FoundSymbol]) -> Vec<&str> {
    found
        .iter()
        .map(|s| match s {
            FoundSymbol::Workspace(s) => s.name.as_str(),
            FoundSymbol::Library(s) => s.name.as_str(),
        })
        .collect()
}

#[test]
fn humps_split_on_case_digits_and_underscores() {
    assert_eq!(
        humps("parseHTTP2_Response"),
        ["parse", "HTTP", "2", "Response"]
    );
    assert!(camel_case_matches("NullPointerException", "NuPoEx"));
    assert!(!camel_case_matches("NullPointerException", "NPX"));
}

/// ADR-0452: a warm start reads an unchanged file's stored outline,
/// which names the file by this process's id.
#[test]
fn a_stored_outline_serves_the_unchanged_file_under_its_new_id() {
    use vlie_core::ContentHash;
    use vlie_salsa::{AvailabilityLevel, Language, Persisted, PersistedReader as _, VlieDatabase};
    use vlie_store::{Table, path_key};
    use vlie_test_mocks::{MemoryPersistedReader, MemoryTextLoader};

    let text = "package p; class A { int size; void grow() {} }";
    let file = |db: &VlieDatabase, id: u32| {
        SourceFile::new(
            db,
            FileId::new(id),
            vlie_salsa::SourceText::from(text),
            ContentHash::of(text),
            Language::Java,
            "p/A.java".into(),
        )
    };
    let mut cold = VlieDatabase::new();
    cold.set_availability(AvailabilityLevel::FullyParsed);
    let a = file(&cold, 1);
    let expected = file_symbols(&cold, a);
    assert!(expected.iter().any(|s| s.name == "grow"));
    let bytes = vlie_item_tree::persist::erased::<OutlineIndex>()
        .encode(&cold, a)
        .unwrap();
    let hash = ContentHash::of(text);
    let reader = Arc::new(MemoryPersistedReader::new());
    reader.insert(
        Table::Symbols.name(),
        path_key(&reader.identity("p/A.java", None), hash.as_bytes()).to_vec(),
        bytes,
    );

    let mut warm = VlieDatabase::new();
    warm.set_availability(AvailabilityLevel::FullyParsed);
    let a = file(&warm, 9);
    let (loader, _) = MemoryTextLoader::with_text(text);
    let loader = Arc::new(loader);
    a.set_text(&mut warm)
        .to(vlie_salsa::SourceText::try_lazy(hash, loader.clone()).unwrap());
    a.set_persisted(&mut warm).to(Some(Persisted {
        content_hash: hash,
        tables_mask: Table::Symbols.bit(),
        reader,
    }));
    let loaded = vlie_item_tree::persist::stored::<OutlineIndex>(&warm, a).unwrap();
    assert_eq!(loaded.len(), expected.len());
    assert!(loaded.iter().all(|s| s.file == FileId::new(9)));
    assert_eq!(loaded[0].name, expected[0].name);
    assert_eq!(loaded[0].range, expected[0].range);

    let id = a.file_id(&warm);
    warm.insert_file(id, a);
    let workspace = vlie_salsa::Workspace::new(&warm, Arc::from([id]));
    warm.set_workspace(workspace);
    TYPE_READS.set(0);
    for _ in 0..2 {
        let types: Vec<_> = workspace_types(&warm)
            .map(|s| (s.name.as_str(), s.file))
            .collect();
        assert_eq!(types, [("A", id)]);
    }
    assert_eq!(TYPE_READS.get(), 1);
    assert_eq!(declaring_files(&warm, "grow"), [id]);
    assert_eq!(
        workspace_symbols(&warm, "grow", &SearchScope::Workspace)[0].name(),
        "grow"
    );
    assert_eq!(loader.load_count(), 0);
}

/// The workspace declarations matching `query` across the workspace.
fn search(db: &VlieDatabase, query: &str) -> Vec<FileSymbol> {
    workspace_symbols(db, query, &SearchScope::Workspace)
        .into_iter()
        .filter_map(|found| match found {
            FoundSymbol::Workspace(symbol) => Some(symbol),
            FoundSymbol::Library(_) => None,
        })
        .collect()
}

/// A query that matches more than [`LIMIT`] declarations returns the
/// best [`LIMIT`], in rank order, as sorting all of them would.
#[test]
fn a_broad_query_keeps_the_best_of_its_matches() {
    let mut db = TestDb::new();
    let mut text = String::from("package p;\n");
    for n in 0..(LIMIT + 40) {
        text.push_str(&format!("class Item{n} {{}}\n"));
    }
    text.push_str("class Item {}\n");
    db.add_java(&text);
    db.seal_workspace();
    let found = search(db.db(), "Item");
    assert_eq!(found.len(), LIMIT);
    assert_eq!(found[0].name, "Item");
    let lengths: Vec<usize> = found.iter().map(|s| s.name.len()).collect();
    assert!(lengths.windows(2).all(|w| w[0] <= w[1]), "{lengths:?}");
    // Every one-digit and two-digit name made the cut before any
    // three-digit one.
    assert!(found.iter().any(|s| s.name == "Item99"));
    assert!(found.iter().all(|s| s.name != "Item295"));
}

#[test]
fn score_ranks_all_tiers_consistently_for_ascii_and_unicode() {
    let check = |name: &str, query: &str, expected: u32| {
        let lowered = query.to_lowercase();
        assert_eq!(
            score(name, query, &lowered),
            expected,
            "name={name:?} query={query:?}"
        );
    };
    check("Null", "Null", 1001);
    check("Null", "null", 1000);
    check("AbstractDeserializer", "AD", 900);
    check("NullPointer", "Null", 801);
    check("NullPointer", "null", 800);
    check("NullPointerException", "npe", 600);
    check("checkNull", "null", 500);
    check("NullPointerChecker", "nr", 300);
    check("Pointer", "Pionter", 100);
    check("café", "CAFÉ", 1000);
    check("café", "café", 1001);
    check("kelvin", "\u{212A}", 800);
}

#[test]
fn camel_case_handles_adversarial_humps_without_backtracking() {
    let name = format!("{}X", "Aa".repeat(30) + &"Bb".repeat(30));
    let query = format!("{}x", "a".repeat(30));
    assert!(!camel_case_matches(&name, &query));
    // Long repeated hump and query must complete linearly without suffix rescanning.
    let long_name = format!("A{}B", "a".repeat(5_000));
    let long_match = format!("{}b", "a".repeat(5_000));
    let long_miss = format!("{}z", "a".repeat(5_000));
    assert!(camel_case_matches(&long_name, &long_match));
    assert!(!camel_case_matches(&long_name, &long_miss));
    // Expanding Unicode case folding (U+0130 -> "i\u{0307}") must fold the whole hump.
    assert!(camel_case_matches("ÜberÄpfel", "üä"));
    assert!(camel_case_matches("İstanbulCity", "İC"));
    assert!(camel_case_matches("İstanbulCity", "i\u{0307}c"));
    assert!(camel_case_matches("İstanbulCity", "i\u{0307}sC"));
    assert_eq!(score("İstanbulCity", "İC", &"İC".to_lowercase()), 900);
    assert!(!camel_case_matches("NullPointer", ""));
}

#[test]
fn invalid_or_stale_persisted_outlines_never_produce_a_wrong_symbol() {
    use vlie_core::ContentHash;
    use vlie_salsa::{Persisted, PersistedReader as _};
    use vlie_store::{Table, path_key};
    use vlie_test_mocks::MemoryPersistedReader;

    let old_text = "class Old {}";
    let (old_db, old_file) = TestDb::single_java(old_text);
    let encoded = vlie_item_tree::persist::erased::<OutlineIndex>()
        .encode(old_db.db(), old_file)
        .unwrap();
    let text = "class Current { int field; }";
    for (payload, matching_hash, advertised, corrupt) in [
        (None, true, true, false),
        (Some(encoded.clone()), false, true, false),
        (Some(encoded), true, false, false),
        (Some(vec![0]), true, true, true),
    ] {
        let (mut db, file) = TestDb::single_java(text);
        db.seal_workspace();
        let hash = ContentHash::of(text);
        let reader = Arc::new(MemoryPersistedReader::new());
        if let Some(bytes) = payload {
            let identity = reader.identity(file.path(db.db()), None);
            reader.insert(
                Table::Symbols.name(),
                path_key(&identity, hash.as_bytes()).to_vec(),
                bytes,
            );
        }
        file.set_persisted(db.db_mut()).to(Some(Persisted {
            content_hash: if matching_hash {
                hash
            } else {
                ContentHash::of(old_text)
            },
            tables_mask: if advertised { Table::Symbols.bit() } else { 0 },
            reader: reader.clone(),
        }));
        assert_eq!(
            file_symbols(db.db(), file)
                .iter()
                .map(|symbol| symbol.name.as_str())
                .collect::<Vec<_>>(),
            ["Current", "field"]
        );
        assert!(declaring_files(db.db(), "Old").is_empty());
        assert_eq!(declaring_files(db.db(), "Current"), [file.file_id(db.db())]);
        assert_eq!(
            workspace_types(db.db())
                .map(|symbol| symbol.name.as_str())
                .collect::<Vec<_>>(),
            ["Current"]
        );
        assert_eq!(
            symbol_matches(db.db(), "Current", &SearchScope::Workspace).total,
            1
        );
        assert_eq!(reader.is_corrupt(), corrupt);
    }
}
