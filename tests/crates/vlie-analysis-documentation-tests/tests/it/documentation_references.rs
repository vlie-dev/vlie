// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! KDoc links between malformed ones, and links whose target an edit of the
//! file or of another one changes.

use vlie_analysis_documentation::documentation::{DocTarget, references, resolve_reference};
use vlie_core::Language;
use vlie_hir_queries::DefKind;
use vlie_salsa::TestDb;

use crate::support::comment_with;

#[test]
fn quoted_kdoc_tracks_import_and_declaration_edits() {
    let mut fixture = TestDb::new();
    let (lib, _) = fixture.add_kotlin("package p.`in`\nfun `when`() = 1");
    let (file, _) = fixture
        .add_kotlin("import p.`in`.`when` as `is`\n/** [`is`] [p.`in`.`when`] */\nfun f() {}");
    fixture.seal_workspace();
    let resolved = |db: &TestDb| {
        let doc = comment_with(db, file, "/**");
        let text = file.content(db.db());
        references(&doc, Language::Kotlin)
            .into_iter()
            .map(|range| {
                let link = &text[range];
                let target = resolve_reference(db.db(), file, &doc, link);
                matches!(target, Some(DocTarget::Symbol(DefKind::Function(_))))
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(resolved(&fixture), [true, true]);
    fixture.set_file_text(file, "/** [`is`] [p.`in`.`when`] */\nfun f() {}");
    assert_eq!(resolved(&fixture), [false, true]);
    fixture.set_file_text(lib, "package p.`in`\nfun renamed() = 1");
    assert_eq!(resolved(&fixture), [false, false]);
}

#[test]
fn malformed_kdoc_links_leave_the_next_target_intact() {
    for count in [1, 16, 512] {
        let source = format!(
            "/** {}[α] [bad(] [`open] [a..b] [label][β] [url](https://x) */",
            "[".repeat(count)
        );
        let (db, file) = TestDb::single_kotlin(&source);
        let names: Vec<_> = references(&comment_with(&db, file, "/**"), Language::Kotlin)
            .into_iter()
            .map(|range| &source[range])
            .collect();
        assert_eq!(names, ["α", "β"], "after {count} openers");
    }
}
