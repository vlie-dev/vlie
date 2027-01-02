// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::TextSize;
use vlie_ide_navigation_targets::{
    Destination, hierarchy_calls, navigation_ext, structure_links, target,
};
use vlie_ide_symbol_queries::{SymbolKind, archive::LibraryDocument, document::SyntaxDocument};
use vlie_salsa::{AvailabilityLevel, CallCancellation, Cancelled, Language, TestDb};

#[test]
fn file_qualified_overloads_accept_the_same_signature_grammar_as_global_targets() {
    let mut db = TestDb::new();
    db.add_file_at(
        "src/Box.java",
        "package p; class Box { void put(int a, long b) {} void put(long a, int b) {} }",
        Language::Java,
    );
    db.add_file_at(
        "src/Other.kt",
        "package p\nclass Other { fun put(a: Int, b: Long) {} }",
        Language::Kotlin,
    );
    db.seal_workspace();
    for (global, local) in [
        ("p.Box#put(int,long)", "src/Box.java::p.Box#put(int, long)"),
        ("p.Box#put(long,int)", "src/Box.java::p.Box#put(long, int)"),
        (
            "p.Other#put(Int,Long)",
            "src/Other.kt::p.Other#put(Int, Long)",
        ),
    ] {
        let expected = target::resolve_target(db.db(), global).unwrap();
        assert!(target::resolve_target(db.db(), local).unwrap() == expected);
        assert!(
            target::resolve_target_in_root(db.db(), "src", local.strip_prefix("src/").unwrap())
                .unwrap()
                == expected
        );
    }
    for malformed in [
        "src/Box.java::p.Box#",
        "src/Box.java::p.Box#put(",
        "src/Box.java::p.Box#put)",
    ] {
        assert!(
            matches!(
                target::resolve_target(db.db(), malformed),
                Err(target::TargetError::Invalid)
            ),
            "{malformed}"
        );
    }
    assert!(matches!(
        target::resolve_target(db.db(), "src/Box.java::p.Box#put(byte,long)"),
        Err(target::TargetError::NotFound)
    ));
}

#[test]
fn absolute_logical_windows_targets_are_independent_of_the_host_platform() {
    let mut db = TestDb::new();
    for path in ["C:/project/src/A.java", "D:/another/B.kt"] {
        if path.ends_with(".java") {
            db.add_file_at(path, "class A {}", Language::Java);
        } else {
            db.add_file_at(path, "class B", Language::Kotlin);
        }
    }
    db.seal_workspace();
    for (absolute, line, name) in [
        ("C:/project/src/A.java::A", "C:/project/src/A.java:1:7", "A"),
        ("D:/another/B.kt::B", "D:/another/B.kt:1:7", "B"),
    ] {
        let expected = target::resolve_target(db.db(), name).unwrap();
        assert!(
            target::resolve_target_in_root(db.db(), "C:/project", absolute).unwrap() == expected
        );
        assert!(target::resolve_target_in_root(db.db(), "C:/project", line).unwrap() == expected);
        assert_eq!(
            target::position_target(db.db(), expected).as_deref(),
            Some(line)
        );
    }
}

#[test]
fn unresolved_definition_does_not_create_destinations_and_refreshes_after_a_header_edit() {
    for (language, text, missing, added) in [
        (
            Language::Java,
            "class Use { Api api; }",
            "class Other {}",
            "class Api {}",
        ),
        (
            Language::Kotlin,
            "class Use(val api: Api)",
            "class Other",
            "class Api",
        ),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(text, language).0;
        let declaration = db.add_file_lang(missing, language).0;
        db.seal_workspace();
        let at = TextSize::of(&text[..text.find("Api").unwrap()]);
        assert!(navigation_ext::definition(db.db(), file, at).is_empty());
        assert!(navigation_ext::declaration(db.db(), file, at).is_empty());
        db.set_file_text(declaration, added);
        let destinations = navigation_ext::definition(db.db(), file, at);
        let [Destination::Workspace(target)] = destinations.as_slice() else {
            panic!("{destinations:?}")
        };
        assert_eq!(&added[target.focus_range], "Api");
        assert_eq!(navigation_ext::declaration(db.db(), file, at), destinations);
        db.set_file_text(declaration, missing);
        assert!(navigation_ext::definition(db.db(), file, at).is_empty());
    }
}

#[test]
fn unavailable_or_unknown_library_documents_have_no_moniker() {
    let db = TestDb::new();
    for language in [Language::Java, Language::Kotlin] {
        let text = if language == Language::Java {
            "package p; public class Box {}"
        } else {
            "package p\nclass Box"
        };
        let document = LibraryDocument {
            archive: "00".repeat(32),
            binary_name: "p/Box".to_owned(),
            language,
            text: text.into(),
            from_source: false,
        };
        let at = TextSize::of(&text[..text.find("Box").unwrap()]);
        assert!(navigation_ext::library_moniker(db.db(), &document, at).is_none());
        assert!(
            navigation_ext::library_moniker(
                db.db(),
                &document,
                TextSize::of(text) + TextSize::from(1)
            )
            .is_none()
        );
    }
}

#[test]
fn library_document_links_are_eager_urls_without_unresolvable_documentation_targets() {
    let db = TestDb::new();
    for (language, source) in [
        (
            Language::Java,
            "/** {@link Box} https://example.org/a */ class Box {}",
        ),
        (
            Language::Kotlin,
            "/** [Box] https://example.org/a */ class Box",
        ),
    ] {
        let document = SyntaxDocument::Library(
            LibraryDocument {
                archive: "00".repeat(32),
                binary_name: "Box".into(),
                language,
                text: source.into(),
                from_source: true,
            }
            .into(),
        );
        let links = structure_links::document_links(db.db(), &document);
        assert_eq!(links.len(), 1);
        assert_eq!(&source[links[0].0], "https://example.org/a");
        assert_eq!(
            links[0].1,
            structure_links::LinkTarget::Url("https://example.org/a".into())
        );
    }
}

#[test]
fn hierarchy_is_gated_on_full_semantics_and_refreshes_ranges_after_caller_edits() {
    let text = "class A { void target() {} void source() { target(); } }";
    let mut db = TestDb::at_availability(AvailabilityLevel::FullyParsed);
    let file = db.add_java(text).0;
    db.seal_workspace();
    let ranges = |db: &TestDb| {
        let target = target::resolve_target(db.db(), "A#target").unwrap();
        let source = target::resolve_target(db.db(), "A#source").unwrap();
        let calls = hierarchy_calls::incoming_calls(db.db(), &target);
        let outgoing = hierarchy_calls::outgoing_calls(db.db(), &source);
        assert_eq!(calls.len(), outgoing.len());
        if let ([incoming], [outgoing]) = (calls.as_slice(), outgoing.as_slice()) {
            assert_eq!(incoming.item.name, "source");
            assert_eq!(outgoing.item.name, "target");
            assert_eq!(incoming.item.kind, SymbolKind::Method);
            assert_eq!(incoming.from_ranges, outgoing.from_ranges);
            incoming.from_ranges.clone()
        } else {
            assert!(calls.is_empty() && outgoing.is_empty());
            Vec::new()
        }
    };
    assert!(ranges(&db).is_empty());
    db.set_availability(AvailabilityLevel::FullSemantic);
    let original = ranges(&db);
    assert_eq!(original.len(), 1);
    let shifted = format!("// move\n{text}");
    db.set_file_text(file, &shifted);
    let moved = ranges(&db);
    assert_eq!(
        moved[0].start(),
        original[0].start() + TextSize::of("// move\n")
    );
    assert_eq!(ranges(&db), moved);
    db.set_file_text(file, "class A { void target() {} void source() {} }");
    assert!(ranges(&db).is_empty());
}

#[test]
fn navigation_observes_cancellation_at_the_public_request_boundary() {
    let text = "/** https://example.org */ class A { void f() {} }";
    let (db, file) = TestDb::single_java(text);
    let cancellation = CallCancellation::default();
    cancellation.attach(db.db());
    cancellation.cancel();
    assert!(
        Cancelled::catch(std::panic::AssertUnwindSafe(|| {
            structure_links::document_links(db.db(), &SyntaxDocument::File(file))
        }))
        .is_err()
    );
    cancellation.finish();
}

#[test]
fn library_hierarchy_items_and_monikers_resolve_to_the_archive_declaration() {
    let source = "import p.Box; class User { Box box; }";
    let (db, file) = crate::library_fixture::box_fixture(source);
    let at = TextSize::of(&source[..source.rfind("Box").unwrap()]);
    let class = target::resolve_target(db.db(), "p.Box").unwrap();
    let vlie_hir_queries::DefKind::Type(tid) = class else {
        panic!("expected library type")
    };
    let class_item = navigation_ext::type_item(db.db(), tid).unwrap();
    assert_eq!(class_item.name, "Box");
    assert_eq!(class_item.kind, SymbolKind::Class);
    assert!(class_item.symbol.is_some());
    assert_eq!(
        navigation_ext::definition(db.db(), file, at).as_slice(),
        std::slice::from_ref(&class_item.target)
    );
    assert_eq!(
        navigation_ext::declaration(db.db(), file, at).as_slice(),
        std::slice::from_ref(&class_item.target)
    );
    assert_eq!(
        navigation_ext::type_definition(
            db.db(),
            file,
            TextSize::of(&source[..source.find("box;").unwrap()])
        ),
        [class_item.target]
    );
    let method = target::resolve_target(db.db(), "p.Box#put").unwrap();
    let method_item = navigation_ext::callable_item(db.db(), &method).unwrap();
    assert_eq!(method_item.kind, SymbolKind::Method);
    assert_eq!(method_item.name, "put");
    let Destination::Library(location) = &method_item.target else {
        panic!("expected archive declaration")
    };
    assert_eq!(&location.document.text[location.focus_range], "put");
    assert_eq!(location.symbol, method_item.symbol);
    let moniker =
        navigation_ext::library_moniker(db.db(), &location.document, location.focus_range.start())
            .unwrap();
    assert_eq!(moniker.kind, vlie_ide_symbol_queries::MonikerKind::Import);
    assert_eq!(
        moniker.unique,
        vlie_ide_symbol_queries::MonikerUnique::Global
    );
    assert!(moniker.identifier.starts_with("p/Box#put("), "{moniker:?}");
    assert!(hierarchy_calls::outgoing_calls(db.db(), &method).is_empty());
}

#[test]
fn library_indexed_declarations_enumerate_each_overload_and_skip_unknown_symbols() {
    use vlie_ide_symbol_search::workspace_symbols::LibrarySymbol;
    let (db, _) = crate::library_fixture::box_fixture("class User {}");
    let symbol = LibrarySymbol {
        name: "take".into(),
        fqn: "p.Box.take".into(),
        container: "p.Box".into(),
        kind: SymbolKind::Method,
    };
    let found = target::indexed_declarations(db.db(), &symbol);
    assert_eq!(found.len(), 2);
    assert!(found[0] != found[1]);
    let names = found
        .iter()
        .map(|&decl| target::canonical_target(db.db(), decl).unwrap())
        .collect::<Vec<_>>();
    assert!(found == target::indexed_declarations(db.db(), &symbol));
    for (name, &decl) in names.iter().zip(&found) {
        assert!(target::resolve_target(db.db(), name).unwrap() == decl);
    }
    let unknown = LibrarySymbol {
        name: "unknown".into(),
        fqn: "p.Box.unknown".into(),
        ..symbol
    };
    assert!(target::indexed_declarations(db.db(), &unknown).is_empty());
    assert_eq!(
        target::top_level_class(db.db(), "p.Box").as_deref(),
        Some("p.Box")
    );
    assert_eq!(target::top_level_class(db.db(), "unknown.Box"), None);
}
