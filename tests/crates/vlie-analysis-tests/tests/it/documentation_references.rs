// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_documentation::documentation::{DocTarget, references, resolve_reference};
use vlie_core::Language;
use vlie_hir_queries::DefKind;
use vlie_salsa::{Db, TestDb};
use vlie_syntax_kind::SyntaxKind;

#[test]
fn malformed_javadoc_link_with_early_close_paren_yields_no_reference() {
    let (db, file) = TestDb::single_java("/** {@link foo)bar(int)} */\nclass A {}\n");
    let root = vlie_parse_queries::queries::full_cst(db.db(), file).cst();
    let comment = root
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| t.text().contains("@link"))
        .expect("Javadoc comment");
    let refs = references(&comment, Language::Java);
    assert!(refs.is_empty());
}

#[test]
fn quoted_kdoc_tracks_import_and_declaration_edits() {
    let mut fixture = TestDb::new();
    let (lib, _) = fixture.add_kotlin("package p.`in`\nfun `when`() = 1");
    let (file, _) = fixture
        .add_kotlin("import p.`in`.`when` as `is`\n/** [`is`] [p.`in`.`when`] */\nfun f() {}");
    fixture.seal_workspace();
    let resolved = |db: &dyn Db| {
        let root = vlie_parse_queries::queries::full_cst(db, file).cst();
        let doc = root
            .descendants_with_tokens()
            .filter_map(|e| e.into_token())
            .find(|t| t.kind() == SyntaxKind::DOC_COMMENT)
            .unwrap();
        let text = file.content(db);
        references(&doc, Language::Kotlin)
            .into_iter()
            .map(|range| {
                matches!(
                    resolve_reference(db, file, &doc, &text[range]),
                    Some(DocTarget::Symbol(DefKind::Function(_)))
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(resolved(fixture.db()), [true, true]);
    fixture.set_file_text(file, "/** [`is`] [p.`in`.`when`] */\nfun f() {}");
    assert_eq!(resolved(fixture.db()), [false, true]);
    fixture.set_file_text(lib, "package p.`in`\nfun renamed() = 1");
    assert_eq!(resolved(fixture.db()), [false, false]);
}

#[test]
fn malformed_kdoc_links_leave_the_next_target_intact() {
    for count in [1, 16, 512] {
        let source = format!(
            "/** {}[α] [bad(] [`open] [a..b] [label][β] [url](https://x) */",
            "[".repeat(count)
        );
        let (db, file) = TestDb::single_kotlin(&source);
        let root = vlie_parse_queries::queries::full_cst(db.db(), file).cst();
        let doc = root
            .descendants_with_tokens()
            .filter_map(|e| e.into_token())
            .find(|t| t.kind() == SyntaxKind::DOC_COMMENT)
            .unwrap();
        let names: Vec<_> = references(&doc, Language::Kotlin)
            .into_iter()
            .map(|r| &source[r])
            .collect();
        assert_eq!(names, ["α", "β"]);
    }
}

#[test]
fn kdoc_resolves_aliased_top_level_import() {
    let mut db = TestDb::new();
    db.add_kotlin("package lib\nfun helper() = 1\n");
    let (file, _) =
        db.add_kotlin("package app\nimport lib.helper as h\n/** Calls [h]. */\nfun use() = h()\n");
    db.seal_workspace();
    let root = vlie_parse_queries::queries::full_cst(db.db(), file).cst();
    let comment = root
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| t.text().contains("[h]"))
        .expect("KDoc comment");
    let refs = references(&comment, Language::Kotlin);
    let text = file.content(db.db());
    let h_ref = refs
        .iter()
        .map(|r| &text[*r])
        .find(|r| *r == "h")
        .expect("[h] reference");
    let resolved = resolve_reference(db.db(), file, &comment, h_ref);
    assert!(
        matches!(resolved, Some(DocTarget::Symbol(DefKind::Function(_)))),
        "expected aliased top-level function"
    );
}

#[test]
fn explicit_kdoc_signatures_select_members_and_top_level_overloads() {
    use rowan::TextSize;
    use vlie_analysis_references::references::file_references;

    let source = "class K { fun pick(value: Int) {}\nfun pick(value: String) {} }\nfun top(value: Int) {}\nfun top(value: String) {}\n/** [K#pick(Int)] [K#pick(String)] [top(Int)] [top(String)] [K#pick(Long)] [top(Long)] */\nclass Reader";
    let (mut db, file) = TestDb::single_kotlin(source);
    db.seal_workspace();
    let db = db.db();
    let index = file_references(db, file);
    for (header, expected) in [
        ("pick(value: Int)", "K#pick(Int)"),
        ("pick(value: String)", "K#pick(String)"),
        ("top(value: Int)", "top(Int)"),
        ("top(value: String)", "top(String)"),
    ] {
        let at = TextSize::try_from(source.find(header).unwrap()).unwrap();
        let symbol = vlie_analysis_symbols::navigation::symbol_at(db, file, at).unwrap();
        assert_eq!(
            index
                .documentation_of(&symbol)
                .iter()
                .map(|range| &source[*range])
                .collect::<Vec<_>>(),
            [expected]
        );
    }
    assert_eq!(
        index
            .documentation()
            .map(|(_, ranges)| ranges.len())
            .sum::<usize>(),
        4
    );
}

#[test]
fn explicit_java_documentation_signatures_select_the_written_overload() {
    use rowan::TextSize;
    use vlie_analysis_references::references::file_references;

    let source = "class Text {} class K { void pick(int value) {} void pick(Text value) {} /** {@link K#pick(int)} {@link K#pick(Text)} {@link K#pick(boolean)} */ void reader() {} }";
    let (mut db, file) = TestDb::single_java(source);
    db.seal_workspace();
    let db = db.db();
    let index = file_references(db, file);
    for (header, expected) in [
        ("pick(int value)", "K#pick(int)"),
        ("pick(Text value)", "K#pick(Text)"),
    ] {
        let at = TextSize::try_from(source.find(header).unwrap()).unwrap();
        let symbol = vlie_analysis_symbols::navigation::symbol_at(db, file, at).unwrap();
        assert_eq!(
            index
                .documentation_of(&symbol)
                .iter()
                .map(|range| &source[*range])
                .collect::<Vec<_>>(),
            [expected]
        );
    }
    assert_eq!(
        index
            .documentation()
            .map(|(_, ranges)| ranges.len())
            .sum::<usize>(),
        2
    );
}

#[test]
fn qualified_kdoc_parameter_types_use_each_declarations_imports() {
    use rowan::TextSize;
    use vlie_analysis_references::references::file_references;

    let mut db = TestDb::new();
    db.add_kotlin("package first\nclass Value");
    db.add_kotlin("package second\nclass Value");
    let declarations = "package lib\nimport first.Value as First\nimport second.Value as Second\nclass Box {\nfun take(value: First) {}\nfun take(value: Second) {}\n}\nfun top(value: First) {}\nfun top(value: Second) {}";
    let (library, _) = db.add_kotlin(declarations);
    let comment = "package client\nimport lib.Box\nimport lib.top\nimport first.Value\n/** [Box.take(Value)] [Box.take(first.Value)] [Box.take(second.Value)] [top(first.Value)] [top(second.Value)] [Box.take(third.Value)] */\nclass Reader";
    let (file, _) = db.add_kotlin(comment);
    db.seal_workspace();
    let db = db.db();
    let index = file_references(db, file);
    for (header, expected) in [
        (
            "take(value: First)",
            vec!["Box.take(Value)", "Box.take(first.Value)"],
        ),
        ("take(value: Second)", vec!["Box.take(second.Value)"]),
        ("top(value: First)", vec!["top(first.Value)"]),
        ("top(value: Second)", vec!["top(second.Value)"]),
    ] {
        let at = TextSize::try_from(declarations.find(header).unwrap()).unwrap();
        let symbol = vlie_analysis_symbols::navigation::symbol_at(db, library, at).unwrap();
        assert_eq!(
            index
                .documentation_of(&symbol)
                .iter()
                .map(|range| &comment[*range])
                .collect::<Vec<_>>(),
            expected
        );
    }
    assert_eq!(
        index
            .documentation()
            .map(|(_, ranges)| ranges.len())
            .sum::<usize>(),
        5
    );
}
