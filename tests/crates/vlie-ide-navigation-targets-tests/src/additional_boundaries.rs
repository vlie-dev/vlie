// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::TextSize;
use vlie_hir_queries::DefKind;
use vlie_ide_navigation_targets::{
    structure_links::{LinkTarget, document_links},
    target,
};
use vlie_ide_symbol_queries::{SymbolKind, document::SyntaxDocument};
use vlie_ide_symbol_search::workspace_symbols::LibrarySymbol;
use vlie_salsa::{Language, TestDb};
use vlie_test_mocks::{MemoryBinaryArchiveReader, abstract_class, class_file};

#[test]
fn nested_library_binary_and_internal_names_select_the_same_declaration() {
    let outer = class_file("p/Outer", 52);
    let inner = abstract_class(
        "p/Outer$Inner",
        "Outer.java",
        &[("choose", "(I)V"), ("choose", "(J)V")],
    );
    let mut reader = MemoryBinaryArchiveReader::default();
    let jar = reader.insert_zip(
        "virtual/nested.jar".into(),
        &[("p/Outer.class", &outer), ("p/Outer$Inner.class", &inner)],
    );
    let mut db = TestDb::new();
    db.seal_workspace();
    reader.install(db.db_mut(), vec![jar]);
    let named = target::resolve_target(db.db(), "p.Outer.Inner").unwrap();
    for spelling in ["p.Outer$Inner", "p/Outer$Inner", "p.Outer.Inner"] {
        assert!(
            target::resolve_target(db.db(), spelling).unwrap() == named,
            "{spelling}"
        );
    }
    assert_eq!(
        target::top_level_class(db.db(), "p.Outer.Inner").as_deref(),
        Some("p.Outer")
    );
    let member = target::resolve_target(db.db(), "p.Outer.Inner#choose(int)").unwrap();
    for spelling in [
        "p.Outer$Inner#choose(int)",
        "p/Outer$Inner#choose(int)",
        "p.Outer.Inner#choose(int)",
    ] {
        assert!(
            target::resolve_target(db.db(), spelling).unwrap() == member,
            "{spelling}"
        );
    }
    let symbol = LibrarySymbol {
        name: "choose".into(),
        fqn: "p.Outer.Inner.choose".into(),
        container: "p.Outer.Inner".into(),
        kind: SymbolKind::Method,
    };
    let found = target::indexed_declarations(db.db(), &symbol);
    assert_eq!(found.len(), 2);
    assert!(found.contains(&member));
    for declaration in found {
        let canonical = target::canonical_target(db.db(), declaration).unwrap();
        assert!(target::resolve_target(db.db(), &canonical).unwrap() == declaration);
    }
}

#[test]
fn positions_distinguish_same_named_local_bindings_and_packages_have_no_canonical_target() {
    let mut db = TestDb::new();
    for (path, source, language) in [
        (
            "src/A.java",
            "package p; class A { void f() { { int local = 1; int x = local; } { int local = 2; int y = local; } } }",
            Language::Java,
        ),
        (
            "src/A.kt",
            "package p\nfun f() { val local = 1; run { val local = 2; local }; local }\nfun run(block: () -> Unit) {}",
            Language::Kotlin,
        ),
    ] {
        db.add_file_at(path, source, language);
    }
    db.seal_workspace();
    for (path, language) in [
        ("src/A.java", Language::Java),
        ("src/A.kt", Language::Kotlin),
    ] {
        let file = target::source_file(db.db(), path).unwrap();
        let source = file.content(db.db());
        let positions: Vec<_> = source
            .match_indices("local = ")
            .map(|(offset, _)| {
                target::declaration_at_position(db.db(), file, TextSize::of(&source[..offset]))
                    .unwrap()
            })
            .collect();
        assert_eq!(positions.len(), 2, "{language:?}");
        assert!(
            positions
                .iter()
                .all(|symbol| matches!(symbol, DefKind::Local { .. }))
        );
        assert!(positions[0] != positions[1]);
        let canonical: Vec<_> = positions
            .iter()
            .map(|&symbol| target::canonical_target(db.db(), symbol).unwrap())
            .collect();
        assert_ne!(canonical[0], canonical[1]);
        for (&symbol, spelling) in positions.iter().zip(canonical) {
            assert!(target::resolve_target(db.db(), &spelling).unwrap() == symbol);
            let (selected, _) = target::resolve_position(db.db(), &spelling)
                .unwrap()
                .unwrap();
            assert!(selected == file);
        }
        let package =
            target::declaration_at_position(db.db(), file, TextSize::of("package ")).unwrap();
        assert!(matches!(package, DefKind::Package(_)));
        assert!(matches!(
            target::canonical_target(db.db(), package),
            Err(target::TargetError::Unnameable)
        ));
    }
}

#[test]
fn every_text_holding_token_kind_reports_complete_unicode_url_ranges() {
    for (language, source, expected) in [
        (
            Language::Java,
            "// é https://one.test/a.\n/* https://two.test/b */\n/** {@link A} https://three.test/c */ class A { String text = \"https://four.test/d\"; String block = \"\"\"\nhttps://five.test/e\n\"\"\"; }",
            vec![
                "https://one.test/a",
                "https://two.test/b",
                "https://three.test/c",
                "https://four.test/d",
                "https://five.test/e",
            ],
        ),
        (
            Language::Kotlin,
            "// 界 https://one.test/a.\n/* https://two.test/b */\n/** [A] https://three.test/c */ class A\nval text = \"https://four.test/d ${1} https://five.test/e\"\nval raw = \"\"\"https://six.test/f\"\"\"",
            vec![
                "https://one.test/a",
                "https://two.test/b",
                "https://three.test/c",
                "https://four.test/d",
                "https://five.test/e",
                "https://six.test/f",
            ],
        ),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(source, language).0;
        db.seal_workspace();
        let links = document_links(db.db(), &SyntaxDocument::File(file));
        assert!(
            links
                .windows(2)
                .all(|pair| pair[0].0.end() <= pair[1].0.start())
        );
        let mut urls = Vec::new();
        let mut declarations = Vec::new();
        for (range, target) in links {
            assert!(
                source.is_char_boundary(range.start().into())
                    && source.is_char_boundary(range.end().into())
            );
            match target {
                LinkTarget::Url(url) => {
                    assert_eq!(&source[range], url.as_str());
                    urls.push(url.to_string());
                }
                LinkTarget::Declaration => declarations.push(&source[range]),
            }
        }
        assert_eq!(urls, expected, "{language:?}");
        assert_eq!(declarations, ["A"]);
    }
}

#[test]
fn multi_release_archive_targets_follow_release_views_of_the_same_binary_bytes() {
    let mut base = abstract_class("p/Api", "Api.java", &[("base", "()V")]);
    let mut version = abstract_class("p/Api", "Api.java", &[("modern", "()V")]);
    base[6..8].copy_from_slice(&52u16.to_be_bytes());
    version[6..8].copy_from_slice(&55u16.to_be_bytes());
    let mut db = TestDb::new();
    db.seal_workspace();
    crate::library_fixture::without_sources(&mut db);
    let mut previous_hash = None;
    let mut previous_document: Option<(
        std::sync::Arc<vlie_ide_symbol_queries::archive::LibraryDocument>,
        TextSize,
    )> = None;
    for (release, method, absent) in [(8, "base", "modern"), (11, "modern", "base")] {
        let mut reader = MemoryBinaryArchiveReader::default();
        let mut jar = reader.insert_zip(
            "virtual/multi-release.jar".into(),
            &[
                (
                    "META-INF/MANIFEST.MF",
                    b"Manifest-Version: 1.0\nMulti-Release: true\n\n",
                ),
                ("p/Api.class", &base),
                ("META-INF/versions/11/p/Api.class", &version),
            ],
        );
        if let Some(hash) = previous_hash {
            assert_eq!(jar.hash, hash);
        }
        previous_hash = Some(jar.hash);
        jar.release = Some(release);
        reader.install(db.db_mut(), vec![jar]);
        let name = format!("p.Api#{method}");
        let symbol = target::resolve_target(db.db(), &name).unwrap();
        assert_eq!(target::canonical_target(db.db(), symbol).unwrap(), name);
        assert!(matches!(
            target::resolve_target(db.db(), &format!("p.Api#{absent}")),
            Err(target::TargetError::NotFound)
        ));
        let item =
            vlie_ide_navigation_targets::navigation_ext::callable_item(db.db(), &symbol).unwrap();
        let vlie_ide_navigation_targets::Destination::Library(location) = item.target else {
            panic!("expected library item")
        };
        assert!(
            location.document.archive.ends_with(&format!("-{release}")),
            "{}",
            location.document.archive
        );
        if let Some((document, offset)) = previous_document {
            assert!(
                vlie_ide_navigation_targets::navigation_ext::library_moniker(
                    db.db(),
                    &document,
                    offset
                )
                .is_none()
            );
        }
        previous_document = Some((location.document, location.focus_range.start()));
    }
}
