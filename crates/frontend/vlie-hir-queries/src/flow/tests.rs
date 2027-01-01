// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;
use crate::{Pat, each_pat_expr};

#[test]
fn type_only_edit_reuses_the_flow_skeleton() {
    let (mut fixture, file) =
        vlie_salsa::TestDb::single_kotlin("fun f(p: String): Int { val x: String = p; return 0 }");
    fixture.seal_workspace();
    BUILDS.with(|count| count.set(0));
    {
        let db = fixture.db();
        let func = crate::file_functions(db, file)[0];
        let graph = flow_skeleton(db, func);
        assert!(graph.edges().count() > 0);
        assert!(Arc::ptr_eq(&graph.plan, &flow_plan(db, func)));
        let source = crate::function_body(db, func);
        assert_eq!(*graph, FlowSkeleton::of_body(&source, true));
        assert_eq!(*graph, FlowSkeleton::of_raw_body(&source.body, true));
    }
    assert_eq!(BUILDS.with(std::cell::Cell::get), 1);
    let edited = "fun f(p: Any): Int { val x: Any = p; return 0 }";
    fixture.set_file_text(file, edited);
    let (mut fresh, fresh_file) = vlie_salsa::TestDb::single_kotlin(edited);
    fresh.seal_workspace();
    let db = fixture.db();
    let func = crate::file_functions(db, file)[0];
    let incremental = flow_skeleton(db, func);
    assert_eq!(BUILDS.with(std::cell::Cell::get), 1);
    let fresh_db = fresh.db();
    let fresh_func = crate::file_functions(fresh_db, fresh_file)[0];
    let from_scratch = flow_skeleton(fresh_db, fresh_func);
    assert_eq!(incremental, from_scratch);
}

#[test]
fn safe_selector_does_not_evaluate_its_receiver_twice() {
    let (mut fixture, file) = vlie_salsa::TestDb::single_kotlin(
        "fun f(p: String?, transform: String.() -> Int) { p?.length; p?.trim(); p?.(transform)() }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let func = crate::file_functions(db, file)[0];
    let source = crate::function_body(db, func);
    let graph = flow_skeleton(db, func);
    let mut selectors = 0;
    for (safe, expr) in source.body.exprs.iter() {
        let Expr::SafeCall { receiver, call } = *expr else {
            continue;
        };
        selectors += 1;
        let reached = graph.reachable(exit(receiver), |kind| kind != FlowEdgeKind::Dead);
        assert!(reached.contains(&enter(call)));
        assert!(reached.contains(&exit(safe)));
        assert!(!reached.contains(&enter(receiver)));
    }
    assert_eq!(selectors, 3);
}

#[test]
fn when_tests_are_reached_from_the_previous_failed_alternative() {
    let (mut fixture, file) = vlie_salsa::TestDb::single_kotlin(
        "fun probe(x: Int): Int = x; fun f(x: Int) = when(x) { probe(1), probe(2) -> 0; probe(3) -> 1; else -> 2 }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let (source, func) = crate::file_functions(db, file)
        .iter()
        .find_map(|&func| {
            let source = crate::function_body(db, func);
            let contains_match = source
                .body
                .exprs
                .iter()
                .any(|(_, expr)| matches!(expr, Expr::Match { .. }));
            contains_match.then_some((source, func))
        })
        .unwrap();
    let (_, Expr::Match { arms, .. }) = source
        .body
        .exprs
        .iter()
        .find(|(_, expr)| matches!(expr, Expr::Match { .. }))
        .unwrap()
    else {
        unreachable!()
    };
    let mut tests = Vec::new();
    for arm in arms.iter() {
        each_pat_expr(&source.body, arm.pat, |test| tests.push(test));
    }
    assert_eq!(tests.len(), 3);
    let graph = flow_skeleton(db, func);
    for pair in tests.windows(2) {
        let reached = graph.reachable(exit(pair[0]), |kind| kind != FlowEdgeKind::Dead);
        assert!(reached.contains(&enter(pair[1])));
    }
}

#[test]
fn local_function_default_value_is_part_of_its_invocation_flow() {
    let (mut fixture, file) = vlie_salsa::TestDb::single_kotlin(
        "fun outer() { fun inner(x: Int = 1): Int = x; inner() }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let func = crate::file_functions(db, file)[0];
    let source = crate::function_body(db, func);
    let (
        lambda,
        Expr::Lambda {
            signature: Some(signature),
            body,
            ..
        },
    ) = source
        .body
        .exprs
        .iter()
        .find(|(_, expr)| {
            matches!(
                expr,
                Expr::Lambda {
                    signature: Some(_),
                    ..
                }
            )
        })
        .unwrap()
    else {
        unreachable!()
    };
    let default = signature.param_defaults[0].1;
    let graph = flow_skeleton(db, func);
    let reached = graph.reachable(enter(lambda), |kind| kind != FlowEdgeKind::Dead);
    assert!(reached.contains(&enter(default)));
    let reached = graph.reachable(exit(default), |kind| kind != FlowEdgeKind::Dead);
    assert!(reached.contains(&enter(*body)));
}

#[test]
fn java_break_does_not_cross_a_lambda_boundary() {
    let (mut fixture, file) = vlie_salsa::TestDb::single_java(
        "class A { void f(boolean b) { while (b) { Runnable r = () -> { break; }; } } }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let func = crate::file_functions(db, file)[0];
    let source = crate::function_body(db, func);
    let graph = flow_skeleton(db, func);
    let (jump, _) = source
        .body
        .exprs
        .iter()
        .find(|(id, expr)| {
            matches!(expr, Expr::Break { .. })
                && source
                    .source_map
                    .expr_source(*id)
                    .is_some_and(Option::is_some)
        })
        .unwrap();
    assert_eq!(graph.jump_targets().owner(jump), None);
}

#[test]
fn java_switch_expression_retains_enclosing_recovery_jump_targets() {
    let (mut fixture, file) = vlie_salsa::TestDb::single_java(
        "class A { int f(int n) { do { int r = switch (n) { \
         case 0 -> { break; } case 1 -> { continue; } default -> 0; }; \
         return r; } while (false); } }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let func = crate::file_functions(db, file)[0];
    let source = crate::function_body(db, func);
    let graph = flow_skeleton(db, func);
    let (
        owner,
        Expr::Loop {
            step: Some(step), ..
        },
    ) = source
        .body
        .exprs
        .iter()
        .find(|(_, expr)| matches!(expr, Expr::Loop { .. }))
        .unwrap()
    else {
        unreachable!()
    };
    let jumps: Vec<_> = source
        .body
        .exprs
        .iter()
        .filter(|(id, expr)| {
            matches!(expr, Expr::Break { .. } | Expr::Continue { .. })
                && source
                    .source_map
                    .expr_source(*id)
                    .is_some_and(Option::is_some)
        })
        .collect();
    assert_eq!(jumps.len(), 2);
    for (jump, expr) in jumps {
        assert_eq!(graph.jump_targets().owner(jump), Some(owner));
        let target = match expr {
            Expr::Break { .. } => exit(owner),
            Expr::Continue { .. } => enter(*step),
            _ => unreachable!(),
        };
        assert!(graph.successors(enter(jump)).contains(&FlowEdge {
            target,
            kind: FlowEdgeKind::Jump,
        }));
    }
}

#[test]
fn short_circuit_false_path_skips_operand_and_true_branch() {
    let (mut fixture, file) = vlie_salsa::TestDb::single_kotlin(
        "fun f(a: Boolean, b: Boolean): Int { if (a && b) return 1; return 0 }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let func = crate::file_functions(db, file)[0];
    let source = crate::function_body(db, func);
    let (condition, _) = source
        .body
        .exprs
        .iter()
        .find(|(_, expr)| {
            matches!(
                expr,
                Expr::BinaryOp {
                    op: crate::BinaryOp::And,
                    ..
                }
            )
        })
        .unwrap();
    let Expr::BinaryOp { lhs, rhs, .. } = source.body.exprs[condition] else {
        unreachable!()
    };
    let (_, Expr::If { then_branch, .. }) = source
        .body
        .exprs
        .iter()
        .find(|(_, expr)| matches!(expr, Expr::If { condition: c, .. } if *c == condition))
        .unwrap()
    else {
        unreachable!()
    };
    let graph = flow_skeleton(db, func);
    let false_path = graph.reachable(outcome(lhs, false), |kind| kind != FlowEdgeKind::Dead);
    assert!(!false_path.contains(&enter(rhs)));
    assert!(!false_path.contains(&enter(*then_branch)));
    let true_path = graph.reachable(outcome(lhs, true), |kind| kind != FlowEdgeKind::Dead);
    assert!(true_path.contains(&enter(rhs)));
    assert!(true_path.contains(&enter(*then_branch)));
}

#[test]
fn merged_default_label_has_no_unmatched_continuation() {
    let (mut fixture, file) = vlie_salsa::TestDb::single_java(
        "class A { void f(int n) { switch(n) { case 0: default: return; } } }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let func = crate::file_functions(db, file)[0];
    let source = crate::function_body(db, func);
    let (switch, Expr::Match { arms, .. }) = source
        .body
        .exprs
        .iter()
        .find(|(_, expr)| matches!(expr, Expr::Match { .. }))
        .unwrap()
    else {
        unreachable!()
    };
    assert!(matches!(source.body.pats[arms[0].pat], Pat::Or(_)));
    let graph = flow_skeleton(db, func);
    assert!(graph.successors(FlowPoint::MatchMiss(switch)).is_empty());
}

#[test]
fn a_break_through_finally_cannot_resume_the_normal_loop_path() {
    let (mut fixture, file) = vlie_salsa::TestDb::single_kotlin(
        "fun f(b: Boolean) { while (b) { try { break } finally { println() } } println() }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let func = crate::file_functions(db, file)[0];
    let source = crate::function_body(db, func);
    let graph = flow_skeleton(db, func);
    let (jump, _) = source
        .body
        .exprs
        .iter()
        .find(|(id, expr)| {
            matches!(expr, Expr::Break { .. })
                && source
                    .source_map
                    .expr_source(*id)
                    .is_some_and(Option::is_some)
        })
        .unwrap();
    let (
        _,
        Expr::Try {
            finally: Some(clause),
            ..
        },
    ) = source
        .body
        .exprs
        .iter()
        .find(|(_, expr)| matches!(expr, Expr::Try { .. }))
        .unwrap()
    else {
        unreachable!()
    };
    let owner = graph.jump_targets().owner(jump).unwrap();
    let reached = graph.reachable(enter(jump), |kind| kind != FlowEdgeKind::Dead);
    assert!(reached.contains(&enter(*clause)));
    assert!(reached.contains(&exit(owner)));
    let Expr::Loop { body, .. } = source.body.exprs[owner] else {
        unreachable!()
    };
    assert!(!reached.contains(&enter(body)));
}

#[test]
fn typed_exception_route_is_reserved_before_attribution() {
    let (mut fixture, file) = vlie_salsa::TestDb::single_kotlin(
        "fun f(stop: Nothing) { try { stop } finally { println() }; println() }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let func = crate::file_functions(db, file)[0];
    let source = crate::function_body(db, func);
    let (stop, _) = source.body.exprs.iter().find(|(_, expr)| {
        matches!(expr, Expr::Path(path) if path.segments.last().is_some_and(|name| name == "stop"))
    }).unwrap();
    let (
        _,
        Expr::Try {
            finally: Some(clause),
            ..
        },
    ) = source
        .body
        .exprs
        .iter()
        .find(|(_, expr)| matches!(expr, Expr::Try { .. }))
        .unwrap()
    else {
        unreachable!()
    };
    let graph = flow_skeleton(db, func);
    let exception = graph.exception_exit(stop);
    assert!(
        matches!(exception, FlowPoint::FinallyEnter { clause: target, .. } if target == *clause)
    );
    assert_eq!(
        graph.exception_transfer(stop).unwrap().finally_clauses(),
        &[*clause]
    );
    let reached = graph.reachable(exception, |kind| kind != FlowEdgeKind::Dead);
    assert!(reached.contains(&enter(*clause)));
    assert!(reached.contains(&FlowPoint::AbruptExit));
    assert!(!reached.contains(&FlowPoint::BodyExit));
}

#[test]
fn kotlin_local_return_reaches_the_literal_continuation() {
    let (mut fixture, file) = vlie_salsa::TestDb::single_kotlin(
        "fun f(flag: Boolean) { run action@{ if (flag) return@action; println() }; println() }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let func = crate::file_functions(db, file)[0];
    let source = crate::function_body(db, func);
    let (lambda, _) = source
        .body
        .exprs
        .iter()
        .find(|(_, expr)| matches!(expr, Expr::Lambda { .. }))
        .unwrap();
    let (ret, _) = source
        .body
        .exprs
        .iter()
        .find(|(_, expr)| matches!(expr, Expr::Return { .. }))
        .unwrap();
    let graph = flow_skeleton(db, func);
    let reached = graph.reachable(enter(ret), |kind| kind != FlowEdgeKind::Dead);
    let call = graph.lambda_call(lambda).unwrap();
    assert!(reached.contains(&FlowPoint::LambdaReturn(lambda)));
    assert!(reached.contains(&exit(call)));
    assert!(!reached.contains(&exit(lambda)));
    assert!(!reached.contains(&FlowPoint::ReturnExit));
}

#[test]
fn kotlin_loop_jump_candidates_stop_at_local_function_boundary() {
    let (mut fixture, file) = vlie_salsa::TestDb::single_kotlin(
        "fun f(flag: Boolean) { outer@ while (flag) { run { break@outer }; fun local() { break@outer }; local() } }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let func = crate::file_functions(db, file)[0];
    let source = crate::function_body(db, func);
    let graph = flow_skeleton(db, func);
    let mut jumps: Vec<_> = source
        .body
        .exprs
        .iter()
        .filter(|(id, expr)| {
            matches!(expr, Expr::Break { .. })
                && source
                    .source_map
                    .expr_source(*id)
                    .is_some_and(Option::is_some)
        })
        .map(|(id, _)| id)
        .collect();
    jumps.sort_by_key(|&id| source.source_map.expr_range_in_body(id).start());
    assert_eq!(jumps.len(), 2);
    assert!(graph.jump_targets().owner(jumps[0]).is_some());
    assert!(graph.jump_targets().owner(jumps[1]).is_none());
}

#[test]
fn invocation_occurs_after_all_call_arguments() {
    let (mut fixture, file) =
        vlie_salsa::TestDb::single_kotlin("fun f() { consume({ println() }, sideEffect()) }");
    fixture.seal_workspace();
    let db = fixture.db();
    let func = crate::file_functions(db, file)[0];
    let source = crate::function_body(db, func);
    let (call, Expr::Call { args, .. }) = source
        .body
        .exprs
        .iter()
        .find(
            |(_, expr)| matches!(expr, Expr::Call { method_name, .. } if method_name == "consume"),
        )
        .unwrap()
    else {
        unreachable!()
    };
    let lambda = args[0];
    let later = args[1];
    let graph = flow_skeleton(db, func);
    let invocation = graph.lambda_invocation_point(lambda);
    assert_eq!(invocation, FlowPoint::InvokeLambda(lambda));
    assert_eq!(graph.lambda_call(lambda), Some(call));
    assert!(
        graph
            .successors(enter(lambda))
            .iter()
            .any(|edge| edge.target == exit(lambda) && edge.kind == FlowEdgeKind::Normal)
    );
    assert!(
        !graph
            .successors(enter(lambda))
            .iter()
            .any(|edge| edge.kind == FlowEdgeKind::LambdaEntry)
    );
    assert!(
        graph
            .successors(exit(later))
            .iter()
            .any(|edge| edge.target == invocation)
    );
    assert!(
        graph
            .successors(invocation)
            .iter()
            .any(|edge| edge.kind == FlowEdgeKind::LambdaEntry)
    );
    assert!(
        graph
            .successors(FlowPoint::LambdaReturn(lambda))
            .iter()
            .any(|edge| edge.target == exit(call) && edge.kind == FlowEdgeKind::LambdaExit)
    );
}

#[test]
fn java_selected_label_group_has_only_its_guard_as_a_failure_path() {
    let (mut fixture, file) = vlie_salsa::TestDb::single_java(
        "class A { int f(int n) { switch(n) { case 1: case 2: return 1; default: return 0; } } }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let func = crate::file_functions(db, file)[0];
    let source = crate::function_body(db, func);
    let (switch, _) = source
        .body
        .exprs
        .iter()
        .find(|(_, expr)| matches!(expr, Expr::Match { .. }))
        .unwrap();
    let graph = flow_skeleton(db, func);
    let Some(FlowControl::Match {
        scrutinee, arms, ..
    }) = graph.control(HirNode::Expr(switch))
    else {
        unreachable!()
    };
    assert_eq!(arms.len(), 2);
    let dispatch = graph.successors(exit(*scrutinee));
    assert!(
        arms.iter()
            .all(|arm| dispatch.iter().any(|edge| edge.target == arm.entry()))
    );
    let first = &arms[0];
    assert_eq!(first.alternatives().len(), 2);
    let selected = graph.successors(FlowPoint::Pattern(first.pat));
    assert_eq!(
        selected,
        &[FlowEdge {
            target: enter(first.body),
            kind: FlowEdgeKind::True
        }]
    );
}

#[test]
fn flow_skeleton_of_body_includes_local_class_points() {
    let (mut fixture, file) = vlie_salsa::TestDb::single_java(
        "class A { void f() { class Local {} Object o = new Object() {}; } }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let tree = vlie_item_tree::queries::item_tree(db, file);
    let func = crate::file_functions(db, file)
        .into_iter()
        .find(|f| {
            f.function_item(db, tree)
                .is_some_and(|item| item.name.as_str() == "f")
        })
        .unwrap();
    let source = crate::function_body(db, func);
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
    let func = crate::file_functions(db, file)[0];
    let source = crate::function_body(db, func);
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
        source_map: crate::BodySourceMap::default(),
        scopes: crate::BodyScopes::empty(),
    };
    let ret = bwsm.body.exprs.alloc(Expr::Return {
        value: None,
        target: None,
    });
    let brk = bwsm.body.exprs.alloc(Expr::Break {
        label: None,
        value: None,
    });
    let s1 = bwsm.body.stmts.alloc(crate::Stmt::Expr(ret));
    let s2 = bwsm.body.stmts.alloc(crate::Stmt::Expr(brk));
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
    let binding = body.bindings.alloc(crate::Binding {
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
        arms: Box::new([crate::MatchArm {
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
        let func = crate::file_functions(db, file)
            .into_iter()
            .find(|f| {
                f.function_item(db, tree)
                    .is_some_and(|item| item.name.as_str() == "f")
            })
            .expect("method f");
        let lowered = crate::function_body(db, func);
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
fn reachable_budget_exhaustion_falls_back_soundly_and_guards_cyclic_routes() {
    // Build 17 nested `loop { try { if (c) break; } finally { <inner> }; break; }`
    // frames so each level multiplies pending `FlowContext` routes by 2
    // (2^17 = 131_072 > MAX_REACHABLE_STATES = 65_536), forcing the
    // context-free fallback while keeping the synthetic HIR tiny.
    let mut body: Body<'static> = Body::default();
    let sentinel = body.exprs.alloc(Expr::Literal(crate::Literal {
        kind: crate::LiteralKind::Int(99),
    }));
    let mut inner = sentinel;
    for _ in 0..17 {
        let cond = body.exprs.alloc(Expr::Literal(crate::Literal {
            kind: crate::LiteralKind::Bool(true),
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
        let s1 = body.stmts.alloc(crate::Stmt::Expr(try_expr));
        let s2 = body.stmts.alloc(crate::Stmt::Expr(brk_after));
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
        reached.contains(&enter(sentinel)),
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
    let (mut small_fixture, small_file) = vlie_salsa::TestDb::single_kotlin(
        "fun f() { var x = 0; val lam = { x }; try { throw RuntimeException() } finally { x = 1 } }",
    );
    small_fixture.seal_workspace();
    let small_db = small_fixture.db();
    let small_func = crate::file_functions(small_db, small_file)[0];
    let small_source = crate::function_body(small_db, small_func);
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
    let (mut fixture, file) = vlie_salsa::TestDb::single_java(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let tree = vlie_item_tree::queries::item_tree(db, file);
    let func = crate::file_functions(db, file)
        .into_iter()
        .find(|f| {
            f.function_item(db, tree)
                .is_some_and(|item| item.name.as_str() == "f")
        })
        .expect("method f");
    let lowered = crate::function_body(db, func);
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
    let mut db = vlie_salsa::TestDb::new();
    let (_, file_id) = db.add_java("class Host { void f() {} }");
    let func = FunctionLoc::of_member(db.db(), file_id, vlie_declaration_types::ItemLoc::top_level(0), 0);

    // Build `n` deeply nested anonymous class declarations whose `NewAnonymous`
    // expressions have strictly contained ranges (1 byte shorter than each
    // `declaration_site`) and no forward `expr_map` entry, exercising the
    // sorted stack sweep and small-to-large `BinaryHeap` merge.
    let mut bwsm = BodyWithSourceMap {
        body: Body::default(),
        source_map: crate::BodySourceMap::default(),
        scopes: crate::BodyScopes::empty(),
    };
    let mut anons = Vec::with_capacity(n as usize);
    let mut expected_tids = Vec::with_capacity(n as usize);
    let span = n * 4;
    for i in 0..n {
        let start = i * 2;
        let end = span - i * 2;
        let decl_range = TextRange::new(TextSize::from(start), TextSize::from(end));
        let expr_range = TextRange::new(TextSize::from(start), TextSize::from(end - 1));
        let tid = crate::anonymous_class_type_id(db.db(), func, i);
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
            Some(crate::CstPtr::new(expr_range, SyntaxKind::NEW_EXPR)),
        );
        anons.push(crate::AnonymousClassInfo {
            base_type: TypeRef::named([], Name::new("Object")),
            other_supertypes: Box::new([]),
            diamond: false,
            qualified: false,
            declaration_site: Some(crate::CstPtr::new(decl_range, SyntaxKind::NEW_EXPR)),
            methods: Box::new([]),
            bodies: crate::InnerBodies::default(),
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
