// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use vlie_cfg_queries::{body_cfg, body_flow_graph, unreachable_code};
use vlie_hir_queries::flow::flow_skeleton;
use vlie_hir_queries::{Expr, TypedFlow, function_body};

#[test]
fn explicit_java_graph_uses_supplied_constant_values() {
    let (mut fixture, file) =
        vlie_test_mocks::TestDb::single_java("class C { int f() { while (true) {} } }");
    fixture.seal_workspace();
    let (_, func) = vlie_gold::hir::collect_java_functions(&fixture, file)
        .into_iter()
        .find(|(label, _)| label.ends_with(".f"))
        .unwrap();
    let db = fixture.db();
    let original = body_flow_graph(db, func).unwrap();
    assert!(!original.reaches_body_end());

    let mut supplied = function_body(db, func).as_ref().clone();
    for (_, expr) in supplied.body.exprs.iter_mut() {
        if let Expr::Literal(literal) = expr
            && literal.kind == vlie_hir_queries::LiteralKind::Bool(true)
        {
            literal.kind = vlie_hir_queries::LiteralKind::Bool(false);
        }
    }
    let infer = vlie_inference_bodies::inference(db, func);
    let graph = body_cfg(db, func, file, &supplied, &infer);
    assert!(graph.reaches_body_end());
}

#[test]
fn materialized_flow_matches_fresh_database_after_type_edit() {
    let before = "fun f(value: Int): Int { value; return 1 }";
    let (mut fixture, file) = vlie_test_mocks::TestDb::single_kotlin(before);
    fixture.seal_workspace();
    {
        let db = fixture.db();
        let func = vlie_hir_queries::file_functions(db, file)[0];
        let graph = body_flow_graph(db, func).unwrap();
        assert!(Arc::ptr_eq(&graph, &body_flow_graph(db, func).unwrap()));
        assert!(unreachable_code(&graph).exprs.is_empty());
    }
    let edited = "fun f(value: Nothing): Int { value; return 1 }";
    fixture.set_file_text(file, edited);
    let (mut fresh, fresh_file) = vlie_test_mocks::TestDb::single_kotlin(edited);
    fresh.seal_workspace();
    let db = fixture.db();
    let func = vlie_hir_queries::file_functions(db, file)[0];
    let graph = body_flow_graph(db, func).unwrap();
    assert!(!unreachable_code(&graph).exprs.is_empty());
    let source = function_body(db, func);
    let infer = vlie_inference_bodies::inference(db, func);
    let skeleton = flow_skeleton(db, func);
    let typed = TypedFlow::new(&skeleton, &infer);
    assert!(
        source
            .body
            .exprs
            .iter()
            .any(|(expr, _)| typed.value_exception(expr).is_some())
    );
    let explicit = body_cfg(db, func, file, &source, &infer);
    assert_eq!(*graph, explicit);
    let fresh_db = fresh.db();
    let fresh_func = vlie_hir_queries::file_functions(fresh_db, fresh_file)[0];
    let fresh_graph = body_flow_graph(fresh_db, fresh_func).unwrap();
    assert_eq!(graph, fresh_graph);
}
