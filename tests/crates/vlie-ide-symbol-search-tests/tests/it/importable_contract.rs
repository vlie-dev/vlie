// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use std::path::PathBuf;
use vlie_core::Language;
use vlie_ide_symbol_search::importable::*;
use vlie_ide_symbol_search::workspace_symbols::{FileSymbol, workspace_types};
use vlie_salsa::{Compilation, CompilationId, FileCompilations, TestDb};
use vlie_test_mocks::{MemoryBinaryArchiveReader, class_file, class_with_inner_classes};

#[test]
fn import_spelling_distinguishes_unnamed_packages_and_nested_types() {
    assert!(!package_is_importable(Language::Java, ""));
    assert!(package_is_importable(Language::Java, "p"));
    assert!(package_is_importable(Language::Kotlin, ""));
    assert!(package_is_importable(Language::Kotlin, "p"));
    assert_eq!(qualified("", "A"), "A");
    assert_eq!(qualified("p.A", "B"), "p.A.B");
    for (fqn, package, simple, top_level) in [
        ("A", "", "A", true),
        ("A.B", "", "B", false),
        ("p.A", "p", "A", true),
        ("p.A.B", "p", "B", false),
        ("p.q.A.B.C", "p.q", "C", false),
    ] {
        let ty = ClasspathType {
            simple: simple.into(),
            fqn: fqn.into(),
            package: package.into(),
        };
        assert_eq!(ty.is_top_level(), top_level, "{fqn}");
    }
}

#[test]
fn workspace_imports_require_each_enclosing_type_to_be_accessible() {
    let mut db = TestDb::new();
    db.add_java("package p; public class Outer { public static class Open {} private static class Secret {} static class Shared {} } class Closed { public static class Child {} }");
    let (own, _) = db.add_java("package p; class Own {}");
    let (other, _) = db.add_java("package q; class Other {}");
    let (kotlin, _) = db.add_kotlin("package q\nclass KotlinUser");
    db.seal_workspace();
    let symbols: Vec<_> = workspace_types(db.db()).collect();
    let symbol = |name| -> &FileSymbol {
        symbols
            .iter()
            .copied()
            .find(|symbol| symbol.name == name)
            .unwrap()
    };
    for (name, same_package, different_package) in [
        ("Outer", true, true),
        ("Open", true, true),
        ("Secret", false, false),
        ("Shared", true, false),
        ("Closed", true, false),
        ("Child", true, false),
    ] {
        let ty = symbol(name);
        assert_eq!(
            workspace_type_is_importable(db.db(), own, ty, "p"),
            same_package,
            "{name}"
        );
        for from in [other, kotlin] {
            assert_eq!(
                workspace_type_is_importable(db.db(), from, ty, "p"),
                different_package,
                "{name}"
            );
        }
    }
    let mut stale = symbol("Open").clone();
    stale.name = "Missing".into();
    assert!(!workspace_type_is_accessible(db.db(), own, &stale, "p"));
    stale.container = "p.Removed".into();
    assert!(!workspace_type_is_accessible(db.db(), own, &stale, "p"));
}

#[test]
fn default_package_can_be_accessible_without_being_importable() {
    let mut db = TestDb::new();
    db.add_java("public class Root { public static class Nested {} }");
    let (java, _) = db.add_java("class User {}");
    let (kotlin, _) = db.add_kotlin("class KotlinUser");
    db.seal_workspace();
    let symbols: Vec<_> = workspace_types(db.db()).collect();
    for name in ["Root", "Nested"] {
        let symbol = symbols
            .iter()
            .copied()
            .find(|symbol| symbol.name == name)
            .unwrap();
        assert!(workspace_type_is_accessible(db.db(), java, symbol, ""));
        assert!(!workspace_type_is_importable(db.db(), java, symbol, ""));
        assert!(workspace_type_is_importable(db.db(), kotlin, symbol, ""));
    }
    assert!(classpath_types(db.db()).is_empty());
    assert!(classpath_type_is_nameable(db.db(), java, "p.Unknown"));
}

#[test]
fn importable_classpath_visibility_uses_each_compilations_copy() {
    let mut archive_view = MemoryBinaryArchiveReader::default();
    let member = [("p/Exported$Nested", Some("p/Exported"), Some("Nested"))];
    let public = class_with_inner_classes("p/Exported", &member, None);
    let mut package_private = class_file("p/Exported", 52);
    // The fixture writes the access flags as the first of seven terminal u16s.
    let access = package_private.len() - 14;
    package_private[access..access + 2].copy_from_slice(&0x20u16.to_be_bytes());
    let nested = class_with_inner_classes("p/Exported$Nested", &member, None);
    let open = archive_view.insert_zip(
        PathBuf::from("/virtual/open.jar"),
        &[
            ("p/Exported.class", &public),
            ("p/Exported$Nested.class", &nested),
        ],
    );
    let closed = archive_view.insert_zip(
        PathBuf::from("/virtual/closed.jar"),
        &[("p/Exported.class", &package_private)],
    );
    let mut db = TestDb::new();
    let (java, java_id) = db.add_java("package q; class User {}");
    let (kotlin, kotlin_id) = db.add_kotlin("package q\nclass User");
    let (own, own_id) = db.add_java("package p; class Own {}");
    let (open_file, open_id) = db.add_java("package q; class OpenUser {}");
    db.seal_workspace();
    let id = |module: &str| CompilationId {
        module: module.into(),
        name: "main".into(),
    };
    let assignments = BTreeMap::from([
        (java_id, id("closed")),
        (kotlin_id, id("closed")),
        (own_id, id("closed")),
        (open_id, id("open")),
    ]);
    let compilations = [
        (id("open"), open.path.clone()),
        (id("closed"), closed.path.clone()),
    ]
    .into_iter()
    .map(|(id, path)| {
        (
            id,
            Compilation {
                archives: Some(vec![path].into()),
                ..Default::default()
            },
        )
    })
    .collect();
    let table = FileCompilations::new(db.db(), assignments, compilations);
    db.db_mut().set_file_compilations(table);
    archive_view.install(db.db_mut(), vec![open, closed]);
    let types = classpath_types(db.db());
    let ty = types.iter().find(|ty| ty.fqn == "p.Exported").unwrap();
    assert!(!classpath_type_is_importable(db.db(), java, ty));
    assert!(!classpath_type_is_importable(db.db(), kotlin, ty));
    assert!(classpath_type_is_importable(db.db(), own, ty));
    assert!(classpath_type_is_importable(db.db(), open_file, ty));
    assert!(classpath_type_is_nameable(db.db(), open_file, "p.Missing"));
    let nested = types
        .iter()
        .find(|ty| ty.fqn == "p.Exported.Nested")
        .unwrap();
    assert!(classpath_type_is_importable(db.db(), open_file, nested));
    assert!(!classpath_type_is_importable(db.db(), java, nested));
    assert!(!classpath_type_is_importable(db.db(), own, nested));
}

#[test]
fn cancellable_iterators_preserve_order_and_observe_cancellation() {
    let db = TestDb::new();
    assert!(cancellable(db.db(), 0..0).next().is_none());
    assert_eq!(
        cancellable(db.db(), 0..2_500).collect::<Vec<_>>(),
        (0..2_500).collect::<Vec<_>>()
    );
    salsa::Database::cancellation_token(db.db()).cancel();
    let cancel = std::panic::AssertUnwindSafe(|| cancellable(db.db(), 0..10).next());
    assert!(salsa::Cancelled::catch(cancel).is_err());
}

#[test]
fn classpath_candidates_are_sorted_and_skip_synthetic_binary_names() {
    let mut archive_view = MemoryBinaryArchiveReader::default();
    let names = [
        "p/Zed",
        "q/Alpha",
        "p/Alpha",
        "p/Outer",
        "p/Outer$Inner",
        "p/Outer$1Local",
        "p/HelpersKt",
        "jdk/internal/Hidden",
        "p/package-info",
        "p/éclair",
        "p/àϩ",
    ];
    let member = [("p/Outer$Inner", Some("p/Outer"), Some("Inner"))];
    let entries: Vec<_> = names
        .iter()
        .map(|name| {
            let bytes = match *name {
                "p/Outer" | "p/Outer$Inner" => class_with_inner_classes(name, &member, None),
                "p/Outer$1Local" => {
                    class_with_inner_classes(name, &[(name, None, Some("Local"))], Some("p/Outer"))
                }
                _ => class_file(name, 52),
            };
            (format!("{name}.class"), bytes)
        })
        .collect();
    let slices: Vec<_> = entries
        .iter()
        .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
        .collect();
    let archive = archive_view.insert_zip(PathBuf::from("/virtual/types.jar"), &slices);
    let mut db = TestDb::new();
    db.add_java("class User {}");
    db.seal_workspace();
    archive_view.install(db.db_mut(), vec![archive]);
    let candidates = classpath_types(db.db());
    let names = candidates
        .iter()
        .map(|ty| (ty.simple.as_str(), ty.fqn.as_str()))
        .collect::<Vec<_>>();
    assert_eq!(
        names,
        [
            ("Alpha", "p.Alpha"),
            ("Alpha", "q.Alpha"),
            ("HelpersKt", "p.HelpersKt"),
            ("Inner", "p.Outer.Inner"),
            ("Outer", "p.Outer"),
            ("Zed", "p.Zed"),
            ("àϩ", "p.àϩ"),
            ("éclair", "p.éclair"),
        ]
    );
    let found = vlie_ide_symbol_search::workspace_symbols::workspace_symbols(
        db.db(),
        "é",
        &vlie_ide_symbol_queries::SearchScope::WorkspaceAndDeps,
    );
    assert_eq!(
        found.iter().map(|symbol| symbol.name()).collect::<Vec<_>>(),
        ["éclair"]
    );
}

#[test]
fn kotlin_internal_imports_require_same_or_friend_compilation() {
    let mut db = TestDb::new();
    let (_, owner) = db.add_kotlin("package p\ninternal class InternalType\nclass PublicType");
    let (own, own_id) = db.add_kotlin("package q\nclass Own");
    let (friend, friend_id) = db.add_kotlin("package q\nclass Friend");
    let (reader, reader_id) = db.add_kotlin("package q\nclass Reader");
    let (hidden, hidden_id) = db.add_kotlin("package q\nclass Hidden");
    db.seal_workspace();
    let id = |module: &str| CompilationId {
        module: module.into(),
        name: "main".into(),
    };
    let owner_comp = id("owner");
    let files = BTreeMap::from([
        (owner, owner_comp.clone()),
        (own_id, owner_comp.clone()),
        (friend_id, id("friend")),
        (reader_id, id("reader")),
        (hidden_id, id("hidden")),
    ]);
    let compilations = BTreeMap::from([
        (owner_comp.clone(), Compilation::default()),
        (
            id("friend"),
            Compilation {
                depends_on: vec![owner_comp.clone()],
                friend_compilations: vec![owner_comp.clone()],
                ..Default::default()
            },
        ),
        (
            id("reader"),
            Compilation {
                depends_on: vec![owner_comp],
                ..Default::default()
            },
        ),
        (id("hidden"), Compilation::default()),
    ]);
    let assignments = vlie_salsa::ModuleAssignments::new(
        db.db(),
        files
            .iter()
            .map(|(&file, id)| (file, id.module.clone()))
            .collect(),
        BTreeMap::from([
            ("owner".into(), vec![]),
            ("friend".into(), vec!["owner".into()]),
            ("reader".into(), vec!["owner".into()]),
            ("hidden".into(), vec![]),
        ]),
    );
    db.db_mut().set_module_assignments(assignments);
    let table = FileCompilations::new(db.db(), files, compilations);
    db.db_mut().set_file_compilations(table);
    let symbols: Vec<_> = workspace_types(db.db()).collect();
    let internal = symbols
        .iter()
        .copied()
        .find(|ty| ty.name == "InternalType")
        .unwrap();
    let public = symbols
        .iter()
        .copied()
        .find(|ty| ty.name == "PublicType")
        .unwrap();
    for (from, internal_accessible, public_accessible) in [
        (own, true, true),
        (friend, true, true),
        (reader, false, true),
        (hidden, false, false),
    ] {
        assert_eq!(
            workspace_type_is_importable(db.db(), from, internal, "p"),
            internal_accessible,
            "internal from {}",
            from.path(db.db())
        );
        assert_eq!(
            workspace_type_is_importable(db.db(), from, public, "p"),
            public_accessible,
            "public from {}",
            from.path(db.db())
        );
    }
}

#[test]
fn replacing_host_archive_updates_import_candidates_and_workspace_symbol_results() {
    use vlie_ide_symbol_queries::SearchScope;
    use vlie_ide_symbol_search::workspace_symbols::workspace_symbols;
    use vlie_test_mocks::abstract_class;

    let mut db = TestDb::new();
    let (java, _) = db.add_java("package reader; class Reader {}");
    let (kotlin, _) = db.add_kotlin("package reader\nclass ReaderKt");
    db.seal_workspace();
    let path = PathBuf::from("/virtual/api.jar");
    let mut first = MemoryBinaryArchiveReader::default();
    let before = abstract_class("p/Old", "Old.java", &[("oldValue", "()I")]);
    let archive = first.insert_zip(path.clone(), &[("p/Old.class", &before)]);
    first.install(db.db_mut(), vec![archive]);
    let candidates = classpath_types(db.db());
    let old = candidates.iter().find(|ty| ty.fqn == "p.Old").unwrap();
    assert!(classpath_type_is_importable(db.db(), java, old));
    assert!(classpath_type_is_importable(db.db(), kotlin, old));
    assert_eq!(
        workspace_symbols(db.db(), "oldValue", &SearchScope::WorkspaceAndDeps)[0].name(),
        "oldValue"
    );

    let mut second = MemoryBinaryArchiveReader::default();
    let after = abstract_class("p/New", "New.java", &[("newValue", "()J")]);
    let archive = second.insert_zip(path, &[("p/New.class", &after)]);
    second.install(db.db_mut(), vec![archive]);
    let candidates = classpath_types(db.db());
    assert!(candidates.iter().all(|ty| ty.fqn != "p.Old"));
    let new = candidates.iter().find(|ty| ty.fqn == "p.New").unwrap();
    assert!(classpath_type_is_importable(db.db(), java, new));
    assert!(classpath_type_is_importable(db.db(), kotlin, new));
    assert!(workspace_symbols(db.db(), "oldValue", &SearchScope::WorkspaceAndDeps).is_empty());
    assert_eq!(
        workspace_symbols(db.db(), "newValue", &SearchScope::WorkspaceAndDeps)[0].name(),
        "newValue"
    );
}

#[test]
fn java_binary_names_that_resemble_facades_and_generated_members_remain_searchable() {
    use vlie_ide_symbol_queries::SearchScope;
    use vlie_ide_symbol_search::workspace_symbols::workspace_symbols;
    use vlie_test_mocks::abstract_class;

    let mut db = TestDb::new();
    let (java, _) = db.add_java("package reader; class Reader {}");
    let (kotlin, _) = db.add_kotlin("package reader\nclass ReaderKt");
    db.seal_workspace();
    let mut view = MemoryBinaryArchiveReader::default();
    let java_class = abstract_class("p/HelpersKt", "HelpersKt.java", &[("price$gross", "()I")]);
    let entry = view.insert_zip(
        PathBuf::from("/virtual/literal.jar"),
        &[("p/HelpersKt.class", &java_class)],
    );
    view.install(db.db_mut(), vec![entry]);
    let candidates = classpath_types(db.db());
    let ty = candidates
        .iter()
        .find(|ty| ty.fqn == "p.HelpersKt")
        .expect("written Java class");
    assert!(classpath_type_is_importable(db.db(), java, ty));
    assert!(classpath_type_is_importable(db.db(), kotlin, ty));
    for query in ["HelpersKt", "price$gross"] {
        let found = workspace_symbols(db.db(), query, &SearchScope::WorkspaceAndDeps);
        assert_eq!(
            found.iter().map(|symbol| symbol.name()).collect::<Vec<_>>(),
            [query]
        );
    }
}

#[test]
fn kotlin_facades_are_excluded_by_metadata_even_when_their_jvm_names_are_custom() {
    use vlie_ide_symbol_queries::{SearchScope, structure::SymbolKind};
    use vlie_ide_symbol_search::workspace_symbols::all_symbol_matches;

    let mut db = TestDb::new();
    let (java, _) = db.add_java("package reader; class Reader {}");
    let (kotlin, _) = db.add_kotlin("package reader\nclass ReaderKt");
    db.seal_workspace();
    let mut reader = MemoryBinaryArchiveReader::default();
    let mapped = reader.insert_archive(
        "/virtual/callables.jar".into(),
        include_bytes!("../../../vlie-binary-library-tests/tests/fixtures/kotlin-callables.jar"),
    );
    let renamed = reader.insert_archive(
        "/virtual/renamed.jar".into(),
        include_bytes!(
            "../../../vlie-binary-library-tests/tests/fixtures/kotlin-renamed-facade.jar"
        ),
    );
    reader.install(db.db_mut(), vec![mapped, renamed]);
    let candidates = classpath_types(db.db());
    assert!(candidates.iter().all(|ty| !matches!(
        ty.fqn.as_str(),
        "lib.calls.Parts" | "lib.calls.CallablesKt" | "lib.calls.Parts__MorePartsKt"
    )));
    // Without a module file, the renamed class stays a candidate until
    // its actual metadata can be checked for a reader's compilation.
    let candidate = candidates
        .iter()
        .find(|ty| ty.fqn == "lib.tools.Tools")
        .unwrap();
    for from in [java, kotlin] {
        assert!(!classpath_type_is_importable(db.db(), from, candidate));
        assert!(!classpath_type_is_nameable(
            db.db(),
            from,
            "lib.calls.CallablesKt"
        ));
    }
    let scope = SearchScope::WorkspaceAndDeps;
    for name in ["Tools", "Parts", "CallablesKt"] {
        assert!(all_symbol_matches(db.db(), name, &scope, Some(SymbolKind::Class)).is_empty());
    }
    let box_class = candidates
        .iter()
        .find(|ty| ty.fqn == "lib.calls.Box")
        .unwrap();
    assert!(classpath_type_is_importable(db.db(), java, box_class));
    assert!(classpath_type_is_importable(db.db(), kotlin, box_class));
}

#[test]
fn dollar_class_names_follow_declared_ownership_in_each_archive_copy() {
    use vlie_ide_symbol_queries::{SearchScope, structure::SymbolKind};
    use vlie_ide_symbol_search::workspace_symbols::{FoundSymbol, all_symbol_matches};

    let mut db = TestDb::new();
    let (java, java_id) = db.add_java("package q; class JavaUser {}");
    let (kotlin, kotlin_id) = db.add_kotlin("package q\nclass KotlinUser");
    db.seal_workspace();
    let mut reader = MemoryBinaryArchiveReader::default();
    let owner = "p/Cost$Gross";
    let child = "p/Cost$Gross$Net$Tax";
    let member = [(child, Some(owner), Some("Net$Tax"))];
    let top = class_with_inner_classes(owner, &member, None);
    let nested = class_with_inner_classes(child, &member, None);
    let local = class_with_inner_classes(
        "p/Cost$Gross$run$Local",
        &[("p/Cost$Gross$run$Local", None, Some("Local"))],
        Some(owner),
    );
    let anonymous = class_with_inner_classes(
        "p/Cost$Gross$1",
        &[("p/Cost$Gross$1", None, None)],
        Some(owner),
    );
    let numeric = class_file("p/Cost$2", 52);
    let package_class = class_file("p/Cost/Gross", 52);
    let literal = reader.insert_zip(
        "literal.jar".into(),
        &[
            ("p/Cost$Gross.class", &top),
            ("p/Cost$Gross$Net$Tax.class", &nested),
            ("p/Cost$Gross$run$Local.class", &local),
            ("p/Cost$Gross$1.class", &anonymous),
            ("p/Cost$2.class", &numeric),
            ("p/Cost/Gross.class", &package_class),
        ],
    );
    let alternate = [("p/Cost$Gross", Some("p/Cost"), Some("Gross"))];
    let parent = class_with_inner_classes("p/Cost", &alternate, None);
    let child = class_with_inner_classes(owner, &alternate, None);
    let member_archive = reader.insert_zip(
        "member.jar".into(),
        &[("p/Cost.class", &parent), ("p/Cost$Gross.class", &child)],
    );
    let id = |module: &str| CompilationId {
        module: module.into(),
        name: "main".into(),
    };
    let table = FileCompilations::new(
        db.db(),
        BTreeMap::from([(java_id, id("literal")), (kotlin_id, id("member"))]),
        BTreeMap::from([
            (
                id("literal"),
                Compilation {
                    archives: Some(vec![literal.path.clone()].into()),
                    ..Default::default()
                },
            ),
            (
                id("member"),
                Compilation {
                    archives: Some(vec![member_archive.path.clone()].into()),
                    ..Default::default()
                },
            ),
        ]),
    );
    db.db_mut().set_file_compilations(table);
    reader.install(db.db_mut(), vec![literal, member_archive]);

    let candidates = classpath_types(db.db());
    let names = candidates
        .iter()
        .map(|ty| (ty.simple.as_str(), ty.fqn.as_str()))
        .collect::<Vec<_>>();
    assert_eq!(
        names,
        [
            ("Cost", "p.Cost"),
            ("Cost$2", "p.Cost$2"),
            ("Cost$Gross", "p.Cost$Gross"),
            ("Gross", "p.Cost.Gross"),
            ("Gross", "p.Cost.Gross"),
            ("Net$Tax", "p.Cost$Gross.Net$Tax"),
        ]
    );
    for (fqn, java_expected, kotlin_expected) in [
        ("p.Cost$Gross", true, false),
        ("p.Cost$Gross.Net$Tax", true, false),
        ("p.Cost$2", true, false),
    ] {
        let ty = candidates.iter().find(|ty| ty.fqn == fqn).unwrap();
        assert_eq!(
            classpath_type_is_importable(db.db(), java, ty),
            java_expected,
            "{fqn}"
        );
        assert_eq!(
            classpath_type_is_importable(db.db(), kotlin, ty),
            kotlin_expected,
            "{fqn}"
        );
    }
    for ty in candidates.iter().filter(|ty| ty.fqn == "p.Cost.Gross") {
        assert_eq!(
            classpath_type_is_importable(db.db(), java, ty),
            ty.package == "p.Cost"
        );
        assert_eq!(
            classpath_type_is_importable(db.db(), kotlin, ty),
            ty.package == "p"
        );
    }
    assert!(classpath_type_is_nameable(db.db(), java, "p.Cost.Gross"));
    assert!(classpath_type_is_nameable(db.db(), kotlin, "p.Cost.Gross"));
    let invalid = ClasspathType {
        simple: "Cost$Gross".into(),
        fqn: "p.Cost$Gross".into(),
        package: "invalid.package.longer.than.name".into(),
    };
    assert!(!classpath_type_is_importable(db.db(), java, &invalid));
    let scope = SearchScope::WorkspaceAndDeps;
    for (name, fqn, container) in [
        ("Cost$Gross", "p.Cost$Gross", "p"),
        ("Gross", "p.Cost.Gross", "p.Cost"),
        ("Net$Tax", "p.Cost$Gross.Net$Tax", "p.Cost$Gross"),
        ("Cost$2", "p.Cost$2", "p"),
    ] {
        let found = all_symbol_matches(db.db(), name, &scope, Some(SymbolKind::Class));
        assert!(
            found
                .iter()
                .any(|entry| matches!(entry, FoundSymbol::Library(symbol)
            if symbol.name == name && symbol.fqn == fqn && symbol.container == container)),
            "{name}"
        );
    }
    for name in ["Local", "1"] {
        assert!(
            all_symbol_matches(db.db(), name, &scope, Some(SymbolKind::Class))
                .iter()
                .all(|entry| entry.name() != name)
        );
    }
}

#[test]
fn a_member_class_can_live_in_a_different_archive_from_its_owner() {
    use vlie_ide_symbol_queries::{SearchScope, structure::SymbolKind};
    use vlie_ide_symbol_search::workspace_symbols::{FoundSymbol, all_symbol_matches};

    let mut db = TestDb::new();
    let (java, _) = db.add_java("package q; class User {}");
    let (kotlin, _) = db.add_kotlin("package q\nclass User");
    db.seal_workspace();
    let member = [("p/Outer$Inner", Some("p/Outer"), Some("Inner"))];
    let outer = class_with_inner_classes("p/Outer", &member, None);
    let child = class_with_inner_classes("p/Outer$Inner", &member, None);
    let mut reader = MemoryBinaryArchiveReader::default();
    let a = reader.insert_zip("virtual/outer.jar".into(), &[("p/Outer.class", &outer)]);
    let b = reader.insert_zip(
        "virtual/inner.jar".into(),
        &[("p/Outer$Inner.class", &child)],
    );
    let literal_member = [
        (
            "p/Cost$Gross$Net$Tax",
            Some("p/Cost$Gross"),
            Some("Net$Tax"),
        ),
        (
            "p/Cost$Gross$Net$Tax$Leaf",
            Some("p/Cost$Gross$Net$Tax"),
            Some("Leaf"),
        ),
    ];
    let literal_outer = class_with_inner_classes("p/Cost$Gross", &literal_member, None);
    let literal_child = class_with_inner_classes("p/Cost$Gross$Net$Tax", &literal_member, None);
    let c = reader.insert_zip(
        "virtual/literal-outer.jar".into(),
        &[("p/Cost$Gross.class", &literal_outer)],
    );
    let d = reader.insert_zip(
        "virtual/literal-inner.jar".into(),
        &[("p/Cost$Gross$Net$Tax.class", &literal_child)],
    );
    let leaf = class_with_inner_classes("p/Cost$Gross$Net$Tax$Leaf", &literal_member, None);
    let e = reader.insert_zip(
        "virtual/leaf.jar".into(),
        &[("p/Cost$Gross$Net$Tax$Leaf.class", &leaf)],
    );
    reader.install(db.db_mut(), vec![a, b, c, d, e]);
    let types = classpath_types(db.db());
    let child = types.iter().find(|ty| ty.fqn == "p.Outer.Inner").unwrap();
    assert!(classpath_type_is_importable(db.db(), java, child));
    assert!(classpath_type_is_importable(db.db(), kotlin, child));
    assert!(
        all_symbol_matches(
            db.db(),
            "Inner",
            &SearchScope::WorkspaceAndDeps,
            Some(SymbolKind::Class)
        )
        .iter()
        .any(
            |entry| matches!(entry, FoundSymbol::Library(symbol) if symbol.fqn == "p.Outer.Inner")
        )
    );
    let literal = types
        .iter()
        .find(|ty| ty.fqn == "p.Cost$Gross.Net$Tax")
        .unwrap();
    assert!(classpath_type_is_importable(db.db(), java, literal));
    assert!(classpath_type_is_importable(db.db(), kotlin, literal));
    assert!(all_symbol_matches(db.db(), "Net$Tax", &SearchScope::WorkspaceAndDeps, Some(SymbolKind::Class))
        .iter().any(|entry| matches!(entry, FoundSymbol::Library(symbol) if symbol.fqn == "p.Cost$Gross.Net$Tax")));
    let leaf = types
        .iter()
        .find(|ty| ty.fqn == "p.Cost$Gross.Net$Tax.Leaf")
        .unwrap();
    assert!(classpath_type_is_importable(db.db(), java, leaf));
    assert!(classpath_type_is_importable(db.db(), kotlin, leaf));
    assert!(classpath_type_is_nameable(db.db(), java, &leaf.fqn));
    assert!(classpath_type_is_nameable(db.db(), kotlin, &leaf.fqn));
    assert!(all_symbol_matches(db.db(), "Leaf", &SearchScope::WorkspaceAndDeps, Some(SymbolKind::Class))
        .iter().any(|entry| matches!(entry, FoundSymbol::Library(symbol) if symbol.fqn == "p.Cost$Gross.Net$Tax.Leaf")));
}

#[test]
fn synthetic_and_empty_member_boundaries_are_excluded_in_split_and_unified_archives() {
    use std::collections::BTreeSet;
    use vlie_ide_symbol_queries::{SearchScope, structure::SymbolKind};
    use vlie_ide_symbol_search::workspace_symbols::{FoundSymbol, all_symbol_matches};
    use vlie_test_mocks::class_with_inner_class_flags;

    let members = [
        (
            "p/Outer$Synthetic",
            Some("p/Outer"),
            Some("Synthetic"),
            0x1009,
        ),
        (
            "p/Outer$Synthetic$Hidden",
            Some("p/Outer$Synthetic"),
            Some("Hidden"),
            0x0009,
        ),
        ("p/Outer$", Some("p/Outer"), Some(""), 0x0009),
        ("p/Outer$$Nested", Some("p/Outer$"), Some("Nested"), 0x0009),
        ("p/Outer$Valid", Some("p/Outer"), Some("Valid"), 0x0009),
        (
            "p/Outer$Valid$Leaf",
            Some("p/Outer$Valid"),
            Some("Leaf"),
            0x0009,
        ),
    ];
    let names = [
        "p/Outer",
        "p/Outer$Literal",
        "p/Outer$Synthetic",
        "p/Outer$Synthetic$Hidden",
        "p/Outer$",
        "p/Outer$$Nested",
        "p/Outer$Valid",
        "p/Outer$Valid$Leaf",
    ];
    let classes: Vec<_> = names
        .into_iter()
        .map(|name| {
            (
                format!("{name}.class"),
                class_with_inner_class_flags(name, &members, None),
            )
        })
        .collect();
    let entries: Vec<_> = classes
        .iter()
        .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
        .collect();
    let expected = BTreeSet::from([
        "p.Outer",
        "p.Outer$Literal",
        "p.Outer.Valid",
        "p.Outer.Valid.Leaf",
    ]);
    for split in [false, true] {
        let mut db = TestDb::new();
        let (java, _) = db.add_java("package q; class User {}");
        let (kotlin, _) = db.add_kotlin("package q\nclass User");
        db.seal_workspace();
        let mut reader = MemoryBinaryArchiveReader::default();
        let jars = if split {
            entries
                .iter()
                .enumerate()
                .map(|(at, entry)| {
                    reader.insert_zip(
                        format!("virtual/part{at}.jar").into(),
                        std::slice::from_ref(entry),
                    )
                })
                .collect()
        } else {
            vec![reader.insert_zip("virtual/unified.jar".into(), &entries)]
        };
        reader.install(db.db_mut(), jars);
        let types = classpath_types(db.db());
        assert_eq!(
            types
                .iter()
                .map(|ty| ty.fqn.as_str())
                .collect::<BTreeSet<_>>(),
            expected,
            "split={split}"
        );
        for ty in types.iter() {
            assert!(
                classpath_type_is_importable(db.db(), java, ty),
                "{}",
                ty.fqn
            );
            assert!(
                classpath_type_is_importable(db.db(), kotlin, ty),
                "{}",
                ty.fqn
            );
        }
        let matches = all_symbol_matches(
            db.db(),
            "",
            &SearchScope::WorkspaceAndDeps,
            Some(SymbolKind::Class),
        );
        let actual = matches
            .iter()
            .filter_map(|entry| match entry {
                FoundSymbol::Library(symbol) => Some(symbol.fqn.as_str()),
                _ => None,
            })
            .collect::<BTreeSet<_>>();
        assert_eq!(actual, expected, "split={split}");
    }
}
