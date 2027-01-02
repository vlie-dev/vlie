// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::TextRange;
use vlie_analysis_symbols::navigation::{declaration_node_at, header_name};
use vlie_syntax_kind::SyntaxKind;

/// The word `context` and the names of the parameters after it name no
/// declaration.
#[test]
fn a_declaration_with_context_parameters_has_its_own_name() {
    let text = "class C {\ncontext(a: String) fun put() {}\n\
                    context(a: String) val size: Int get() = 1 }";
    let (db, file) = vlie_test_mocks::TestDb::single_kotlin(text);
    let root = vlie_parse_queries::queries::full_cst(db.db(), file).cst();
    let names: Vec<_> = root
        .descendants()
        .filter(|node| {
            matches!(
                node.kind(),
                SyntaxKind::KT_FUN_DECL | SyntaxKind::KT_PROPERTY_DECL
            )
        })
        .filter_map(|node| Some(header_name(&node)?.text().to_owned()))
        .collect();
    assert_eq!(names, ["put", "size"]);
}

#[test]
fn declaration_node_at_returns_none_for_out_of_bounds_range() {
    let (db, file) = vlie_test_mocks::TestDb::single_java("class A {}");
    let root = vlie_parse_queries::queries::diet_cst(db.db(), file).cst();
    let past_end = TextRange::new(rowan::TextSize::from(50), rowan::TextSize::from(60));
    assert!(declaration_node_at(&root, (past_end, SyntaxKind::CLASS_DECL)).is_none());
}
