// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for parameter defaults, lambda lifecycles, call-owned pending
//! callbacks, non-local returns/breaks/continues, and deep iterative lowering
//! in `vlie-cfg-model`'s builder.

use rustc_hash::FxHashSet;
use vlie_binary_declarations::InvocationKind;
use vlie_cfg_model::builder::{KotlinInputs, cfg};
use vlie_cfg_model::{
    BasicBlockId, Cfg, CfgOp, SwitchCoverage, Terminator, reachable_blocks, unreachable_blocks,
};
use vlie_hir_queries::{
    Body, BodyScopes, BodyWithSourceMap, Expr, ExprId, ExprTypeMap, InferenceExtras,
    InferenceResult, Literal, LiteralKind, LoopJump, NonLocalLoopJump, SparseMap, UnaryOp,
    each_child,
};
use vlie_name_resolution::constant::BodyConstants;
use vlie_runtime::depth::MAX_DEPTH;

use crate::support::{binding_named, kotlin_cfg_default, kotlin_cfg_with, with_kotlin_skeleton};

fn infer_with_extras<'db>(extras: InferenceExtras<'db>) -> InferenceResult<'db> {
    InferenceResult::new(
        ExprTypeMap::empty(),
        SparseMap::empty(),
        SparseMap::empty(),
        SparseMap::empty(),
        SparseMap::empty(),
        Vec::new(),
        extras,
    )
}

fn infer_lambdas<'db>(
    invocations: Vec<(ExprId<'db>, Option<InvocationKind>)>,
    outcomes: Vec<(ExprId<'db>, bool)>,
) -> InferenceResult<'db> {
    infer_with_extras(InferenceExtras {
        lambda_invocations: SparseMap::from_entries(invocations),
        lambda_outcomes: SparseMap::from_entries(outcomes),
        ..InferenceExtras::default()
    })
}

fn build_kt<'db>(
    bwsm: &BodyWithSourceMap<'db>,
    sk: &vlie_hir_queries::flow::FlowSkeleton<'db>,
    infer: &InferenceResult<'db>,
) -> Cfg<'db> {
    kotlin_cfg_with(bwsm, sk, infer, &KotlinInputs::default(), &|_, _| true)
}

fn exprs_within<'db>(body: &Body<'db>, root: ExprId<'db>) -> Vec<ExprId<'db>> {
    use vlie_hir_queries::HirNode;
    let mut found = Vec::new();
    let mut stack = vec![HirNode::Expr(root)];
    while let Some(node) = stack.pop() {
        if let HirNode::Expr(id) = node {
            found.push(id);
        }
        each_child(body, node, |child| stack.push(child));
    }
    found
}

fn find_call<'db>(bwsm: &BodyWithSourceMap<'db>, name: &str) -> ExprId<'db> {
    bwsm.body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            Expr::Call { method_name, .. } if method_name == name => Some(id),
            _ => None,
        })
        .unwrap_or_else(|| panic!("call `{name}` not found"))
}

fn find_loop<'db>(bwsm: &BodyWithSourceMap<'db>) -> ExprId<'db> {
    bwsm.body
        .exprs
        .iter()
        .find_map(|(id, e)| matches!(e, Expr::Loop { .. }).then_some(id))
        .expect("Loop not found")
}

fn lambda_of_call<'db>(bwsm: &BodyWithSourceMap<'db>, call_name: &str) -> ExprId<'db> {
    let call_id = find_call(bwsm, call_name);
    let Expr::Call { args, .. } = &bwsm.body.exprs[call_id] else {
        panic!("expected Expr::Call for `{call_name}`");
    };
    args.iter()
        .copied()
        .find(|&arg| matches!(bwsm.body.exprs[arg], Expr::Lambda { .. }))
        .unwrap_or_else(|| panic!("no lambda argument found on call `{call_name}`"))
}

fn lambda_body<'db>(bwsm: &BodyWithSourceMap<'db>, lambda: ExprId<'db>) -> ExprId<'db> {
    let Expr::Lambda { body, .. } = bwsm.body.exprs[lambda] else {
        panic!("expected Expr::Lambda");
    };
    body
}

fn find_return_in<'db>(bwsm: &BodyWithSourceMap<'db>, lambda: ExprId<'db>) -> ExprId<'db> {
    exprs_within(&bwsm.body, lambda_body(bwsm, lambda))
        .into_iter()
        .find(|&id| matches!(bwsm.body.exprs[id], Expr::Return { .. }))
        .expect("return expression not found in lambda")
}

fn find_break_and_continue_in<'db>(
    bwsm: &BodyWithSourceMap<'db>,
    lambda: ExprId<'db>,
) -> (ExprId<'db>, ExprId<'db>) {
    let inside = exprs_within(&bwsm.body, lambda_body(bwsm, lambda));
    let brk = inside
        .iter()
        .copied()
        .find(|&id| matches!(bwsm.body.exprs[id], Expr::Break { .. }))
        .expect("break not found in lambda");
    let cont = inside
        .iter()
        .copied()
        .find(|&id| matches!(bwsm.body.exprs[id], Expr::Continue { .. }))
        .expect("continue not found in lambda");
    (brk, cont)
}

fn make_loop_jumps<'db>(
    brk: ExprId<'db>,
    cont: ExprId<'db>,
    loop_expr: ExprId<'db>,
) -> Box<[NonLocalLoopJump<'db>]> {
    Box::new([
        NonLocalLoopJump {
            source: brk,
            target: loop_expr,
            kind: LoopJump::Break,
        },
        NonLocalLoopJump {
            source: cont,
            target: loop_expr,
            kind: LoopJump::Continue,
        },
    ])
}

fn assert_loop_nested_exits<'db>(
    g: &Cfg<'db>,
    brk: ExprId<'db>,
    cont: ExprId<'db>,
    after: ExprId<'db>,
) {
    let brk_arm = find_block_with_op(g, |op| *op == CfgOp::NestedExit(0, brk))
        .expect("caller break NestedExit missing");
    let cont_arm = find_block_with_op(g, |op| *op == CfgOp::NestedExit(0, cont))
        .expect("caller continue NestedExit missing");
    let Terminator::Goto(break_target) = g.blocks[brk_arm].terminator else {
        panic!("break NestedExit arm must Goto break_target");
    };
    assert!(normal_reachable_from(g, break_target).contains(&g.expr_block_map[&after]));
    let Terminator::Goto(continue_target) = g.blocks[cont_arm].terminator else {
        panic!("continue NestedExit arm must Goto loop header");
    };
    assert!(normal_reachable_from(g, continue_target).contains(&brk_arm));
}

fn normal_reachable_from<'db>(
    g: &Cfg<'db>,
    start: BasicBlockId<'db>,
) -> FxHashSet<BasicBlockId<'db>> {
    let mut seen = FxHashSet::default();
    let mut stack = vec![start];
    seen.insert(start);
    while let Some(block) = stack.pop() {
        for succ in g.blocks[block].terminator.successors() {
            if seen.insert(succ) {
                stack.push(succ);
            }
        }
    }
    seen
}

fn find_block_with_op<'db>(
    g: &Cfg<'db>,
    pred: impl Fn(&CfgOp<'db>) -> bool,
) -> Option<BasicBlockId<'db>> {
    g.blocks
        .iter()
        .find_map(|(id, block)| block.ops.iter().any(&pred).then_some(id))
}

fn op_pos<'db>(ops: &[CfgOp<'db>], pred: impl Fn(&CfgOp<'db>) -> bool, label: &str) -> usize {
    ops.iter()
        .position(pred)
        .unwrap_or_else(|| panic!("expected op `{label}` in {ops:?}"))
}

#[test]
fn param_default_branches_to_omitted_evaluation_and_joins_supplied_path() {
    let src = "fun g(): Int = 1\nfun f(a: Int = g()): Int = a";
    with_kotlin_skeleton(src, "f", |bwsm, skeleton| {
        let g = kotlin_cfg_default(bwsm, skeleton);
        let a = binding_named(bwsm, "a");
        let g_call = find_call(bwsm, "g");
        assert_eq!(bwsm.body.param_defaults.len(), 1);
        let default_a = bwsm.body.param_defaults[0].1;

        let Terminator::Switch {
            scrutinee,
            arms,
            default,
        } = &g.blocks[g.entry].terminator
        else {
            panic!("entry must Switch on parameter default");
        };
        assert_eq!(*scrutinee, default_a);
        assert_eq!(arms.len(), 1);
        let omitted = arms[0].1;
        let join = default.expect("supplied path must be Switch default");

        assert!(g.blocks[omitted].ops.contains(&CfgOp::Expr(g_call)));
        assert_eq!(g.blocks[omitted].terminator, Terminator::Goto(join));
        assert!(
            g.blocks[join]
                .ops
                .iter()
                .any(|op| matches!(op, CfgOp::Read(b, _) if *b == a))
        );
    });
}

#[test]
fn multiple_param_defaults_chain_in_declaration_order_before_body() {
    let src = "fun g(): Int = 1\nfun f(a: Int = g(), b: Int = a + 1): Int = a + b";
    with_kotlin_skeleton(src, "f", |bwsm, skeleton| {
        let g = kotlin_cfg_default(bwsm, skeleton);
        let (a, b) = (binding_named(bwsm, "a"), binding_named(bwsm, "b"));
        assert_eq!(bwsm.body.param_defaults.len(), 2);
        let (def_a, def_b) = (bwsm.body.param_defaults[0].1, bwsm.body.param_defaults[1].1);

        let Terminator::Switch {
            scrutinee: scrut_a,
            arms: arms_a,
            default: Some(join_a),
        } = &g.blocks[g.entry].terminator
        else {
            panic!("entry must switch on first default");
        };
        assert_eq!(*scrut_a, def_a);
        assert_eq!(g.blocks[arms_a[0].1].terminator, Terminator::Goto(*join_a));

        let Terminator::Switch {
            scrutinee: scrut_b,
            arms: arms_b,
            default: Some(join_b),
        } = &g.blocks[*join_a].terminator
        else {
            panic!("first join must switch on second default");
        };
        assert_eq!(*scrut_b, def_b);
        let omitted_b = arms_b[0].1;
        assert!(
            g.blocks[omitted_b]
                .ops
                .iter()
                .any(|op| matches!(op, CfgOp::Read(id, _) if *id == a)),
            "second default `a + 1` must read `a`"
        );
        assert_eq!(g.blocks[omitted_b].terminator, Terminator::Goto(*join_b));
        assert!(
            g.blocks[*join_b]
                .ops
                .iter()
                .any(|op| matches!(op, CfgOp::Read(id, _) if *id == b))
        );
    });
}

#[test]
fn stored_lambda_emits_nested_op_in_place_without_in_place_flags() {
    let src = "fun useFn(fn: () -> Int) {}\nfun f() { val fn = { 1 }; useFn(fn) }";
    with_kotlin_skeleton(src, "f", |bwsm, skeleton| {
        let g = kotlin_cfg_default(bwsm, skeleton);
        assert_eq!(g.nested.len(), 1);
        let nested = &g.nested[0];
        assert!(!nested.invoked_in_place);
        assert!(!nested.called_in_place);
        assert!(nested.graph.lambda_body);

        let lam = nested.lambda;
        let ops = &g.blocks[g.expr_block_map[&lam]].ops;
        let p_expr = op_pos(ops, |op| *op == CfgOp::Expr(lam), "Expr(lambda)");
        let p_nested = op_pos(ops, |op| *op == CfgOp::Nested(0), "Nested(0)");
        assert_eq!(p_nested, p_expr + 1, "stored lambda emits Nested in place");
    });
}

#[test]
fn in_place_exactly_once_completing_and_non_completing_lambdas() {
    let src = "fun runBlock(b: () -> Unit) {}\nfun after() {}\nfun f() { runBlock {}; after() }";
    with_kotlin_skeleton(src, "f", |bwsm, sk| {
        let lam = lambda_of_call(bwsm, "runBlock");
        let after = find_call(bwsm, "after");
        let infer = infer_lambdas(
            vec![(lam, Some(InvocationKind::ExactlyOnce))],
            vec![(lam, true)],
        );
        let g = build_kt(bwsm, sk, &infer);
        assert!(g.nested[0].invoked_in_place && g.nested[0].called_in_place);
        assert!(g.completes_normally());
        let nested_b = find_block_with_op(&g, |op| *op == CfgOp::Nested(0)).expect("Nested(0)");
        assert_eq!(nested_b, g.expr_block_map[&after]);
    });

    with_kotlin_skeleton(src, "f", |bwsm, sk| {
        let lam = lambda_of_call(bwsm, "runBlock");
        let after = find_call(bwsm, "after");
        let infer = infer_lambdas(
            vec![(lam, Some(InvocationKind::ExactlyOnce))],
            vec![(lam, false)],
        );
        let g = build_kt(bwsm, sk, &infer);
        assert!(g.nested[0].invoked_in_place && g.nested[0].called_in_place);
        assert!(!g.completes_normally());
        let ran = find_block_with_op(&g, |op| *op == CfgOp::Nested(0)).expect("Nested(0)");
        assert_eq!(
            g.blocks[ran].terminator,
            Terminator::Throw { target: g.exit }
        );
        let dead = g.blocks[ran]
            .dead_successor
            .expect("diverging ExactlyOnce must emit dead_successor");
        assert!(normal_reachable_from(&g, dead).contains(&g.expr_block_map[&after]));
        assert!(unreachable_blocks(&g).contains(&g.expr_block_map[&after]));
    });
}

#[test]
fn in_place_optional_lambda_adds_bypass_edge_and_completes_even_when_diverging() {
    let src = "\
fun maybeRun(b: () -> Unit) {}
fun after() {}
fun f() { maybeRun { throw RuntimeException() }; after() }";
    for (completes, label) in [(false, "diverging_optional"), (true, "completing_optional")] {
        with_kotlin_skeleton(src, "f", |bwsm, sk| {
            let lam = lambda_of_call(bwsm, "maybeRun");
            let after = find_call(bwsm, "after");
            let infer = infer_lambdas(
                vec![(lam, Some(InvocationKind::Optional))],
                vec![(lam, completes)],
            );
            let g = build_kt(bwsm, sk, &infer);
            assert!(
                g.nested[0].invoked_in_place && !g.nested[0].called_in_place,
                "{label}"
            );
            assert!(
                g.completes_normally(),
                "{label}: bypass edge allows completion"
            );

            let after_b = g.expr_block_map[&after];
            assert!(reachable_blocks(&g).contains(&after_b), "{label}");
            let bypass = g
                .blocks
                .iter()
                .find_map(|(id, block)| {
                    matches!(
                        block.terminator,
                        Terminator::Switch {
                            scrutinee,
                            default: Some(_),
                            ..
                        } if scrutinee == lam
                    )
                    .then_some(id)
                })
                .unwrap_or_else(|| panic!("{label}: bypass Switch missing"));
            let Terminator::Switch {
                arms,
                default: Some(next),
                ..
            } = &g.blocks[bypass].terminator
            else {
                panic!("{label}: expected bypass Switch");
            };
            assert_eq!(arms.len(), 1, "{label}");
            assert!(
                normal_reachable_from(&g, *next).contains(&after_b),
                "{label}"
            );

            let ran = find_block_with_op(&g, |op| *op == CfgOp::Nested(0)).expect("Nested(0)");
            let expected = if completes {
                Terminator::Goto(*next)
            } else {
                Terminator::Throw { target: g.exit }
            };
            assert_eq!(g.blocks[ran].terminator, expected, "{label}");
        });
    }
}

#[test]
fn in_place_at_least_once_lambda_creates_back_edge_loop_to_dispatch() {
    let src = "fun rep(b: () -> Unit) {}\nfun after() {}\nfun f() { rep {}; after() }";
    with_kotlin_skeleton(src, "f", |bwsm, sk| {
        let lam = lambda_of_call(bwsm, "rep");
        let after = find_call(bwsm, "after");
        let infer = infer_lambdas(
            vec![(lam, Some(InvocationKind::AtLeastOnce))],
            vec![(lam, true)],
        );
        let g = build_kt(bwsm, sk, &infer);
        assert!(g.nested[0].invoked_in_place && g.nested[0].called_in_place);
        assert!(g.completes_normally());

        let ran = find_block_with_op(&g, |op| *op == CfgOp::Nested(0)).expect("Nested(0)");
        let Terminator::Switch {
            scrutinee,
            arms,
            default: Some(next),
        } = &g.blocks[ran].terminator
        else {
            panic!("AtLeastOnce `ran` must Switch between back-edge and exit");
        };
        assert_eq!(*scrutinee, lam);
        assert_eq!(arms.len(), 1);
        assert_eq!(g.blocks[arms[0].1].terminator, Terminator::Goto(ran));
        assert!(normal_reachable_from(&g, *next).contains(&g.expr_block_map[&after]));
    });

    // Unknown bound (`Some(None)`): bypass edge and repeat back edge.
    with_kotlin_skeleton(src, "f", |bwsm, sk| {
        let lam = lambda_of_call(bwsm, "rep");
        let g = build_kt(
            bwsm,
            sk,
            &infer_lambdas(vec![(lam, None)], vec![(lam, true)]),
        );
        assert!(g.nested[0].invoked_in_place && !g.nested[0].called_in_place);
        let ran = find_block_with_op(&g, |op| *op == CfgOp::Nested(0)).expect("Nested(0)");
        assert!(matches!(
            g.blocks[ran].terminator,
            Terminator::Switch {
                scrutinee,
                default: Some(_),
                ..
            } if scrutinee == lam
        ));
    });
}

#[test]
fn call_owned_pending_callbacks_run_after_subsequent_arguments() {
    let src = "\
fun call(a: () -> Unit, y: Int, b: () -> Unit) {}
fun f(y: Int) { var x = 0; call({ x = 1 }, y, { x = 2 }) }";
    with_kotlin_skeleton(src, "f", |bwsm, sk| {
        let y = binding_named(bwsm, "y");
        let call_id = find_call(bwsm, "call");
        let Expr::Call { args, .. } = &bwsm.body.exprs[call_id] else {
            panic!("expected Expr::Call");
        };
        let (lam1, lam2) = (args[0], args[2]);
        let infer = infer_lambdas(
            vec![
                (lam1, Some(InvocationKind::ExactlyOnce)),
                (lam2, Some(InvocationKind::ExactlyOnce)),
            ],
            vec![(lam1, true), (lam2, true)],
        );
        let g = build_kt(bwsm, sk, &infer);

        let ops = &g.blocks[g.expr_block_map[&call_id]].ops;
        let order = [
            op_pos(ops, |op| *op == CfgOp::Expr(lam1), "Expr(lam1)"),
            op_pos(
                ops,
                |op| matches!(op, CfgOp::Read(b, _) if *b == y),
                "Read(y)",
            ),
            op_pos(ops, |op| *op == CfgOp::Expr(lam2), "Expr(lam2)"),
            op_pos(ops, |op| *op == CfgOp::Nested(0), "Nested(0)"),
            op_pos(ops, |op| *op == CfgOp::Nested(1), "Nested(1)"),
            op_pos(ops, |op| *op == CfgOp::Expr(call_id), "Expr(call)"),
        ];
        for pair in order.windows(2) {
            assert!(
                pair[0] < pair[1],
                "callbacks must run after args: {order:?}"
            );
        }
    });
}

#[test]
fn nonlocal_return_from_inline_lambda_emits_nested_exit_to_caller_return() {
    let src = "\
fun inlineRun(b: () -> Unit) {}
fun f(cond: Boolean): Int { inlineRun { if (cond) return 1 }; return 2 }";
    with_kotlin_skeleton(src, "f", |bwsm, sk| {
        let lam = lambda_of_call(bwsm, "inlineRun");
        let ret1 = find_return_in(bwsm, lam);
        let infer = infer_lambdas(
            vec![(lam, Some(InvocationKind::ExactlyOnce))],
            vec![(lam, true)],
        );
        let g = build_kt(bwsm, sk, &infer);

        let nested = &g.nested[0];
        assert!(nested.graph.nonlocal_exits.iter().any(|&(e, blk)| {
            e == ret1 && nested.graph.blocks[blk].terminator == Terminator::Goto(nested.graph.exit)
        }));
        let exit_arm = find_block_with_op(&g, |op| *op == CfgOp::NestedExit(0, ret1))
            .expect("caller NestedExit missing");
        assert_eq!(
            g.blocks[exit_arm].terminator,
            Terminator::Return { exit: g.exit }
        );
    });
}

#[test]
fn labeled_return_targeting_outer_lambda_terminates_outer_lambda_not_function() {
    let src = "\
fun outerRun(b: () -> Unit) {}
fun innerRun(b: () -> Unit) {}
fun mark() {}
fun f(c: Boolean): Int {
    outerRun { innerRun { if (c) return@outerRun }; mark() }
    return 2
}";
    with_kotlin_skeleton(src, "f", |bwsm, sk| {
        let (outer_lam, inner_lam) = (
            lambda_of_call(bwsm, "outerRun"),
            lambda_of_call(bwsm, "innerRun"),
        );
        let ret_outer = find_return_in(bwsm, inner_lam);
        let infer = infer_lambdas(
            vec![
                (outer_lam, Some(InvocationKind::ExactlyOnce)),
                (inner_lam, Some(InvocationKind::ExactlyOnce)),
            ],
            vec![(outer_lam, true), (inner_lam, true)],
        );
        let g = build_kt(bwsm, sk, &infer);

        let outer_g = &g.nested[0].graph;
        let inner_g = &outer_g.nested[0].graph;
        assert!(inner_g.nonlocal_exits.iter().any(|&(e, _)| e == ret_outer));

        let outer_arm = find_block_with_op(outer_g, |op| *op == CfgOp::NestedExit(0, ret_outer))
            .expect("outer lambda NestedExit missing");
        assert_eq!(
            outer_g.blocks[outer_arm].terminator,
            Terminator::Return { exit: outer_g.exit }
        );
        assert!(outer_g.nonlocal_exits.is_empty());
        assert!(find_block_with_op(&g, |op| matches!(op, CfgOp::NestedExit(..))).is_none());
    });
}

#[test]
fn two_level_nested_inline_lambdas_forward_return_to_enclosing_function() {
    let src = "\
fun outerRun(b: () -> Unit) {}
fun innerRun(b: () -> Unit) {}
fun f(c: Boolean): Int { outerRun { innerRun { if (c) return 1 } }; return 2 }";
    with_kotlin_skeleton(src, "f", |bwsm, sk| {
        let (outer_lam, inner_lam) = (
            lambda_of_call(bwsm, "outerRun"),
            lambda_of_call(bwsm, "innerRun"),
        );
        let ret1 = find_return_in(bwsm, inner_lam);
        let infer = infer_lambdas(
            vec![
                (outer_lam, Some(InvocationKind::ExactlyOnce)),
                (inner_lam, Some(InvocationKind::ExactlyOnce)),
            ],
            vec![(outer_lam, true), (inner_lam, true)],
        );
        let g = build_kt(bwsm, sk, &infer);

        let outer_g = &g.nested[0].graph;
        assert!(
            outer_g.nested[0]
                .graph
                .nonlocal_exits
                .iter()
                .any(|&(e, _)| e == ret1)
        );

        let outer_arm = find_block_with_op(outer_g, |op| *op == CfgOp::NestedExit(0, ret1))
            .expect("outer lambda must forward ret1");
        assert_eq!(
            outer_g.blocks[outer_arm].terminator,
            Terminator::Goto(outer_g.exit)
        );
        assert!(
            outer_g
                .nonlocal_exits
                .iter()
                .any(|&(e, blk)| e == ret1 && blk == outer_arm)
        );

        let top_arm = find_block_with_op(&g, |op| *op == CfgOp::NestedExit(0, ret1))
            .expect("caller must materialize forwarded ret1");
        assert_eq!(
            g.blocks[top_arm].terminator,
            Terminator::Return { exit: g.exit }
        );
    });
}

#[test]
fn unreachable_return_inside_inline_lambda_is_excluded_from_caller_nested_exits() {
    let src = "\
fun inlineRun(b: () -> Unit) {}
fun f(c: Boolean): Int {
    inlineRun { if (c) { throw RuntimeException(); return 1 } }
    return 2
}";
    with_kotlin_skeleton(src, "f", |bwsm, sk| {
        let lam = lambda_of_call(bwsm, "inlineRun");
        let ret1 = find_return_in(bwsm, lam);
        let infer = infer_lambdas(
            vec![(lam, Some(InvocationKind::ExactlyOnce))],
            vec![(lam, true)],
        );
        let g = build_kt(bwsm, sk, &infer);

        let nested_g = &g.nested[0].graph;
        assert!(unreachable_blocks(nested_g).contains(&nested_g.expr_block_map[&ret1]));
        assert!(find_block_with_op(&g, |op| matches!(op, CfgOp::NestedExit(..))).is_none());
    });
}

#[test]
fn nonlocal_return_crossing_caller_try_finally_runs_finally_before_returning() {
    let src = "\
fun inlineRun(b: () -> Unit) {}
fun cleanup() {}
fun f(c: Boolean): Int {
    try { inlineRun { if (c) return 1 } } finally { cleanup() }
    return 2
}";
    with_kotlin_skeleton(src, "f", |bwsm, sk| {
        let lam = lambda_of_call(bwsm, "inlineRun");
        let cleanup = find_call(bwsm, "cleanup");
        let ret1 = find_return_in(bwsm, lam);
        let infer = infer_lambdas(
            vec![(lam, Some(InvocationKind::ExactlyOnce))],
            vec![(lam, true)],
        );
        let g = build_kt(bwsm, sk, &infer);

        let exit_arm = find_block_with_op(&g, |op| *op == CfgOp::NestedExit(0, ret1))
            .expect("caller NestedExit arm missing");
        let mut cursor = exit_arm;
        let mut saw_cleanup = false;
        let mut seen = FxHashSet::default();
        while seen.insert(cursor) {
            if g.blocks[cursor].ops.contains(&CfgOp::Expr(cleanup)) {
                saw_cleanup = true;
            }
            match g.blocks[cursor].terminator {
                Terminator::Goto(next) => cursor = next,
                _ => break,
            }
        }
        assert!(
            saw_cleanup,
            "non-local return crossing try-finally must run cleanup()"
        );
        assert_eq!(
            g.blocks[cursor].terminator,
            Terminator::Return { exit: g.exit }
        );
    });
}

#[test]
fn nonlocal_break_and_continue_from_inline_lambda_target_enclosing_loop() {
    let src = "\
fun inlineRun(b: () -> Unit) {}
fun after() {}
fun f(c: Boolean) { while (c) { inlineRun { if (c) break; continue } }; after() }";
    with_kotlin_skeleton(src, "f", |bwsm, sk| {
        let loop_expr = find_loop(bwsm);
        let lam = lambda_of_call(bwsm, "inlineRun");
        let after = find_call(bwsm, "after");
        let (brk, cont) = find_break_and_continue_in(bwsm, lam);

        let infer = infer_with_extras(InferenceExtras {
            lambda_invocations: SparseMap::from_entries(vec![(
                lam,
                Some(InvocationKind::ExactlyOnce),
            )]),
            lambda_outcomes: SparseMap::from_entries(vec![(lam, false)]),
            nonlocal_loop_jumps: SparseMap::from_entries(vec![(
                lam,
                make_loop_jumps(brk, cont, loop_expr),
            )]),
            ..InferenceExtras::default()
        });
        let g = build_kt(bwsm, sk, &infer);

        let nested_g = &g.nested[0].graph;
        assert!(nested_g.nonlocal_exits.iter().any(|&(e, _)| e == brk));
        assert!(nested_g.nonlocal_exits.iter().any(|&(e, _)| e == cont));
        assert_loop_nested_exits(&g, brk, cont, after);
    });
}

#[test]
fn nonlocal_break_and_continue_forward_across_two_nested_inline_lambdas() {
    let src = "\
fun outerRun(b: () -> Unit) {}
fun innerRun(b: () -> Unit) {}
fun after() {}
fun f(c: Boolean) { while (c) { outerRun { innerRun { if (c) break; continue } } }; after() }";
    with_kotlin_skeleton(src, "f", |bwsm, sk| {
        let loop_expr = find_loop(bwsm);
        let (outer_lam, inner_lam) = (
            lambda_of_call(bwsm, "outerRun"),
            lambda_of_call(bwsm, "innerRun"),
        );
        let after = find_call(bwsm, "after");
        let (brk, cont) = find_break_and_continue_in(bwsm, inner_lam);

        let infer = infer_with_extras(InferenceExtras {
            lambda_invocations: SparseMap::from_entries(vec![
                (outer_lam, Some(InvocationKind::ExactlyOnce)),
                (inner_lam, Some(InvocationKind::ExactlyOnce)),
            ]),
            lambda_outcomes: SparseMap::from_entries(vec![(outer_lam, false), (inner_lam, false)]),
            nonlocal_loop_jumps: SparseMap::from_entries(vec![
                (outer_lam, make_loop_jumps(brk, cont, loop_expr)),
                (inner_lam, make_loop_jumps(brk, cont, loop_expr)),
            ]),
            ..InferenceExtras::default()
        });
        let g = build_kt(bwsm, sk, &infer);

        let outer_g = &g.nested[0].graph;
        let inner_g = &outer_g.nested[0].graph;
        assert!(inner_g.nonlocal_exits.iter().any(|&(e, _)| e == brk));
        assert!(inner_g.nonlocal_exits.iter().any(|&(e, _)| e == cont));

        for (kind, jump_id) in [("break", brk), ("continue", cont)] {
            let outer_arm = find_block_with_op(outer_g, |op| *op == CfgOp::NestedExit(0, jump_id))
                .unwrap_or_else(|| panic!("outer lambda must forward {kind}"));
            assert_eq!(
                outer_g.blocks[outer_arm].terminator,
                Terminator::Goto(outer_g.exit)
            );
            assert!(
                outer_g
                    .nonlocal_exits
                    .iter()
                    .any(|&(e, blk)| e == jump_id && blk == outer_arm),
                "{kind}"
            );
        }
        assert_loop_nested_exits(&g, brk, cont, after);
    });
}

#[test]
fn deeply_nested_hir_above_max_depth_lowers_on_default_thread_stack() {
    /// Exceed `MAX_DEPTH` to confirm iterative CFG lowering stays stack-safe.
    const DEEP_NESTING: usize = MAX_DEPTH as usize + 200;
    /// Standard default 2 MiB thread stack size.
    const DEFAULT_THREAD_STACK_BYTES: usize = 2 * 1024 * 1024;

    let handle = std::thread::Builder::new()
        .name("cfg-deep-hir".to_string())
        .stack_size(DEFAULT_THREAD_STACK_BYTES)
        .spawn(|| {
            let mut body = Body::default();
            let mut cur = body.exprs.alloc(Expr::Literal(Literal {
                kind: LiteralKind::Int(1),
            }));
            for i in 0..DEEP_NESTING {
                cur = if i % 2 == 0 {
                    body.exprs.alloc(Expr::UnaryOp {
                        expr: cur,
                        op: UnaryOp::Neg,
                    })
                } else {
                    body.exprs.alloc(Expr::Block {
                        stmts: Box::new([]),
                        tail: Some(cur),
                        label: None,
                    })
                };
            }
            body.body_expr = Some(cur);
            let g = cfg(
                &body,
                &BodyScopes::empty(),
                &BodyConstants::default(),
                &SwitchCoverage::default(),
            );
            assert_eq!(g.expr_block_map.len(), DEEP_NESTING + 1);
            assert!(g.completes_normally());
            assert_eq!(g.rpo().len(), g.blocks.len());
        })
        .expect("spawning default-stack worker thread must succeed");

    handle
        .join()
        .expect("deeply nested HIR lowering must not overflow a 2 MiB stack");
}
