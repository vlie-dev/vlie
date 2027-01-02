// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use vlie_hir_queries::flow::{
    ANON_MATCH_STEPS, BUILDS, FlowContext, FlowEdgeKind, FlowPoint, FlowSkeleton,
    anonymous_classes_in_body, flow_plan, flow_skeleton,
};
use vlie_hir_queries::{Body, BodyWithSourceMap, Expr, FunctionLoc, HirNode, InnerClass};

#[test]
fn type_only_edit_reuses_the_flow_skeleton() {
    let (mut fixture, file) = vlie_test_mocks::TestDb::single_kotlin(
        "fun f(p: String): Int { val x: String = p; return 0 }",
    );
    fixture.seal_workspace();
    BUILDS.with(|count| count.set(0));
    {
        let db = fixture.db();
        let func = vlie_hir_queries::file_functions(db, file)[0];
        let graph = flow_skeleton(db, func);
        assert!(graph.edges().count() > 0);
        assert!(Arc::ptr_eq(graph.plan(), &flow_plan(db, func)));
        let source = vlie_hir_queries::function_body(db, func);
        assert_eq!(*graph, FlowSkeleton::of_body(&source, true));
        assert_eq!(*graph, FlowSkeleton::of_raw_body(&source.body, true));
    }
    assert_eq!(BUILDS.with(std::cell::Cell::get), 1);
    let edited = "fun f(p: Any): Int { val x: Any = p; return 0 }";
    fixture.set_file_text(file, edited);
    let (mut fresh, fresh_file) = vlie_test_mocks::TestDb::single_kotlin(edited);
    fresh.seal_workspace();
    let db = fixture.db();
    let func = vlie_hir_queries::file_functions(db, file)[0];
    let incremental = flow_skeleton(db, func);
    assert_eq!(BUILDS.with(std::cell::Cell::get), 1);
    let fresh_db = fresh.db();
    let fresh_func = vlie_hir_queries::file_functions(fresh_db, fresh_file)[0];
    let from_scratch = flow_skeleton(fresh_db, fresh_func);
    assert_eq!(incremental, from_scratch);
}

#[test]
fn reachable_budget_exhaustion_falls_back_soundly_and_guards_cyclic_routes() {
    // Build 17 nested `loop { try { if (c) break; } finally { <inner> }; break; }`
    // frames so each level multiplies pending `FlowContext` routes by 2
    // (2^17 = 131_072 > MAX_REACHABLE_STATES = 65_536), forcing the
    // context-free fallback while keeping the synthetic HIR tiny.
    let mut body: Body<'static> = Body::default();
    let sentinel = body.exprs.alloc(Expr::Literal(vlie_hir_queries::Literal {
        kind: vlie_hir_queries::LiteralKind::Int(99),
    }));
    let mut inner = sentinel;
    for _ in 0..17 {
        let cond = body.exprs.alloc(Expr::Literal(vlie_hir_queries::Literal {
            kind: vlie_hir_queries::LiteralKind::Bool(true),
        }));
        let brk_in_try = body.exprs.alloc(Expr::Break {
            label: None,
            value: None,
        });
        let if_brk = body.exprs.alloc(Expr::If {
            condition: cond,
            then_branch: brk_in_try,
            else_branch: None,
        });
        let try_expr = body.exprs.alloc(Expr::Try {
            body: if_brk,
            catches: Box::new([]),
            finally: Some(inner),
            resource: None,
        });
        let brk_after = body.exprs.alloc(Expr::Break {
            label: None,
            value: None,
        });
        let s1 = body.stmts.alloc(vlie_hir_queries::Stmt::Expr(try_expr));
        let s2 = body.stmts.alloc(vlie_hir_queries::Stmt::Expr(brk_after));
        let loop_body = body.exprs.alloc(Expr::Block {
            stmts: Box::new([s1, s2]),
            tail: None,
            label: None,
        });
        inner = body.exprs.alloc(Expr::Loop {
            body: loop_body,
            step: None,
            label: None,
        });
    }
    body.body_expr = Some(inner);
    let graph = FlowSkeleton::of_raw_body(&body, false);
    let reached = graph.reachable(FlowPoint::BodyEntry, |kind| kind != FlowEdgeKind::Dead);
    assert!(
        reached.is_budget_exhausted(),
        "17-deep try/finally must set budget_exhausted"
    );
    assert!(
        reached.contains(&FlowPoint::Enter(HirNode::Expr(sentinel))),
        "fallback walk must soundly reach innermost finally sentinel"
    );
    assert!(
        reached.contains(&FlowPoint::BodyExit),
        "fallback walk must soundly reach BodyExit"
    );
    let exc_reached = graph.reachable_with_potential_exceptions(FlowPoint::BodyEntry);
    assert!(
        exc_reached.is_budget_exhausted(),
        "17-deep try/finally with potential exceptions must set budget_exhausted"
    );

    // A small graph must not exhaust the reachability budget, and a closure
    // declared before a later write must reach that write via
    // `reachable_with_potential_exceptions`.
    let (mut small_fixture, small_file) = vlie_test_mocks::TestDb::single_kotlin(
        "fun f() { var x = 0; val lam = { x }; try { throw RuntimeException() } finally { x = 1 } }",
    );
    small_fixture.seal_workspace();
    let small_db = small_fixture.db();
    let small_func = vlie_hir_queries::file_functions(small_db, small_file)[0];
    let small_source = vlie_hir_queries::function_body(small_db, small_func);
    let small_graph = flow_skeleton(small_db, small_func);
    let small_lambda = small_source
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, Expr::Lambda { .. }).then_some(id))
        .expect("lambda");
    let small_write = small_source
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, Expr::Assign { .. }).then_some(id))
        .expect("assign");
    let small_normal =
        small_graph.reachable(FlowPoint::BodyEntry, |kind| kind != FlowEdgeKind::Dead);
    assert!(!small_normal.is_budget_exhausted());
    let small_exc = small_graph
        .reachable_with_potential_exceptions(FlowPoint::Exit(HirNode::Expr(small_lambda)));
    assert!(!small_exc.is_budget_exhausted());
    assert!(small_exc.contains(&FlowPoint::Exit(HirNode::Expr(small_write))));

    // Cyclic duplicate `(clause, route)` re-entry must not grow `FlowContext`.
    let clause = sentinel;
    let ctx = FlowContext::default().push_unique((clause, 0));
    let again = ctx.push_unique((clause, 0));
    assert_eq!(ctx, again);
    assert_eq!(again.as_slice(), &[(clause, 0)]);
}

#[test]
fn nested_anonymous_classes_do_not_misattribute_inner_to_outer() {
    let source = "\
class Outer { Outer(Object o) {} }
class Inner {}
class Host {
    void f() {
        Object o = new Outer(new Inner() {}) {};
    }
}";
    let (mut fixture, file) = vlie_test_mocks::TestDb::single_java(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let tree = vlie_item_tree::queries::item_tree(db, file);
    let func = vlie_hir_queries::file_functions(db, file)
        .into_iter()
        .find(|f| {
            f.function_item(db, tree)
                .is_some_and(|item| item.name.as_str() == "f")
        })
        .expect("method f");
    let lowered = vlie_hir_queries::function_body(db, func);
    let cached = flow_skeleton(db, func);
    let synthetic = FlowSkeleton::of_body(&lowered, false);
    assert_eq!(synthetic, *cached);

    // Force the unmatched fallback path in `anonymous_classes_in_body` by
    // clearing the forward `expr_map` while keeping `expr_map_back` and
    // `declaration_site` intact, verifying `Inner` (smaller ExprId) is never
    // stolen by `Outer`.
    let mut unmatched_source = (*lowered).clone();
    unmatched_source.source_map.expr_map.clear();
    let matched = anonymous_classes_in_body(&unmatched_source);
    assert_eq!(matched.len(), 2);
    for (index, info) in unmatched_source.body.anonymous_classes.iter().enumerate() {
        let decl_range = info
            .declaration_site
            .as_ref()
            .expect("declaration_site")
            .range_in_body();
        let (expr_id, tid) = unmatched_source
            .body
            .exprs
            .iter()
            .find_map(|(id, expr)| match *expr {
                Expr::NewAnonymous {
                    anonymous_type_id, ..
                } if unmatched_source.source_map.expr_range_in_body(id) == decl_range => {
                    Some((id, anonymous_type_id))
                }
                _ => None,
            })
            .expect("matching NewAnonymous expression");
        assert_eq!(
            matched.get(&tid),
            Some(&InnerClass::Anonymous(index as u32)),
            "anonymous class {index} mismatched for expr {expr_id:?}"
        );
    }
    assert_eq!(FlowSkeleton::of_body(&unmatched_source, false), *cached);
}

#[test]
fn unmatched_anonymous_class_sweep_is_sub_quadratic() {
    use rowan::{TextRange, TextSize};
    use vlie_item_tree::{Name, TypeRef};
    use vlie_syntax_kind::SyntaxKind;

    let n: u32 = 512;
    let mut db = vlie_test_mocks::TestDb::new();
    let (_, file_id) = db.add_java("class Host { void f() {} }");
    let func = FunctionLoc::of_member(
        db.db(),
        file_id,
        vlie_declaration_types::ItemLoc::top_level(0),
        0,
    );

    // Build `n` deeply nested anonymous class declarations whose `NewAnonymous`
    // expressions have strictly contained ranges (1 byte shorter than each
    // `declaration_site`) and no forward `expr_map` entry, exercising the
    // sorted stack sweep and small-to-large `BinaryHeap` merge.
    let mut bwsm = BodyWithSourceMap {
        body: Body::default(),
        source_map: vlie_hir_queries::BodySourceMap::default(),
        scopes: vlie_hir_queries::BodyScopes::empty(),
    };
    let mut anons = Vec::with_capacity(n as usize);
    let mut expected_tids = Vec::with_capacity(n as usize);
    let span = n * 4;
    for i in 0..n {
        let start = i * 2;
        let end = span - i * 2;
        let decl_range = TextRange::new(TextSize::from(start), TextSize::from(end));
        let expr_range = TextRange::new(TextSize::from(start), TextSize::from(end - 1));
        let tid = vlie_hir_queries::anonymous_class_type_id(db.db(), func, i);
        expected_tids.push(tid);
        let expr_id = bwsm.body.exprs.alloc(Expr::NewAnonymous {
            base_type: TypeRef::named([], Name::new("Object")),
            args: Box::new([]),
            type_args: Box::new([]),
            anonymous_type_id: tid,
            outer: None,
        });
        bwsm.source_map.expr_map_back.insert(
            expr_id,
            Some(vlie_hir_queries::CstPtr::new(
                expr_range,
                SyntaxKind::NEW_EXPR,
            )),
        );
        anons.push(vlie_hir_queries::AnonymousClassInfo {
            base_type: TypeRef::named([], Name::new("Object")),
            other_supertypes: Box::new([]),
            diamond: false,
            qualified: false,
            declaration_site: Some(vlie_hir_queries::CstPtr::new(
                decl_range,
                SyntaxKind::NEW_EXPR,
            )),
            methods: Box::new([]),
            bodies: vlie_hir_queries::InnerBodies::default(),
        });
    }
    bwsm.body.anonymous_classes = anons.into_boxed_slice();

    ANON_MATCH_STEPS.with(|c| c.set(0));
    let matched = anonymous_classes_in_body(&bwsm);
    let steps = ANON_MATCH_STEPS.with(std::cell::Cell::get);

    assert_eq!(matched.len(), n as usize);
    for (i, tid) in expected_tids.into_iter().enumerate() {
        assert_eq!(
            matched.get(&tid),
            Some(&InnerClass::Anonymous(i as u32)),
            "nested anonymous class {i} mismatched"
        );
    }
    // Quadratic matching on 512 nested ranges takes ~131_072 comparisons;
    // the sorted stack sweep + small-to-large merge completes in O(N log N).
    assert!(
        steps < (n as usize) * 20,
        "expected sub-quadratic sweep steps, got {steps} for n={n}"
    );
}
