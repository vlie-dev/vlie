// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::query_log::QueryLog;
use vlie_hir_queries::{
    Expr, Literal, LiteralKind, Stmt, file_annotation_bodies, file_functions, function_body,
    function_declaration_node,
};
use vlie_syntax_kind::SyntaxKind;

#[test]
fn declaration_ptrs_recomputes_on_edit() {
    let log = QueryLog::default();
    let mut fixture = log.database();
    let (file, _) = fixture.add_java("class C { void a() {} void b() {} }");
    fixture.seal_workspace();

    let check = |fixture: &vlie_salsa::TestDb| {
        log.start();
        let db = fixture.db();
        let funcs = file_functions(db, file);
        assert!(funcs.len() >= 2);
        let tree = vlie_item_tree::queries::item_tree(db, file);
        let method = funcs
            .iter()
            .copied()
            .find(|func| {
                func.function_item(db, tree)
                    .is_some_and(|item| item.name.as_str() == "b")
            })
            .expect("method b");
        for func in funcs {
            let _ = function_body(db, func);
        }
        let node = function_declaration_node(db, method).expect("b declaration");
        assert_eq!(node.kind(), SyntaxKind::METHOD_DECL);
        assert!(node.text().to_string().contains("b()"));
        assert_eq!(log.executions("declaration_ptrs"), 1);
        node.text_range()
    };
    let initial = check(&fixture);
    fixture.set_file_text(file, "    class C { void a() {} void b() {} }");
    let edited = check(&fixture);
    assert_eq!(edited, initial + rowan::TextSize::from(4));
}

#[test]
fn annotation_bodies_share_one_declaration_pointer_query_per_revision() {
    let source = "\
@file:A(1)
annotation class A(val v: Int)
@A(2) fun top() {}
@A(3) class Holder {
    @A(4) val p: Int = 0
    @A(5) fun m() {}
}
";
    let log = QueryLog::default();
    let mut fixture = log.database();
    let (file, _) = fixture.add_kotlin(source);
    fixture.seal_workspace();
    let check = |fixture: &vlie_salsa::TestDb| {
        log.start();
        let db = fixture.db();
        let values: Vec<i64> = file_annotation_bodies(db, file)
            .into_iter()
            .map(|func| {
                let body = &function_body(db, func).body;
                let Some(Expr::Block { stmts, .. }) = body.body_expr.map(|e| &body.exprs[e]) else {
                    panic!("annotation body must be a block");
                };
                let Stmt::Expr(expr) = body.stmts[stmts[0]] else {
                    panic!("annotation value must be an expr");
                };
                match body.exprs[expr] {
                    Expr::Literal(Literal {
                        kind: LiteralKind::Int(n),
                    }) => n,
                    _ => panic!("expected int literal"),
                }
            })
            .collect();
        assert_eq!(values, vec![1, 2, 3, 4, 5]);
        assert_eq!(log.executions("declaration_ptrs"), 1);
    };
    check(&fixture);
    fixture.set_file_text(file, &format!("    {source}"));
    check(&fixture);
}
