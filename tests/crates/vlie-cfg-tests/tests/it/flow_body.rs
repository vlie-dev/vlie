// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `FlowBody`, the body prepared for timing one flow pass at a time.

use vlie_cfg_queries::FlowBody;
use vlie_gold::hir::{collect_java_functions, collect_kotlin_functions};
use vlie_test_mocks::TestDb;

#[test]
fn a_java_body_builds_the_graph_the_passes_run_over() {
    let (db, sf) = TestDb::single_java(
        "class C { int f(int a) { int b; if (a > 0) b = 1; return b; } int g() { return 1; } }",
    );
    let funcs = collect_java_functions(&db, sf);
    let (_, f) = funcs.iter().find(|(l, _)| l.ends_with(".f")).unwrap();
    let body = FlowBody::prepare(db.db(), *f).expect("f has a body");
    let graph = body.graph();
    assert!(graph.blocks.len() >= 4);
    // `b` is read where only one branch assigned it.
    assert_eq!(body.definite_assignment(&graph).errors.len(), 1);
    assert!(body.reachability(&graph).blocks.len() <= graph.blocks.len());
    body.liveness(&graph);
}

#[test]
fn a_kotlin_body_builds_the_graph_the_passes_run_over() {
    let (db, sf) =
        TestDb::single_kotlin("fun f(a: Int): Int { val b: Int; if (a > 0) { b = 1 }; return b }");
    let funcs = collect_kotlin_functions(&db, sf);
    let (_, f) = funcs.iter().find(|(l, _)| l.ends_with("f")).unwrap();
    let body = FlowBody::prepare(db.db(), *f).expect("f has a body");
    let graph = body.graph();
    assert!(graph.blocks.len() >= 4);
    assert_eq!(body.definite_assignment(&graph).errors.len(), 1);
}

#[test]
fn a_declaration_with_no_body_is_not_a_flow_body() {
    let (db, sf) =
        TestDb::single_java("abstract class C { abstract int f(); int g() { return 1; } }");
    let funcs = collect_java_functions(&db, sf);
    let (_, f) = funcs.iter().find(|(l, _)| l.ends_with(".f")).unwrap();
    assert!(FlowBody::prepare(db.db(), *f).is_none());
    let (_, g) = funcs.iter().find(|(l, _)| l.ends_with(".g")).unwrap();
    assert!(FlowBody::prepare(db.db(), *g).is_some());
}
