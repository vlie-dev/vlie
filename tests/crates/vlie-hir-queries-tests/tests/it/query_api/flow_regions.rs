// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::flow::enter;
use vlie_hir_queries::flow::*;
use vlie_hir_queries::{Body, BodyWithSourceMap, Expr, HirNode, InnerClass, Pat, each_pat_expr};

#[test]
fn flow_skeleton_of_body_includes_local_class_points() {
    let (mut fixture, file) = vlie_salsa::TestDb::single_java(
        "class A { void f() { class Local {} Object o = new Object() {}; } }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let tree = vlie_item_tree::queries::item_tree(db, file);
    let func = vlie_hir_queries::file_functions(db, file)
        .into_iter()
        .find(|f| {
            f.function_item(db, tree)
                .is_some_and(|item| item.name.as_str() == "f")
        })
        .unwrap();
    let source = vlie_hir_queries::function_body(db, func);
    let cached = flow_skeleton(db, func);
    let synthetic = FlowSkeleton::of_body(&source, false);
    assert_eq!(synthetic, *cached);
    let local_point = FlowPoint::Class(InnerClass::Local(0));
    let anon_point = FlowPoint::Class(InnerClass::Anonymous(0));
    assert!(
        synthetic
            .edges()
            .any(|(from, edge)| from == local_point || edge.target == local_point),
        "expected FlowPoint::Class(Local(0)) in synthetic skeleton"
    );
    assert!(
        synthetic
            .edges()
            .any(|(from, edge)| from == anon_point || edge.target == anon_point),
        "expected FlowPoint::Class(Anonymous(0)) in synthetic skeleton"
    );
}

#[test]
fn flow_plan_blocks_jumps_across_plain_kotlin_local_function() {
    let (mut fixture, file) = vlie_salsa::TestDb::single_kotlin(
        "fun f(flag: Boolean) { \
         outer@ while (flag) { \
             fun local() { if (flag) return; break@outer }; \
             val anon = fun() { if (flag) return; continue@outer }; \
             local(); anon() \
         } }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let func = vlie_hir_queries::file_functions(db, file)[0];
    let source = vlie_hir_queries::function_body(db, func);
    let graph = flow_skeleton(db, func);

    let lambdas: Vec<_> = source
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| match expr {
            Expr::Lambda { signature, .. } => {
                assert!(
                    signature.is_none(),
                    "expected plain signatureless local/anonymous function"
                );
                Some(id)
            }
            _ => None,
        })
        .collect();
    assert_eq!(lambdas.len(), 2);

    for (id, expr) in source.body.exprs.iter() {
        match expr {
            Expr::Break { .. } | Expr::Continue { .. }
                if source
                    .source_map
                    .expr_source(id)
                    .is_some_and(Option::is_some) =>
            {
                assert_eq!(graph.jump_targets().owner(id), None);
            }
            Expr::Return { target: None, .. } => {
                let reached = graph.reachable(enter(id), |kind| kind != FlowEdgeKind::Dead);
                assert!(
                    lambdas
                        .iter()
                        .any(|&lam| reached.contains(&FlowPoint::LambdaReturn(lam))),
                    "unlabeled return inside plain local/anon fun must target LambdaReturn"
                );
                assert!(!reached.contains(&FlowPoint::ReturnExit));
            }
            _ => {}
        }
    }

    // Synthetic BodyWithSourceMap marking local_funs without CST pointers.
    let mut bwsm = BodyWithSourceMap {
        body: Body::default(),
        source_map: vlie_hir_queries::BodySourceMap::default(),
        scopes: vlie_hir_queries::BodyScopes::empty(),
    };
    let ret = bwsm.body.exprs.alloc(Expr::Return {
        value: None,
        target: None,
    });
    let brk = bwsm.body.exprs.alloc(Expr::Break {
        label: None,
        value: None,
    });
    let s1 = bwsm.body.stmts.alloc(vlie_hir_queries::Stmt::Expr(ret));
    let s2 = bwsm.body.stmts.alloc(vlie_hir_queries::Stmt::Expr(brk));
    let fn_body = bwsm.body.exprs.alloc(Expr::Block {
        stmts: Box::new([s1, s2]),
        tail: None,
        label: None,
    });
    let local_fn = bwsm.body.exprs.alloc(Expr::Lambda {
        params: Box::new([]),
        param_types: Box::new([]),
        return_type: None,
        body: fn_body,
        label: None,
        signature: None,
    });
    bwsm.source_map.local_funs.insert(local_fn);
    let lp = bwsm.body.exprs.alloc(Expr::Loop {
        body: local_fn,
        step: None,
        label: None,
    });
    bwsm.body.body_expr = Some(lp);
    let synth_graph = FlowSkeleton::of_body(&bwsm, true);
    assert_eq!(synth_graph.jump_targets().owner(brk), None);
    let reached = synth_graph.reachable(enter(ret), |kind| kind != FlowEdgeKind::Dead);
    assert!(reached.contains(&FlowPoint::LambdaReturn(local_fn)));
    assert!(!reached.contains(&FlowPoint::ReturnExit));
}

#[test]
fn cyclic_pattern_is_irrefutable_and_each_pat_expr_terminate() {
    let mut body: Body<'static> = Body::default();
    let binding = body.bindings.alloc(vlie_hir_queries::Binding {
        name: smol_str::SmolStr::new_inline("x"),
        is_mutable: false,
        annotations: Box::new([]),
    });
    let p_or = body.pats.alloc(Pat::Missing);
    body.pats[p_or] = Pat::Or(Box::new([p_or]));

    let p_bind = body.pats.alloc(Pat::Missing);
    body.pats[p_bind] = Pat::Bind {
        binding,
        subpat: Some(p_bind),
    };

    let p_destr = body.pats.alloc(Pat::Missing);
    body.pats[p_destr] = Pat::Destructure {
        type_ref: None,
        fields: Box::new([p_destr]),
    };

    assert!(!body.pattern_is_irrefutable(p_or));

    let mut exprs = Vec::new();
    each_pat_expr(&body, p_or, |e| exprs.push(e));
    each_pat_expr(&body, p_bind, |e| exprs.push(e));
    each_pat_expr(&body, p_destr, |e| exprs.push(e));
    assert!(exprs.is_empty());

    let scrutinee = body.exprs.alloc(Expr::Missing);
    let arm_body = body.exprs.alloc(Expr::Missing);
    let match_expr = body.exprs.alloc(Expr::Match {
        scrutinee,
        arms: Box::new([vlie_hir_queries::MatchArm {
            pat: p_or,
            guard: None,
            body: arm_body,
            falls_through: false,
        }]),
        is_expression: false,
    });
    body.body_expr = Some(match_expr);
    let graph = FlowSkeleton::of_raw_body(&body, true);
    assert!(graph.control(HirNode::Expr(match_expr)).is_some());
}

#[test]
fn switch_group_local_class_placement_matches_cached_and_synthetic() {
    for source in [
        "class A { void f(int k) { switch (k) { case 1: class L {} break; } } }",
        "class A { void f(int k) { switch (k) { case 1: case 2: class L {} break; } } }",
    ] {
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
        assert_eq!(synthetic, *cached, "source: {source}");

        let (_, Expr::Match { arms, .. }) = lowered
            .body
            .exprs
            .iter()
            .find(|(_, expr)| matches!(expr, Expr::Match { .. }))
            .expect("switch expr")
        else {
            unreachable!()
        };
        let group_body = arms[0].body;
        assert_eq!(
            lowered.source_map.expr_source(group_body),
            Some(&None),
            "colon-form switch group block must remain synthetic in expr_map_back: {source}"
        );
        assert!(
            !lowered
                .source_map
                .block_scope_range_in_body(group_body)
                .is_empty(),
            "colon-form switch group block must record a non-empty block_scope_range_in_body: {source}"
        );

        let local_point = FlowPoint::Class(InnerClass::Local(0));
        for (label, skeleton) in [("cached", &*cached), ("synthetic", &synthetic)] {
            let Some(FlowControl::Block { points, .. }) =
                skeleton.control(HirNode::Expr(group_body))
            else {
                panic!("expected FlowControl::Block on switch group body ({label})");
            };
            assert!(
                points
                    .iter()
                    .any(|&(from, to)| from == local_point && to == local_point),
                "expected FlowPoint::Class(Local(0)) inside switch group block ({label}) for: {source}"
            );
        }
    }
}

#[test]
fn raw_kotlin_returns_select_labels_and_stop_at_function_boundaries() {
    use vlie_hir_queries::{FunctionSignature, Label};
    let mut body = Body::default();
    let outer_label = body.labels.alloc(Label {
        name: "outer".into(),
    });
    let ret_outer = body.exprs.alloc(Expr::Return {
        value: None,
        target: Some(outer_label),
    });
    let ret_blocked = body.exprs.alloc(Expr::Return {
        value: None,
        target: Some(outer_label),
    });
    let ret_local = body.exprs.alloc(Expr::Return {
        value: None,
        target: None,
    });
    let ret_function = body.exprs.alloc(Expr::Return {
        value: None,
        target: None,
    });
    let local_stmts =
        [ret_blocked, ret_local].map(|expr| body.stmts.alloc(vlie_hir_queries::Stmt::Expr(expr)));
    let local_body = body.exprs.alloc(Expr::Block {
        stmts: Box::new(local_stmts),
        tail: None,
        label: None,
    });
    let local = body.exprs.alloc(Expr::Lambda {
        params: Box::new([]),
        param_types: Box::new([]),
        return_type: None,
        body: local_body,
        label: None,
        signature: Some(Box::new(FunctionSignature {
            receiver_type: None,
            context_params: Box::new([]),
            type_params: Box::new([]),
            param_defaults: Box::new([]),
            vararg: None,
        })),
    });
    let outer_stmts = [local, ret_outer, ret_function]
        .map(|expr| body.stmts.alloc(vlie_hir_queries::Stmt::Expr(expr)));
    let outer_body = body.exprs.alloc(Expr::Block {
        stmts: Box::new(outer_stmts),
        tail: None,
        label: None,
    });
    let outer = body.exprs.alloc(Expr::Lambda {
        params: Box::new([]),
        param_types: Box::new([]),
        return_type: None,
        body: outer_body,
        label: Some(outer_label),
        signature: None,
    });
    body.body_expr = Some(outer);
    let graph = FlowSkeleton::of_raw_body(&body, true);
    for (ret, expected) in [
        (ret_outer, FlowPoint::LambdaReturn(outer)),
        (ret_blocked, FlowPoint::LambdaAbruptExit(local)),
        (ret_local, FlowPoint::LambdaReturn(local)),
        (ret_function, FlowPoint::ReturnExit),
    ] {
        let Some(FlowControl::Jump { transfer, .. }) = graph.control(HirNode::Expr(ret)) else {
            panic!("return instruction")
        };
        assert_eq!(transfer.target(), expected);
        assert!(transfer.finally_clauses().is_empty());
    }
}

#[test]
fn throwing_from_finally_abandons_a_pending_return() {
    let (mut fixture, file) = vlie_salsa::TestDb::single_java(
        "class C { int f() { try { try { return 1; } finally { throw new RuntimeException(); } } finally { int x = 0; } } }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let tree = vlie_item_tree::queries::item_tree(db, file);
    let func = vlie_hir_queries::file_functions(db, file)
        .into_iter()
        .find(|f| {
            f.function_item(db, tree)
                .is_some_and(|item| item.name.as_str() == "f")
        })
        .unwrap();
    let source = vlie_hir_queries::function_body(db, func);
    let graph = flow_skeleton(db, func);
    let ret = source
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, Expr::Return { .. }).then_some(id))
        .unwrap();
    let thrown = source
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, Expr::Throw(_)).then_some(id))
        .unwrap();
    let reached = graph.reachable(enter(ret), |kind| kind != FlowEdgeKind::Dead);
    assert!(reached.contains(&enter(thrown)));
    assert!(reached.contains(&FlowPoint::AbruptExit));
    assert!(!reached.contains(&FlowPoint::ReturnExit));
    assert!(!reached.contains(&FlowPoint::BodyExit));
    for (id, expr) in source.body.exprs.iter() {
        if let Expr::Try {
            finally: Some(clause),
            ..
        } = expr
        {
            assert!(reached.contains(&enter(*clause)), "finally of {id:?}");
        }
    }
}

#[test]
fn yield_without_a_switch_recovers_to_abrupt_exit() {
    let mut body = Body::default();
    let value = body.exprs.alloc(Expr::Missing);
    let yield_expr = body.exprs.alloc(Expr::Yield { value });
    body.body_expr = Some(yield_expr);
    let graph = FlowSkeleton::of_raw_body(&body, false);
    let Some(FlowControl::Jump { transfer, .. }) = graph.control(HirNode::Expr(yield_expr)) else {
        panic!("yield instruction")
    };
    assert_eq!(transfer.target(), FlowPoint::AbruptExit);
    let reached = graph.reachable(enter(yield_expr), |kind| kind != FlowEdgeKind::Dead);
    assert!(reached.contains(&enter(value)));
    assert!(reached.contains(&FlowPoint::AbruptExit));
    assert!(!reached.contains(&FlowPoint::BodyExit));
}
