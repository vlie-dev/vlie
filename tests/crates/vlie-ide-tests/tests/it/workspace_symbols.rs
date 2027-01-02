// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public workspace and library symbol search contracts.

use std::collections::BTreeMap;

use smol_str::SmolStr;
use vlie_ide_symbol_queries::scope::SearchScope;
use vlie_ide_symbol_queries::structure::SymbolKind;
use vlie_ide_symbol_search::workspace_symbols::{
    FileSymbol, FoundSymbol, all_symbol_matches, declaring_files, symbol_matches, workspace_symbols,
};
use vlie_item_tree::{symbol_units, unit_files};
use vlie_salsa::VlieDatabase;
use vlie_test_mocks::TestDb;

fn names(found: &[FoundSymbol]) -> Vec<&str> {
    found
        .iter()
        .map(|s| match s {
            FoundSymbol::Workspace(s) => s.name.as_str(),
            FoundSymbol::Library(s) => s.name.as_str(),
        })
        .collect()
}

fn workspace() -> TestDb {
    let mut db = TestDb::new();
    db.add_java(
        "package p;\nclass NullPointerChecker { void checkNull() {} int nullCount; }\n\
         class Nullable {}\nclass Null {}",
    );
    db.add_kotlin("package k\nclass Pointer\nfun nothing() {}");
    db.seal_workspace();
    db
}

#[test]
fn matches_rank_exact_prefix_humps_and_subsequence() {
    let db = workspace();
    // `nullCount` matches the query's own letter case, so it ranks
    // above `Nullable`.
    assert_eq!(
        names(&workspace_symbols(db.db(), "null", &SearchScope::Workspace)),
        [
            "Null",
            "nullCount",
            "Nullable",
            "NullPointerChecker",
            "checkNull"
        ]
    );
    assert_eq!(
        names(&workspace_symbols(db.db(), "NPC", &SearchScope::Workspace)),
        ["NullPointerChecker"]
    );
    // Any letter case.
    assert_eq!(
        names(&workspace_symbols(
            db.db(),
            "POINTER",
            &SearchScope::Workspace
        )),
        ["Pointer", "NullPointerChecker"]
    );
}

/// RES-1078 F6: `AD` means `AbstractDeserializer`, so the abbreviation
/// ranks above the prefix matches `ADMIN` and `add` (REQ-1344).
#[test]
fn capitals_on_the_humps_rank_above_a_prefix() {
    let mut db = TestDb::new();
    db.add_java(
        "package p;\nclass AbstractDeserializer {}\nclass ADMIN {}\n\
         class Box { void add() {} }",
    );
    db.seal_workspace();
    assert_eq!(
        names(&workspace_symbols(db.db(), "AD", &SearchScope::Workspace)),
        ["AbstractDeserializer", "ADMIN", "add"]
    );
}

#[test]
fn a_typo_still_finds_the_name() {
    let db = workspace();
    assert_eq!(
        names(&workspace_symbols(
            db.db(),
            "Pionter",
            &SearchScope::Workspace
        )),
        ["Pointer"]
    );
}

#[test]
fn a_symbol_names_its_container_and_file() {
    let db = workspace();
    let found = workspace_symbols(db.db(), "checkNull", &SearchScope::Workspace);
    let FoundSymbol::Workspace(found) = &found[0] else {
        panic!("expected a workspace symbol")
    };
    assert_eq!(found.container, "p.NullPointerChecker");
    assert_eq!(found.kind, SymbolKind::Method);
    let kotlin = workspace_symbols(db.db(), "nothing", &SearchScope::Workspace);
    let FoundSymbol::Workspace(kotlin) = &kotlin[0] else {
        panic!("expected a workspace symbol")
    };
    assert_eq!(
        (kotlin.container.as_str(), kotlin.kind),
        ("k", SymbolKind::Function)
    );
}

/// A file two modules compile has a view in each, at one path. The
/// declaring files name it once, as its first view, though another
/// module's file comes between the views, and name a file once whatever
/// overloads it declares, in Java and Kotlin.
#[test]
fn declaring_files_name_each_physical_file_once() {
    use vlie_salsa::Language;

    for (language, path, shared, other) in [
        (
            Language::Java,
            "shared/Pair.java",
            "class Pair { void pair() {} void pair(int a) {} }",
            "class Other { void pair() {} void pair(int a) {} }",
        ),
        (
            Language::Kotlin,
            "shared/pair.kt",
            "fun pair() {}\nfun pair(a: Int) {}",
            "class Other { fun pair() {}\n fun pair(a: Int) {} }",
        ),
    ] {
        let mut db = TestDb::new();
        let first = db.add_file_at(path, shared, language).1;
        let between = db.add_file_lang(other, language).1;
        let second = db.add_file_at(path, shared, language).1;
        db.seal_workspace();
        let by_file = BTreeMap::from([
            (first, SmolStr::new("a")),
            (between, SmolStr::new("b")),
            (second, SmolStr::new("c")),
        ]);
        let assignments = vlie_salsa::ModuleAssignments::new(db.db(), by_file, BTreeMap::new());
        db.db_mut().set_module_assignments(assignments);
        assert_eq!(declaring_files(db.db(), "pair"), [first, between], "{path}");
    }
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

#[test]
fn a_name_run_preserves_overloads_and_their_source_order_after_an_edit() {
    let mut db = TestDb::new();
    let (a, first) = db.add_java("class A { void café() {} void café(int i) {} }");
    let (_, second) = db.add_java("class B { void café() {} }");
    db.seal_workspace();
    let found = search(db.db(), "CAFÉ");
    assert_eq!(
        found.iter().map(|s| s.file).collect::<Vec<_>>(),
        [first, first, second]
    );
    assert!(found[0].range.start() < found[1].range.start());
    db.set_file_text(a, "class A {}");
    let after = search(db.db(), "CAFÉ");
    assert_eq!(after, found[2..]);
}

/// A source root scope keeps the declarations of the files under it.
#[test]
fn a_source_root_scope_keeps_its_own_files() {
    let mut db = TestDb::new();
    db.add_file_at(
        "/w/core/src/p/Widget.java",
        "package p;\nclass Widget {}",
        vlie_salsa::Language::Java,
    );
    db.add_file_at(
        "/w/app/src/q/WidgetView.java",
        "package q;\nclass WidgetView {}",
        vlie_salsa::Language::Java,
    );
    db.seal_workspace();
    let found = |scope: &SearchScope| -> Vec<String> {
        workspace_symbols(db.db(), "Widget", scope)
            .iter()
            .map(|f| f.name().to_owned())
            .collect()
    };
    assert_eq!(found(&SearchScope::Workspace), ["Widget", "WidgetView"]);
    let core = SearchScope::SourceRoot(std::path::PathBuf::from("/w/core/src"));
    assert_eq!(found(&core), ["Widget"]);
    let none = SearchScope::SourceRoot(std::path::PathBuf::from("/w/other"));
    assert!(found(&none).is_empty());
}

/// A workspace scope reads no classpath, and with no classpath the
/// dependencies add nothing.
#[test]
fn the_dependency_scope_adds_only_classpath_classes() {
    let db = workspace();
    let workspace_only = workspace_symbols(db.db(), "Null", &SearchScope::Workspace);
    let with_deps = workspace_symbols(db.db(), "Null", &SearchScope::WorkspaceAndDeps);
    assert_eq!(workspace_only, with_deps);
    assert!(
        with_deps
            .iter()
            .all(|found| matches!(found, FoundSymbol::Workspace(_)))
    );
}

/// REQ-7432: a symbol search over the dependencies finds an archive's
/// types and the public and protected members of its classes, from the
/// archive's own symbol index.
#[test]
fn the_dependency_scope_finds_library_types_and_members() {
    let archive = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../vlie-binary-library-tests/tests/fixtures/java-fixtures.jar");
    let hash = *vlie_core::ContentHash::of_bytes(&std::fs::read(&archive).unwrap()).as_bytes();
    let mut db = TestDb::new();
    db.add_java("package p; class Builder {}");
    db.seal_workspace();
    let entry = vlie_salsa::JarEntry::new(archive, hash);
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), vec![entry].into());
    db.db_mut().set_classpath(classpath);
    let library = |query: &str| -> Vec<(String, SymbolKind)> {
        workspace_symbols(db.db(), query, &SearchScope::WorkspaceAndDeps)
            .into_iter()
            .filter_map(|found| match found {
                FoundSymbol::Library(symbol) => Some((symbol.fqn.to_string(), symbol.kind)),
                FoundSymbol::Workspace(_) => None,
            })
            .collect()
    };

    assert!(library("Gauge").contains(&("com.example.Gauge".into(), SymbolKind::Interface)));
    assert!(library("Lid").contains(&("com.example.Box.Lid".into(), SymbolKind::Class)));
    // The members of `Gauge` and `Box` take part, a package-private
    // field and a constructor do not.
    let builders = library("builder");
    assert_eq!(
        builders
            .iter()
            .filter(
                |(name, kind)| name == "com.example.Gauge.builder" && *kind == SymbolKind::Method
            )
            .count(),
        1
    );
    assert!(library("task").contains(&("com.example.Box.task".into(), SymbolKind::Method)));
    assert!(
        library("shared")
            .iter()
            .all(|(name, _)| !name.ends_with("Box.shared"))
    );
    assert!(
        library("Box")
            .iter()
            .all(|(name, _)| !name.ends_with("Box.Box"))
    );
    // The workspace's own `Builder` ranks ahead of the library's `builder`.
    let ranked = workspace_symbols(db.db(), "Builder", &SearchScope::WorkspaceAndDeps);
    assert!(matches!(ranked.first(), Some(FoundSymbol::Workspace(_))));
    assert!(ranked.len() > 1);
    // A workspace-only search reads no archive.
    assert!(
        workspace_symbols(db.db(), "builder", &SearchScope::Workspace)
            .iter()
            .all(|found| matches!(found, FoundSymbol::Workspace(_)))
    );
}

/// Replacing the classpath's archive on the same database drops the old
/// archive's symbols from the next answer and brings in the new one's.
#[test]
fn a_changed_classpath_changes_the_library_symbols() {
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../vlie-binary-library-tests/tests/fixtures");
    let entry = |name: &str| {
        let path = fixtures.join(name);
        let hash = *vlie_runtime::hash_classpath_entry_cached(&path)
            .unwrap()
            .as_bytes();
        vlie_salsa::JarEntry::new(path, hash)
    };
    let mut db = TestDb::new();
    db.seal_workspace();
    let use_archive = |db: &mut TestDb, name: &str| {
        let classpath = vlie_salsa::ClasspathInput::new(db.db(), vec![entry(name)].into());
        db.db_mut().set_classpath(classpath);
    };
    let library = |db: &TestDb, query: &str| -> Vec<SmolStr> {
        workspace_symbols(db.db(), query, &SearchScope::WorkspaceAndDeps)
            .into_iter()
            .filter_map(|found| match found {
                FoundSymbol::Library(symbol) => Some(symbol.fqn),
                FoundSymbol::Workspace(_) => None,
            })
            .collect()
    };
    use_archive(&mut db, "java-fixtures.jar");
    assert!(library(&db, "Gauge").contains(&"com.example.Gauge".into()));
    assert!(library(&db, "DataPoint").is_empty());
    use_archive(&mut db, "kotlin-fixtures.jar");
    assert!(library(&db, "Gauge").is_empty());
    assert!(library(&db, "DataPoint").contains(&"com.example.DataPoint".into()));
}

#[test]
fn equal_names_keep_workspace_positions_before_library_qualified_names() {
    let classes = tempfile::tempdir().unwrap();
    for package in ["z", "a"] {
        let dir = classes.path().join(package);
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("Clock.class"), []).unwrap();
    }
    let mut db = TestDb::new();
    db.add_java("package p; class A { class Clock {} } class B { class Clock {} }");
    db.add_java("package q; class Clock {}");
    db.seal_workspace();
    let entry = vlie_salsa::JarEntry::new(classes.path().to_owned(), [0xc1; 16]);
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), vec![entry].into());
    db.db_mut().set_classpath(classpath);

    let found = workspace_symbols(db.db(), "Clock", &SearchScope::WorkspaceAndDeps);
    let containers: Vec<_> = found
        .iter()
        .map(|symbol| match symbol {
            FoundSymbol::Workspace(s) => s.container.as_str(),
            FoundSymbol::Library(s) => s.container.as_str(),
        })
        .collect();
    assert_eq!(containers, ["p.A", "p.B", "q", "a", "z"]);
}

/// The module partition groups the workspace's files by module once,
/// in the order each module's first file comes.
#[test]
fn the_partition_groups_files_by_module() {
    let mut db = TestDb::new();
    let (_, a) = db.add_java("package a;\nclass A {}");
    let (_, b) = db.add_java("package b;\nclass B {}");
    let (_, c) = db.add_java("package a;\nclass C {}");
    db.seal_workspace();
    let by_file = BTreeMap::from([
        (a, SmolStr::new("m1")),
        (b, SmolStr::new("m2")),
        (c, SmolStr::new("m1")),
    ]);
    let assignments = vlie_salsa::ModuleAssignments::new(db.db(), by_file, BTreeMap::new());
    db.db_mut().set_module_assignments(assignments);
    let units = symbol_units(db.db());
    let modules: Vec<&str> = units.iter().map(|u| u.module(db.db()).as_str()).collect();
    assert_eq!(modules, ["m1", "m2"]);
    assert_eq!(&*unit_files(db.db(), units[0]), &[a, c]);
    assert_eq!(&*unit_files(db.db(), units[1]), &[b]);

    let reassigned = BTreeMap::from([
        (a, SmolStr::new("m1")),
        (b, SmolStr::new("m2")),
        (c, SmolStr::new("m3")),
    ]);
    let assignments = vlie_salsa::ModuleAssignments::new(db.db(), reassigned, BTreeMap::new());
    db.db_mut().set_module_assignments(assignments);
    let units = symbol_units(db.db());
    assert_eq!(units.len(), 3);
    assert_eq!(&*unit_files(db.db(), units[0]), &[a]);
    assert_eq!(&*unit_files(db.db(), units[1]), &[b]);
    assert_eq!(units[2].module(db.db()), "m3");
    assert_eq!(&*unit_files(db.db(), units[2]), &[c]);
}

#[test]
fn shared_file_across_compilations_appears_once_in_workspace_symbols() {
    let text = "package p\nclass SharedType\nfun sharedFun() {}\n";
    let mut db = TestDb::new();
    let (_, first) = db.add_file_at("shared/Shared.kt", text, vlie_salsa::Language::Kotlin);
    let (_, second) = db.add_file_at("shared/Shared.kt", text, vlie_salsa::Language::Kotlin);
    db.seal_workspace();
    let by_file = BTreeMap::from([(first, SmolStr::new("a")), (second, SmolStr::new("b"))]);
    let assignments = vlie_salsa::ModuleAssignments::new(db.db(), by_file, BTreeMap::new());
    db.db_mut().set_module_assignments(assignments);
    let found = symbol_matches(db.db(), "SharedType", &SearchScope::Workspace);
    assert_eq!(found.total, 1);
    assert_eq!(found.symbols.len(), 1);
    let all = all_symbol_matches(db.db(), "sharedFun", &SearchScope::Workspace, None);
    assert_eq!(all.len(), 1);
}
