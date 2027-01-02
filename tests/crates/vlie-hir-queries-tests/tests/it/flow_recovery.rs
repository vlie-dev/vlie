// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Synthetic-body recovery through the shared structural graph.

use vlie_hir_queries::flow::{FlowControl, FlowEdgeKind, FlowPoint, FlowSkeleton};
use vlie_hir_queries::{Body, Expr, HirNode};

#[test]
fn malformed_pattern_operands_keep_valid_match_paths() {
    use vlie_hir_queries::{Literal, LiteralKind, MatchArm, Pat};

    for kotlin in [false, true] {
        let mut body = Body::default();
        let selector = body.exprs.alloc(Expr::Literal(Literal {
            kind: LiteralKind::Bool(true),
        }));
        let missing = la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(u32::MAX));
        let broken = body.pats.alloc(Pat::Literal(missing));
        let first = body.exprs.alloc(Expr::Missing);
        let last = body.exprs.alloc(Expr::Missing);
        let fallback = body.pats.alloc(Pat::Wild);
        let root = body.exprs.alloc(Expr::Match {
            scrutinee: selector,
            arms: Box::new([
                MatchArm {
                    pat: broken,
                    guard: None,
                    body: first,
                    falls_through: false,
                },
                MatchArm {
                    pat: fallback,
                    guard: None,
                    body: last,
                    falls_through: false,
                },
            ]),
            is_expression: true,
        });
        body.body_expr = Some(root);

        let graph = FlowSkeleton::of_raw_body(&body, kotlin);
        let Some(FlowControl::Match { arms, .. }) = graph.control(HirNode::Expr(root)) else {
            panic!("match instruction");
        };
        let test = &arms[0].alternatives()[0];
        assert_eq!(test.entry(), FlowPoint::Pattern(broken));
        assert_eq!(test.boolean_test(), None);
        let reached = graph.reachable(FlowPoint::BodyEntry, |kind| kind != FlowEdgeKind::Dead);
        assert!(reached.contains(&FlowPoint::Exit(HirNode::Expr(first))));
        assert!(reached.contains(&FlowPoint::Exit(HirNode::Expr(last))));
        assert!(reached.contains(&FlowPoint::BodyExit));
        assert!(graph.control(HirNode::Expr(missing)).is_none());
        assert!(
            graph
                .predecessors(FlowPoint::Enter(HirNode::Expr(missing)))
                .is_empty()
        );
    }
}

#[test]
fn cyclic_match_pattern_with_no_valid_alternatives_keeps_arm_and_miss_paths() {
    use vlie_hir_queries::{MatchArm, Pat};

    let mut body = Body::default();
    let selector = body.exprs.alloc(Expr::Missing);
    let arm = body.exprs.alloc(Expr::Missing);
    let cycle = body.pats.alloc(Pat::Missing);
    body.pats[cycle] = Pat::Or(Box::new([cycle]));
    let root = body.exprs.alloc(Expr::Match {
        scrutinee: selector,
        arms: Box::new([MatchArm {
            pat: cycle,
            guard: None,
            body: arm,
            falls_through: false,
        }]),
        is_expression: false,
    });
    body.body_expr = Some(root);
    let graph = FlowSkeleton::of_raw_body(&body, true);
    let reached = graph.reachable(FlowPoint::BodyEntry, |kind| kind != FlowEdgeKind::Dead);
    assert!(reached.contains(&FlowPoint::Enter(HirNode::Expr(arm))));
    assert!(reached.contains(&FlowPoint::MatchMiss(root)));
    assert!(reached.contains(&FlowPoint::BodyExit));
}

#[test]
fn dangling_try_catches_and_finally_do_not_create_exception_routes() {
    use vlie_hir_queries::{Binding, CatchClause};

    let mut body = Body::default();
    let foreign = la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(u32::MAX));
    let value = body.exprs.alloc(Expr::Missing);
    let handler = body.exprs.alloc(Expr::Missing);
    let binding = body.bindings.alloc(Binding {
        name: "e".into(),
        is_mutable: false,
        annotations: Box::new([]),
    });
    for include_valid in [false, true] {
        let mut catches = vec![CatchClause {
            binding,
            exception_types: Box::new([]),
            body: foreign,
        }];
        if include_valid {
            catches.push(CatchClause {
                binding,
                exception_types: Box::new([]),
                body: handler,
            });
        }
        let root = body.exprs.alloc(Expr::Try {
            body: value,
            catches: catches.into_boxed_slice(),
            finally: Some(foreign),
            resource: None,
        });
        body.body_expr = Some(root);

        for kotlin in [false, true] {
            let graph = FlowSkeleton::of_raw_body(&body, kotlin);
            let Some(FlowControl::Try {
                catches,
                finally,
                unhandled,
                ..
            }) = graph.control(HirNode::Expr(root))
            else {
                panic!("try instruction");
            };
            let expected = if include_valid {
                vec![handler]
            } else {
                Vec::new()
            };
            assert_eq!(catches, &expected);
            assert_eq!(*finally, None);
            assert!(unhandled.finally_clauses().is_empty());
            assert_eq!(
                graph.exception_exit(value),
                if include_valid {
                    FlowPoint::CatchDispatch(root)
                } else {
                    FlowPoint::AbruptExit
                }
            );
            let reached = graph.reachable_with_potential_exceptions(FlowPoint::BodyEntry);
            assert_eq!(
                reached.contains(&FlowPoint::Enter(HirNode::Expr(handler))),
                include_valid
            );
            assert!(reached.contains(&FlowPoint::BodyExit));
            assert!(
                graph
                    .predecessors(FlowPoint::Enter(HirNode::Expr(foreign)))
                    .is_empty()
            );

            body.exprs[value] = Expr::Return {
                value: None,
                target: None,
            };
            let graph = FlowSkeleton::of_raw_body(&body, kotlin);
            let Some(FlowControl::Jump { transfer, .. }) = graph.control(HirNode::Expr(value))
            else {
                panic!("return instruction");
            };
            assert!(transfer.finally_clauses().is_empty());
            let reached = graph.reachable(FlowPoint::BodyEntry, |kind| kind != FlowEdgeKind::Dead);
            assert!(reached.contains(&FlowPoint::ReturnExit));
            body.exprs[value] = Expr::Missing;
        }
    }
}

#[test]
fn missing_required_control_operands_do_not_publish_foreign_points() {
    use vlie_hir_queries::{BinaryOp, MatchArm, Pat, UnaryOp};

    let mut body = Body::default();
    let foreign = la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(u32::MAX));
    let live = body.exprs.alloc(Expr::Missing);
    let pat = body.pats.alloc(Pat::Wild);
    let cases = [
        (
            "condition",
            Expr::If {
                condition: foreign,
                then_branch: live,
                else_branch: None,
            },
        ),
        (
            "loop body",
            Expr::Loop {
                body: foreign,
                step: Some(live),
                label: None,
            },
        ),
        (
            "boolean rhs",
            Expr::BinaryOp {
                lhs: live,
                rhs: foreign,
                op: BinaryOp::And,
            },
        ),
        (
            "elvis",
            Expr::Elvis {
                expr: foreign,
                fallback: live,
            },
        ),
        (
            "negation",
            Expr::UnaryOp {
                expr: foreign,
                op: UnaryOp::Not,
            },
        ),
        (
            "selector",
            Expr::Match {
                scrutinee: foreign,
                arms: Box::new([MatchArm {
                    pat,
                    guard: None,
                    body: live,
                    falls_through: false,
                }]),
                is_expression: true,
            },
        ),
        (
            "protected body",
            Expr::Try {
                body: foreign,
                catches: Box::new([]),
                finally: Some(live),
                resource: None,
            },
        ),
        (
            "monitor",
            Expr::Synchronized {
                lock: foreign,
                body: live,
            },
        ),
        (
            "assert",
            Expr::Assert {
                condition: foreign,
                message: Some(live),
            },
        ),
        ("throw", Expr::Throw(foreign)),
        (
            "safe receiver",
            Expr::SafeCall {
                receiver: foreign,
                call: live,
            },
        ),
        (
            "lambda",
            Expr::Lambda {
                params: Box::new([]),
                param_types: Box::new([]),
                return_type: None,
                body: foreign,
                label: None,
                signature: None,
            },
        ),
    ];
    let phantom = [
        FlowPoint::Enter(HirNode::Expr(foreign)),
        FlowPoint::Exit(HirNode::Expr(foreign)),
        FlowPoint::Outcome {
            expr: foreign,
            value: true,
        },
        FlowPoint::Outcome {
            expr: foreign,
            value: false,
        },
    ];
    let mut failures = Vec::new();
    for (name, expression) in cases {
        let root = body.exprs.alloc(expression);
        body.body_expr = Some(root);
        for kotlin in [false, true] {
            // Check the graph's edge relation, including unreachable edges.
            // A dangling operand has no owning instruction or graph point.
            let graph = FlowSkeleton::of_raw_body(&body, kotlin);
            if graph
                .edges()
                .any(|(from, edge)| phantom.contains(&from) || phantom.contains(&edge.target))
            {
                failures.push((name, kotlin));
            }
            let reached = graph.reachable(FlowPoint::BodyEntry, |kind| kind != FlowEdgeKind::Dead);
            if name == "throw" {
                assert!(reached.contains(&FlowPoint::AbruptExit));
            } else {
                assert!(reached.contains(&FlowPoint::BodyExit), "{name}");
                if !matches!(name, "negation" | "lambda") {
                    assert!(
                        reached.contains(&FlowPoint::Exit(HirNode::Expr(live))),
                        "{name}"
                    );
                }
            }
        }
    }
    assert!(failures.is_empty(), "foreign graph points: {failures:?}");
}

#[test]
fn missing_optional_control_operands_preserve_valid_routes() {
    let mut body = Body::default();
    let missing = la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(u32::MAX));
    let cont = body.exprs.alloc(Expr::Continue { label: None });
    let loop_expr = body.exprs.alloc(Expr::Loop {
        body: cont,
        step: Some(missing),
        label: None,
    });
    body.body_expr = Some(loop_expr);
    let graph = FlowSkeleton::of_raw_body(&body, false);
    let Some(FlowControl::Loop { step, .. }) = graph.control(HirNode::Expr(loop_expr)) else {
        panic!("loop control");
    };
    assert_eq!(*step, None);
    let Some(FlowControl::Jump { transfer, .. }) = graph.control(HirNode::Expr(cont)) else {
        panic!("continue control");
    };
    assert_eq!(transfer.target(), FlowPoint::Enter(HirNode::Expr(cont)));

    let returned = body.exprs.alloc(Expr::Return {
        value: Some(missing),
        target: None,
    });
    body.body_expr = Some(returned);
    let graph = FlowSkeleton::of_raw_body(&body, true);
    let Some(FlowControl::Jump { value, .. }) = graph.control(HirNode::Expr(returned)) else {
        panic!("return control");
    };
    assert_eq!(*value, None);
    let reached = graph.reachable(FlowPoint::BodyEntry, |kind| kind != FlowEdgeKind::Dead);
    assert!(reached.contains(&FlowPoint::ReturnExit));

    let condition = body.exprs.alloc(Expr::Missing);
    let branch = body.exprs.alloc(Expr::Missing);
    let conditional = body.exprs.alloc(Expr::If {
        condition,
        then_branch: branch,
        else_branch: Some(missing),
    });
    body.body_expr = Some(conditional);
    let graph = FlowSkeleton::of_raw_body(&body, true);
    let Some(FlowControl::If { else_branch, .. }) = graph.control(HirNode::Expr(conditional))
    else {
        panic!("conditional control");
    };
    assert_eq!(*else_branch, None);
    let reached = graph.reachable(FlowPoint::BodyEntry, |kind| kind != FlowEdgeKind::Dead);
    assert!(reached.contains(&FlowPoint::BodyExit));

    let assertion = body.exprs.alloc(Expr::Assert {
        condition,
        message: Some(missing),
    });
    body.body_expr = Some(assertion);
    let graph = FlowSkeleton::of_raw_body(&body, false);
    let Some(FlowControl::Assert { message, .. }) = graph.control(HirNode::Expr(assertion)) else {
        panic!("assert control");
    };
    assert_eq!(*message, None);
    let reached = graph.reachable(FlowPoint::BodyEntry, |kind| kind != FlowEdgeKind::Dead);
    assert!(reached.contains(&FlowPoint::AbruptExit));
    assert!(reached.contains(&FlowPoint::BodyExit));

    let first_param = body.pats.alloc(vlie_hir_queries::Pat::Wild);
    let second_param = body.pats.alloc(vlie_hir_queries::Pat::Wild);
    let default = body.exprs.alloc(Expr::Missing);
    let lambda = body.exprs.alloc(Expr::Lambda {
        params: Box::new([first_param, second_param]),
        param_types: Box::new([None, None]),
        return_type: None,
        body: branch,
        label: None,
        signature: Some(Box::new(vlie_hir_queries::FunctionSignature {
            receiver_type: None,
            context_params: Box::new([]),
            type_params: Box::new([]),
            param_defaults: Box::new([(first_param, missing), (second_param, default)]),
            vararg: None,
        })),
    });
    body.body_expr = Some(lambda);
    let graph = FlowSkeleton::of_raw_body(&body, true);
    let Some(FlowControl::Lambda { defaults, .. }) = graph.control(HirNode::Expr(lambda)) else {
        panic!("lambda control");
    };
    assert_eq!(defaults.as_slice(), &[default]);
    assert_eq!(
        graph.lambda_entry(lambda),
        Some(FlowPoint::DefaultArgument(default))
    );
}

#[test]
fn malformed_match_arm_addresses_do_not_hide_the_written_default() {
    use vlie_hir_queries::{MatchArm, Pat};

    let mut body = Body::default();
    let selector = body.exprs.alloc(Expr::Missing);
    let value = body.exprs.alloc(Expr::Missing);
    let invalid_expr = la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(u32::MAX));
    let invalid_pat = la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(u32::MAX));
    let default = body.pats.alloc(Pat::Wild);
    let root = body.exprs.alloc(Expr::Match {
        scrutinee: selector,
        arms: Box::new([
            MatchArm {
                pat: invalid_pat,
                guard: None,
                body: value,
                falls_through: false,
            },
            MatchArm {
                pat: default,
                guard: Some(invalid_expr),
                body: value,
                falls_through: false,
            },
            MatchArm {
                pat: default,
                guard: None,
                body: invalid_expr,
                falls_through: false,
            },
            MatchArm {
                pat: default,
                guard: None,
                body: value,
                falls_through: false,
            },
        ]),
        is_expression: true,
    });
    body.body_expr = Some(root);
    for kotlin in [false, true] {
        let graph = FlowSkeleton::of_raw_body(&body, kotlin);
        let Some(FlowControl::Match {
            arms,
            default: has_default,
            ..
        }) = graph.control(HirNode::Expr(root))
        else {
            panic!("match instruction");
        };
        assert_eq!(arms.len(), 1);
        assert!(*has_default);
        assert_eq!(arms[0].body, value);
        let reached = graph.reachable(FlowPoint::BodyEntry, |kind| kind != FlowEdgeKind::Dead);
        assert!(reached.contains(&FlowPoint::Exit(HirNode::Expr(value))));
        assert!(reached.contains(&FlowPoint::BodyExit));
    }
}

#[test]
fn unused_arena_entries_cannot_own_live_receiver_or_lambda_evaluation() {
    let mut body = Body::default();
    let receiver = body.exprs.alloc(Expr::Missing);
    let access = body.exprs.alloc(Expr::FieldAccess {
        receiver,
        name: "value".into(),
    });
    let safe_call = body.exprs.alloc(Expr::SafeCall {
        receiver,
        call: access,
    });
    body.body_expr = Some(access);
    let graph = FlowSkeleton::of_raw_body(&body, true);
    let reachable = graph.reachable(FlowPoint::BodyEntry, |kind| kind != FlowEdgeKind::Dead);
    assert!(reachable.contains(&FlowPoint::Exit(HirNode::Expr(receiver))));

    body.body_expr = Some(safe_call);
    let graph = FlowSkeleton::of_raw_body(&body, true);
    assert!(
        graph
            .successors(FlowPoint::Enter(HirNode::Expr(safe_call)))
            .iter()
            .any(|edge| edge.target == FlowPoint::Enter(HirNode::Expr(receiver)))
    );
    assert!(
        graph
            .successors(FlowPoint::Enter(HirNode::Expr(access)))
            .iter()
            .all(|edge| edge.target != FlowPoint::Enter(HirNode::Expr(receiver)))
    );

    let lambda = body.exprs.alloc(Expr::Lambda {
        params: Box::new([]),
        param_types: Box::new([]),
        return_type: None,
        body: receiver,
        label: None,
        signature: None,
    });
    let call = body.exprs.alloc(Expr::Call {
        receiver: None,
        method_name: "run".into(),
        args: Box::new([lambda]),
        arg_names: Box::new([]),
        type_args: Box::new([]),
        outer: None,
    });
    body.body_expr = Some(lambda);
    let graph = FlowSkeleton::of_raw_body(&body, true);
    assert_eq!(graph.lambda_call(lambda), None);
    assert_eq!(
        graph.lambda_invocation_point(lambda),
        FlowPoint::Enter(HirNode::Expr(lambda))
    );
    let reachable = graph.reachable(FlowPoint::BodyEntry, |kind| kind != FlowEdgeKind::Dead);
    assert!(reachable.contains(&FlowPoint::Exit(HirNode::Expr(receiver))));
    assert!(reachable.contains(&FlowPoint::BodyExit));

    body.body_expr = Some(call);
    let graph = FlowSkeleton::of_raw_body(&body, true);
    assert_eq!(graph.lambda_call(lambda), Some(call));
    assert_eq!(graph.call_lambdas(call), &[lambda]);
    assert_eq!(
        graph.lambda_invocation_point(lambda),
        FlowPoint::InvokeLambda(lambda)
    );
    assert!(
        graph
            .successors(FlowPoint::Exit(HirNode::Expr(lambda)))
            .iter()
            .any(|edge| edge.target == FlowPoint::InvokeLambda(lambda))
    );
}

#[test]
fn malformed_safe_selector_keeps_written_receiver_in_graph() {
    let mut body = Body::default();
    let receiver = body.exprs.alloc(Expr::Missing);
    let missing = la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(u32::MAX));
    let safe = body.exprs.alloc(Expr::SafeCall {
        receiver,
        call: missing,
    });
    body.body_expr = Some(safe);
    let graph = FlowSkeleton::of_raw_body(&body, true);
    let reachable = graph.reachable(FlowPoint::BodyEntry, |kind| kind != FlowEdgeKind::Dead);
    assert!(reachable.contains(&FlowPoint::Exit(HirNode::Expr(receiver))));
    assert!(reachable.contains(&FlowPoint::BodyExit));
    assert!(
        graph
            .predecessors(FlowPoint::Enter(HirNode::Expr(missing)))
            .is_empty()
    );
}
