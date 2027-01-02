// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::query_log::QueryLog;
use vlie_hir_queries::flow::{FlowControl, FlowEdgeKind, FlowPoint, FlowSkeleton, flow_skeleton};
use vlie_hir_queries::{Body, BodyWithSourceMap, Expr, FunctionLoc, HirNode, InnerClass};

#[test]
fn type_only_edit_reuses_the_flow_skeleton() {
    let log = QueryLog::default();
    let mut fixture = log.database();
    let (file, _) = fixture.add_kotlin("fun f(p: String): Int { val x: String = p; return 0 }");
    fixture.seal_workspace();
    log.start();
    {
        let db = fixture.db();
        let func = vlie_hir_queries::file_functions(db, file)[0];
        let graph = flow_skeleton(db, func);
        assert!(graph.edges().count() > 0);
        let source = vlie_hir_queries::function_body(db, func);
        assert_eq!(*graph, FlowSkeleton::of_body(&source, true));
        assert_eq!(*graph, FlowSkeleton::of_raw_body(&source.body, true));
    }
    assert_eq!(log.executions("flow_plan"), 1);
    assert_eq!(log.executions("flow_skeleton"), 1);
    let edited = "fun f(p: Any): Int { val x: Any = p; return 0 }";
    fixture.set_file_text(file, edited);
    let (mut fresh, fresh_file) = vlie_salsa::TestDb::single_kotlin(edited);
    fresh.seal_workspace();
    let db = fixture.db();
    let func = vlie_hir_queries::file_functions(db, file)[0];
    let incremental = flow_skeleton(db, func);
    assert_eq!(log.executions("flow_plan"), 2);
    assert_eq!(log.executions("flow_skeleton"), 1);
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
        reached.budget_exhausted,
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
        exc_reached.budget_exhausted,
        "17-deep try/finally with potential exceptions must set budget_exhausted"
    );

    // A small graph must not exhaust the reachability budget, and a closure
    // declared before a later write must reach that write via
    // `reachable_with_potential_exceptions`.
    let (mut small_fixture, small_file) = vlie_salsa::TestDb::single_kotlin(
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
    assert!(!small_normal.budget_exhausted);
    let small_exc = small_graph
        .reachable_with_potential_exceptions(FlowPoint::Exit(HirNode::Expr(small_lambda)));
    assert!(!small_exc.budget_exhausted);
    assert!(small_exc.contains(&FlowPoint::Exit(HirNode::Expr(small_write))));
}

#[test]
fn a_shared_finally_leaf_does_not_accumulate_duplicate_routes() {
    // Synthetic HIR may share one expression between the try and finally.
    // Exiting the shared leaf can enter the same finally route again before
    // resuming it. The route identity must be idempotent on this cycle.
    let mut body = Body::default();
    let shared = body.exprs.alloc(Expr::Missing);
    let root = body.exprs.alloc(Expr::Try {
        body: shared,
        catches: Box::new([]),
        finally: Some(shared),
        resource: None,
    });
    body.body_expr = Some(root);
    let graph = FlowSkeleton::of_raw_body(&body, true);
    let leaf_exit = FlowPoint::Exit(HirNode::Expr(shared));
    let route = graph
        .successors(leaf_exit)
        .iter()
        .find_map(|edge| {
            matches!(edge.target, FlowPoint::FinallyEnter { clause, .. } if clause == shared)
                .then_some(edge.target)
        })
        .expect("shared finally route");
    assert!(
        graph
            .successors(route)
            .iter()
            .any(|edge| edge.target == FlowPoint::Enter(HirNode::Expr(shared)))
    );
    let reached = graph.reachable(FlowPoint::BodyEntry, |kind| kind != FlowEdgeKind::Dead);
    assert!(!reached.budget_exhausted);
    assert!(reached.contains(&route));
    assert!(reached.contains(&FlowPoint::BodyExit));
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
    let (mut fixture, file) = vlie_salsa::TestDb::single_java(source);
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
    let matched = FlowSkeleton::of_body(&unmatched_source, false);
    for (index, info) in unmatched_source.body.anonymous_classes.iter().enumerate() {
        let decl_range = info
            .declaration_site
            .as_ref()
            .expect("declaration_site")
            .range_in_body();
        let expr_id = unmatched_source
            .body
            .exprs
            .iter()
            .find_map(|(id, expr)| match *expr {
                Expr::NewAnonymous { .. }
                    if unmatched_source.source_map.expr_range_in_body(id) == decl_range =>
                {
                    Some(id)
                }
                _ => None,
            })
            .expect("matching NewAnonymous expression");
        assert_class_point(&matched, expr_id, index as u32);
    }
    assert_eq!(FlowSkeleton::of_body(&unmatched_source, false), *cached);
}

#[test]
fn unmatched_anonymous_class_sweep_matches_each_nested_range() {
    use rowan::{TextRange, TextSize};
    use vlie_item_tree::{Name, TypeRef};
    use vlie_syntax_kind::SyntaxKind;

    let n: u32 = 512;
    let mut db = vlie_salsa::TestDb::new();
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
    let mut creations = Vec::with_capacity(n as usize);
    let mut statements = Vec::with_capacity(n as usize);
    let span = n * 4;
    for i in 0..n {
        let start = i * 2;
        let end = span - i * 2;
        let decl_range = TextRange::new(TextSize::from(start), TextSize::from(end));
        let expr_range = TextRange::new(TextSize::from(start), TextSize::from(end - 1));
        let tid = vlie_hir_queries::anonymous_class_type_id(db.db(), func, i);
        let expr_id = bwsm.body.exprs.alloc(Expr::NewAnonymous {
            base_type: TypeRef::named([], Name::new("Object")),
            args: Box::new([]),
            type_args: Box::new([]),
            anonymous_type_id: tid,
            outer: None,
        });
        creations.push(expr_id);
        statements.push(bwsm.body.stmts.alloc(vlie_hir_queries::Stmt::Expr(expr_id)));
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

    bwsm.body.body_expr = Some(bwsm.body.exprs.alloc(Expr::Block {
        stmts: statements.into_boxed_slice(),
        tail: None,
        label: None,
    }));
    let graph = FlowSkeleton::of_body(&bwsm, false);
    for (index, creation) in creations.into_iter().enumerate() {
        assert_class_point(&graph, creation, index as u32);
    }
}

fn assert_class_point<'db>(
    graph: &FlowSkeleton<'db>,
    expr: vlie_hir_queries::ExprId<'db>,
    index: u32,
) {
    let Some(FlowControl::Sequence(points)) = graph.control(HirNode::Expr(expr)) else {
        panic!("expected a sequence for anonymous construction {expr:?}");
    };
    let point = FlowPoint::Class(InnerClass::Anonymous(index));
    assert_eq!(points.last(), Some(&(point, point)));
}

#[test]
fn stale_anonymous_creation_pointer_recovers_through_reverse_source_map() {
    let (mut fixture, file) =
        vlie_salsa::TestDb::single_java("class C { Object f() { return new Object() {}; } }");
    fixture.seal_workspace();
    let db = fixture.db();
    let func = vlie_hir_queries::file_functions(db, file)
        .into_iter()
        .find(|func| {
            func.function_item(db, vlie_item_tree::queries::item_tree(db, file))
                .is_some_and(|item| item.name.as_str() == "f")
        })
        .expect("method f");
    let source = vlie_hir_queries::function_body(db, func);
    let mut stale = (*source).clone();
    let creation = stale
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, Expr::NewAnonymous { .. }).then_some(id))
        .expect("anonymous creation");
    let ptr = stale.body.anonymous_classes[0]
        .declaration_site
        .clone()
        .expect("declaration site");
    let out_of_bounds = la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(
        u32::try_from(stale.body.exprs.len()).unwrap(),
    ));
    assert_eq!(
        stale.source_map.expr_map.insert(ptr, out_of_bounds),
        Some(creation)
    );

    let graph = FlowSkeleton::of_body(&stale, false);
    assert_class_point(&graph, creation, 0);
    assert_eq!(graph, FlowSkeleton::of_body(&source, false));
}

#[test]
fn malformed_block_edges_and_defaults_do_not_create_phantom_flow_points() {
    use la_arena::{Idx, RawIdx};
    use vlie_hir_queries::{Pat, Stmt};

    let mut body = Body::default();
    let missing_expr = Idx::from_raw(RawIdx::from_u32(u32::MAX));
    let missing_stmt = Idx::from_raw(RawIdx::from_u32(u32::MAX));
    let first = body.exprs.alloc(Expr::Missing);
    let last = body.exprs.alloc(Expr::Missing);
    let first_stmt = body.stmts.alloc(Stmt::Expr(first));
    let broken_stmt = body.stmts.alloc(Stmt::Expr(missing_expr));
    let last_stmt = body.stmts.alloc(Stmt::Expr(last));
    let root = body.exprs.alloc(Expr::Block {
        stmts: Box::new([first_stmt, missing_stmt, broken_stmt, last_stmt]),
        tail: Some(missing_expr),
        label: None,
    });
    let param = body.pats.alloc(Pat::Wild);
    body.params = Box::new([param]);
    body.param_defaults = Box::new([(param, missing_expr)]);
    body.body_expr = Some(root);

    let graph = FlowSkeleton::of_raw_body(&body, true);
    let missing_expr_node = HirNode::Expr(missing_expr);
    let missing_stmt_node = HirNode::Stmt(missing_stmt);
    let root_node = HirNode::Expr(root);
    let nodes = [
        HirNode::Stmt(first_stmt),
        HirNode::Stmt(broken_stmt),
        HirNode::Stmt(last_stmt),
    ];
    assert_eq!(graph.children(root_node), &nodes);
    assert!(graph.children(HirNode::Stmt(broken_stmt)).is_empty());
    assert!(graph.root_defaults().is_empty());
    let Some(FlowControl::Block { stmts, tail, .. }) = graph.control(root_node) else {
        panic!("block control instruction");
    };
    assert_eq!(stmts.as_ref(), &[first_stmt, broken_stmt, last_stmt]);
    assert!(tail.is_none());
    assert!(graph.control(missing_expr_node).is_none());
    assert!(graph.control(missing_stmt_node).is_none());
    let phantom = [
        FlowPoint::Enter(missing_expr_node),
        FlowPoint::Exit(missing_expr_node),
        FlowPoint::Enter(missing_stmt_node),
        FlowPoint::Exit(missing_stmt_node),
        FlowPoint::DefaultArgument(missing_expr),
    ];
    assert!(
        graph
            .edges()
            .all(|(source, edge)| !phantom.contains(&source) && !phantom.contains(&edge.target))
    );
    let reached = graph.reachable(FlowPoint::BodyEntry, |kind| kind != FlowEdgeKind::Dead);
    assert!(reached.contains(&FlowPoint::Exit(HirNode::Expr(first))));
    assert!(reached.contains(&FlowPoint::Exit(HirNode::Expr(last))));
    assert!(reached.contains(&FlowPoint::BodyExit));

    body.body_expr = Some(missing_expr);
    let graph = FlowSkeleton::of_raw_body(&body, true);
    let reached = graph.reachable(FlowPoint::BodyEntry, |kind| kind != FlowEdgeKind::Dead);
    assert!(reached.contains(&FlowPoint::BodyExit));
    assert!(
        graph
            .edges()
            .all(|(source, edge)| !phantom.contains(&source) && !phantom.contains(&edge.target))
    );
}
