// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_documentation::documentation::{DocTarget, references, resolve_reference};
use vlie_core::Language;
use vlie_hir_queries::DefKind;
use vlie_salsa::Db;
use vlie_syntax_kind::SyntaxKind;
use vlie_test_mocks::TestDb;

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
                    resolve_reference(db, file, &doc, &text[range], |_, _, _, _| true),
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
    let resolved = resolve_reference(db.db(), file, &comment, h_ref, |_, _, _, _| true);
    assert!(
        matches!(resolved, Some(DocTarget::Symbol(DefKind::Function(_)))),
        "expected aliased top-level function"
    );
}
