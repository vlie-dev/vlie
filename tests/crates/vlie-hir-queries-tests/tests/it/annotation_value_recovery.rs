// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_hir_model::{Expr, Stmt};
use vlie_syntax_kind::SyntaxKind;

#[test]
fn missing_annotation_value_retains_its_own_source_in_the_query_body() {
    use vlie_hir_queries::{file_annotation_bodies, function_body};
    use vlie_salsa::TestDb;
    let (mut fixture, file) =
        TestDb::single_java("@interface A { int value(); } @A(value = ) class C {}");
    fixture.seal_workspace();
    let db = fixture.db();
    let bodies = file_annotation_bodies(db, file);
    let (func, source) = bodies
        .iter()
        .find_map(|&func| {
            let source = function_body(db, func);
            source.body.body_expr.is_some().then_some((func, source))
        })
        .expect("annotation value body");
    let root = source.body.body_expr.unwrap();
    let Expr::Block { stmts, .. } = &source.body.exprs[root] else {
        panic!("annotation value block")
    };
    assert_eq!(stmts.len(), 1);
    let Stmt::Expr(expr) = source.body.stmts[stmts[0]] else {
        panic!("annotation value statement")
    };
    assert!(matches!(source.body.exprs[expr], Expr::Missing));
    let ptr = source
        .source_map
        .expr_source(expr)
        .and_then(Option::as_ref)
        .expect("missing expression source");
    assert_eq!(ptr.kind(), SyntaxKind::ERROR);
    let root = vlie_parse_queries::queries::full_cst(db, file).cst();
    let base = vlie_hir_queries::body_base_offset(db, func);
    let node = ptr
        .node_in_file(&root, base)
        .expect("empty recovery source node");
    assert_eq!(node.kind(), SyntaxKind::ERROR);
    assert_eq!(node.text_range(), ptr.file_range(base));
}
