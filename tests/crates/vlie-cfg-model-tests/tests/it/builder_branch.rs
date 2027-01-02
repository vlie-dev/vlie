// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie-cfg-model`'s branching, loops, null-branch,
//! assertions, and switch/`when` lowering (`src/builder/branch.rs`).

use rustc_hash::FxHashSet;
use vlie_cfg_model::builder::{KotlinInputs, cfg_with_flow, kotlin_cfg};
use vlie_cfg_model::cfg::{BasicBlockId, Cfg, CfgOp, SwitchCoverage, Terminator};
use vlie_cfg_model::{
    definite_assignment, final_write_violations, never_run_exprs, reachable_blocks,
    unreachable_code,
};
use vlie_hir_queries::flow::{FlowSkeleton, WhenCoverage};
use vlie_hir_queries::{
    BodyWithSourceMap, Expr, ExprId, ExprTypeMap, InferenceExtras, InferenceResult, Literal,
    LiteralKind, SparseMap, SparseSet, Stmt, TypedFlow, file_functions, function_body,
};
use vlie_item_tree::queries::item_tree;
use vlie_name_resolution::constant::{BodyConstants, body_constants};
use vlie_salsa::TestDb;

use crate::support::{
    binding_named, java_cfg, java_cfg_with, kotlin_cfg_default, kotlin_cfg_with, with_java,
    with_java_skeleton, with_kotlin_skeleton,
};

fn all_ops<'db>(graph: &Cfg<'db>) -> Vec<CfgOp<'db>> {
    graph
        .blocks
        .iter()
        .flat_map(|(_, b)| b.ops.iter().copied())
        .collect()
}

fn has_vacuous(graph: &Cfg<'_>) -> bool {
    graph
        .blocks
        .iter()
        .any(|(_, b)| b.ops.contains(&CfgOp::Vacuous))
}

fn count_branches(graph: &Cfg<'_>) -> usize {
    graph
        .blocks
        .iter()
        .filter(|(_, b)| matches!(b.terminator, Terminator::Branch { .. }))
        .count()
}

fn find_expr<'db>(bwsm: &BodyWithSourceMap<'db>, pred: impl Fn(&Expr<'db>) -> bool) -> ExprId<'db> {
    bwsm.body
        .exprs
        .iter()
        .find_map(|(id, e)| pred(e).then_some(id))
        .expect("expected matching expression in body")
}

fn block_of_declare<'db>(
    graph: &Cfg<'db>,
    bwsm: &BodyWithSourceMap<'db>,
    name: &str,
) -> BasicBlockId<'db> {
    let binding = binding_named(bwsm, name);
    graph
        .blocks
        .iter()
        .find_map(|(id, b)| {
            b.ops
                .iter()
                .any(|op| matches!(op, CfgOp::Declare(v) if *v == binding))
                .then_some(id)
        })
        .unwrap_or_else(|| panic!("no Declare op found for binding `{name}`"))
}

fn assert_single_da_error(graph: &Cfg<'_>, bwsm: &BodyWithSourceMap<'_>, name: &str) {
    let da = definite_assignment(graph);
    assert_eq!(da.errors.len(), 1, "expected 1 DA error for `{name}`");
    assert_eq!(da.errors[0].binding, binding_named(bwsm, name));
}

fn ret_reachable(graph: &Cfg<'_>, bwsm: &BodyWithSourceMap<'_>) -> bool {
    let ret = find_expr(bwsm, |e| matches!(e, Expr::Return { .. }));
    reachable_blocks(graph).contains(&graph.expr_block_map[&ret])
}

fn kotlin_null_only_cfg<'db>(
    bwsm: &BodyWithSourceMap<'db>,
    skeleton: &FlowSkeleton<'db>,
    tested: ExprId<'db>,
) -> Cfg<'db> {
    let extras = InferenceExtras {
        null_only_elvis_operands: SparseSet::from_keys(vec![tested]),
        ..InferenceExtras::default()
    };
    let infer = InferenceResult::new(
        ExprTypeMap::empty(),
        SparseMap::empty(),
        SparseMap::empty(),
        SparseMap::empty(),
        SparseMap::empty(),
        Vec::new(),
        extras,
    );
    kotlin_cfg(
        bwsm,
        &|_, _| true,
        TypedFlow::new(skeleton, &infer),
        &KotlinInputs::default(),
    )
}

fn with_java_constants<R>(
    src: &str,
    name: &str,
    f: impl for<'db> FnOnce(&BodyWithSourceMap<'db>, &BodyConstants<'db>) -> R,
) -> R {
    let (mut db, sf) = TestDb::single_java(src);
    db.seal_workspace();
    let tree = item_tree(db.db(), sf);
    let func = file_functions(db.db(), sf)
        .into_iter()
        .find(|&f| {
            f.function_item(db.db(), tree)
                .is_some_and(|item| item.name.as_str() == name)
        })
        .unwrap_or_else(|| panic!("Java function `{name}` not found"));
    f(
        &function_body(db.db(), func),
        &body_constants(db.db(), func),
    )
}

#[test]
fn if_and_if_else_build_branch_and_merge_assignments() {
    let partial = "class C { int f(boolean c) { int x; if (c) { x = 1; } return x; } }";
    with_java(partial, "f", |bwsm| {
        let graph = java_cfg(bwsm);
        assert_eq!(count_branches(&graph), 1);
        assert_single_da_error(&graph, bwsm, "x");
    });

    let complete =
        "class C { int g(boolean c) { int x; if (c) { x = 1; } else { x = 2; } return x; } }";
    with_java(complete, "g", |bwsm| {
        let graph = java_cfg(bwsm);
        assert!(definite_assignment(&graph).errors.is_empty());
        assert!(unreachable_code(&graph).blocks.is_empty());
    });
}

#[test]
fn if_else_with_both_branches_diverging_has_no_reachable_join() {
    let both_throw = concat!(
        "class C { void f(boolean c) { ",
        "if (c) { throw new RuntimeException(); } else { throw new RuntimeException(); } ",
        "int dead = 1; } }"
    );
    with_java(both_throw, "f", |bwsm| {
        let graph = java_cfg(bwsm);
        assert!(!reachable_blocks(&graph).contains(&block_of_declare(&graph, bwsm, "dead")));
        assert!(!graph.completes_normally());
        assert!(!graph.reaches_body_end());
    });

    let ret_and_throw = concat!(
        "class C { int g(boolean c) { ",
        "if (c) { return 1; } else { throw new RuntimeException(); } ",
        "int dead = 2; return dead; } }"
    );
    with_java(ret_and_throw, "g", |bwsm| {
        let graph = java_cfg(bwsm);
        assert!(!reachable_blocks(&graph).contains(&block_of_declare(&graph, bwsm, "dead")));
        assert!(graph.completes_normally());
        assert!(!graph.reaches_body_end());
    });
}

#[test]
fn constant_if_true_and_if_false_keep_both_branches_reachable_via_vacuous_edge() {
    let cases = [
        (
            "literal_true",
            "class C { int f() { int x; if (true) { x = 1; } else { int s = 2; } return x; } }",
            false,
        ),
        (
            "literal_false",
            "class C { int f() { int x; if (false) { int s = 2; } else { x = 1; } return x; } }",
            false,
        ),
        (
            "constant_var_false",
            concat!(
                "class C { int f() { final boolean FLAG = false; int x; ",
                "if (FLAG) { int s = 2; } else { x = 1; } return x; } }"
            ),
            true,
        ),
    ];
    for (case, src, use_constants) in cases {
        with_java_constants(src, "f", |bwsm, constants| {
            let graph = if use_constants {
                java_cfg_with(bwsm, constants, &SwitchCoverage::default())
            } else {
                java_cfg(bwsm)
            };
            assert!(
                reachable_blocks(&graph).contains(&block_of_declare(&graph, bwsm, "s")),
                "case `{case}` keeps untaken constant-if branch reachable (REQ-2702)"
            );
            assert!(has_vacuous(&graph), "case `{case}` emits CfgOp::Vacuous");
            assert!(
                definite_assignment(&graph).errors.is_empty(),
                "case `{case}` vacuous DA"
            );
            let skipped = bwsm
                .body
                .stmts
                .iter()
                .find_map(|(_, stmt)| match stmt {
                    Stmt::Let {
                        initializer: Some(i),
                        ..
                    } if matches!(
                        bwsm.body.exprs[*i],
                        Expr::Literal(Literal {
                            kind: LiteralKind::Int(2)
                        })
                    ) =>
                    {
                        Some(*i)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("case `{case}` missing skipped initializer"));
            assert!(
                never_run_exprs(&graph).contains(&skipped),
                "case `{case}` never_run_exprs"
            );
        });
    }
}

#[test]
fn short_circuit_and_or_preserve_true_and_false_assignment_paths() {
    let and_src = concat!(
        "class C { int f(boolean a) { int x; ",
        "if (a && (x = 1) > 0) { return x; } else { return x; } } }"
    );
    with_java(and_src, "f", |bwsm| {
        assert_single_da_error(&java_cfg(bwsm), bwsm, "x");
    });

    let or_src = concat!(
        "class C { int g(boolean a) { int x; ",
        "if (a || (x = 1) > 0) { return x; } else { return x; } } }"
    );
    with_java(or_src, "g", |bwsm| {
        assert_single_da_error(&java_cfg(bwsm), bwsm, "x");
    });

    let value_src = concat!(
        "class C { boolean h(boolean a, boolean b) { int x; ",
        "boolean r = a && (x = 1) > 0; return r && b; } }"
    );
    with_java(value_src, "h", |bwsm| {
        let graph = java_cfg(bwsm);
        assert!(unreachable_code(&graph).blocks.is_empty());
        assert!(definite_assignment(&graph).errors.is_empty());
    });
}

#[test]
fn negation_and_double_negation_flip_ports_and_fold_loop_tests() {
    let not_or =
        "class C { int f(boolean a) { int x; if (!(a || (x = 1) > 0)) { return x; } return 0; } }";
    with_java(not_or, "f", |bwsm| {
        assert!(definite_assignment(&java_cfg(bwsm)).errors.is_empty());
    });

    let double_not =
        "class C { int g(boolean a) { int x; if (!!(a && (x = 1) > 0)) { return x; } return 0; } }";
    with_java(double_not, "g", |bwsm| {
        assert!(definite_assignment(&java_cfg(bwsm)).errors.is_empty());
    });

    let not_false = "class C { int h() { while (!false) {} return 1; } }";
    with_java(not_false, "h", |bwsm| {
        assert!(!ret_reachable(&java_cfg(bwsm), bwsm));
    });

    let not_true = "class C { void k() { while (!true) { int dead = 1; } } }";
    with_java(not_true, "k", |bwsm| {
        let graph = java_cfg(bwsm);
        assert!(!reachable_blocks(&graph).contains(&block_of_declare(&graph, bwsm, "dead")));
    });

    let partial_const = "class C { int m(boolean c) { while (c || true) {} return 1; } }";
    with_java(partial_const, "m", |bwsm| {
        assert!(ret_reachable(&java_cfg(bwsm), bwsm));
    });
}

#[test]
fn ternary_in_condition_position_preserves_separate_true_and_false_paths() {
    let true_path = concat!(
        "class C { int f(boolean c, boolean p, boolean q) { int x; ",
        "if (c ? (p && (x = 1) > 0) : (q && (x = 2) > 0)) { return x; } return 0; } }"
    );
    with_java(true_path, "f", |bwsm| {
        assert!(
            definite_assignment(&java_cfg(bwsm)).errors.is_empty(),
            "JLS 16.1.5: both ternary arms assign `x` on true path"
        );
    });

    let false_path = concat!(
        "class C { int g(boolean c, boolean p, boolean q) { int x; ",
        "if (c ? (p || (x = 1) > 0) : (q || (x = 2) > 0)) { return 0; } else { return x; } } }"
    );
    with_java(false_path, "g", |bwsm| {
        assert!(
            definite_assignment(&java_cfg(bwsm)).errors.is_empty(),
            "JLS 16.1.5: both ternary arms assign `x` on false path"
        );
    });
}

#[test]
fn kotlin_block_with_tail_expression_in_condition_position_forwards_outcomes() {
    let src = concat!(
        "fun f(c: Boolean, a: Boolean, b: Boolean): Int { val x: Int; ",
        "if (if (c) { val s = 1; if (a) { x = 1; true } else { false } } ",
        "else { x = 2; b }) { return x } else { return x } }"
    );
    with_kotlin_skeleton(src, "f", |bwsm, skeleton| {
        assert_single_da_error(&kotlin_cfg_default(bwsm, skeleton), bwsm, "x");
    });
}

#[test]
fn while_do_while_and_for_loops_wire_condition_step_continue_and_break() {
    let while_src = "class C { int f(boolean c) { int x; while (c) { x = 1; } return x; } }";
    with_java(while_src, "f", |bwsm| {
        assert_eq!(definite_assignment(&java_cfg(bwsm)).errors.len(), 1);
    });

    let do_while_src = concat!(
        "class C { int g(boolean c) { int x; ",
        "do { x = 1; if (c) continue; } while (x > 0 && c); return x; } }"
    );
    with_java(do_while_src, "g", |bwsm| {
        assert!(definite_assignment(&java_cfg(bwsm)).errors.is_empty());
    });

    let for_src = concat!(
        "class C { int h(int n, boolean c, boolean d) { int before; int after; ",
        "for (int i = 0; i < n; i = i + before + after) { ",
        "before = 1; if (c) continue; if (d) break; after = 2; } return n; } }"
    );
    with_java(for_src, "h", |bwsm| {
        let da = definite_assignment(&java_cfg(bwsm));
        assert!(
            !da.errors
                .iter()
                .any(|e| e.binding == binding_named(bwsm, "before"))
        );
        assert!(
            da.errors
                .iter()
                .any(|e| e.binding == binding_named(bwsm, "after"))
        );
    });
}

#[test]
fn java_enhanced_for_each_declares_and_writes_loop_variable_without_declared_with_value() {
    let src = concat!(
        "class C { int sum(int[] items) { int total = 0; ",
        "for (int item : items) { total = total + item; } return total; } }"
    );
    with_java(src, "sum", |bwsm| {
        let graph = java_cfg(bwsm);
        let item_b = binding_named(bwsm, "item");
        let ops = all_ops(&graph);
        assert!(ops.contains(&CfgOp::Declare(item_b)));
        assert!(
            ops.iter()
                .any(|op| matches!(op, CfgOp::Write(b, _) if *b == item_b))
        );
        assert!(!graph.declared_with_value.contains(&item_b));
        assert!(definite_assignment(&graph).errors.is_empty());
    });
}

#[test]
fn java_constant_loops_fold_without_dead_successors() {
    let cases = [
        (
            "while_true_infinite",
            "class C { int f() { while (true) {} return 1; } }",
            false,
            false,
        ),
        (
            "while_true_with_break",
            "class C { int f(boolean c) { while (true) { if (c) break; } return 1; } }",
            true,
            true,
        ),
        (
            "while_false_skips_body",
            "class C { int f() { while (false) { int dead = 1; } return 1; } }",
            true,
            true,
        ),
    ];
    for (case, src, expected_ret, completes) in cases {
        with_java(src, "f", |bwsm| {
            let graph = java_cfg(bwsm);
            assert_eq!(
                ret_reachable(&graph, bwsm),
                expected_ret,
                "case `{case}` (REQ-2701)"
            );
            assert_eq!(
                graph.completes_normally(),
                completes,
                "case `{case}` completion"
            );
            assert!(
                graph.dead_predecessors.is_empty(),
                "case `{case}` no dead_successor"
            );
        });
    }

    let do_while_false =
        "class C { int f() { final int x; do { x = 1; } while (false); return x; } }";
    with_java(do_while_false, "f", |bwsm| {
        let graph = java_cfg(bwsm);
        let x_b = binding_named(bwsm, "x");
        assert!(definite_assignment(&graph).errors.is_empty());
        assert!(final_write_violations(&graph, |b| b == x_b).is_empty());
        assert!(graph.dead_predecessors.is_empty());
    });
}

#[test]
fn kotlin_constant_loops_fold_with_dead_successor_edges() {
    let cases = [
        (
            "kotlin_while_true",
            "fun f(): Int { while (true) {}; return 1 }",
            false,
        ),
        (
            "kotlin_while_false",
            "fun f(): Int { while (false) { val d = 1 }; return 1 }",
            true,
        ),
        (
            "kotlin_do_while_false",
            "fun f(): Int { var x = 0; do { x = 1 } while (false); return x }",
            true,
        ),
    ];
    for (case, src, expected_ret) in cases {
        with_kotlin_skeleton(src, "f", |bwsm, skeleton| {
            let graph = kotlin_cfg_default(bwsm, skeleton);
            assert_eq!(
                ret_reachable(&graph, bwsm),
                expected_ret,
                "case `{case}` reachability"
            );
            let folded_dead = graph.blocks.iter().any(|(_, b)| {
                matches!(b.terminator, Terminator::Goto(_)) && b.dead_successor.is_some()
            });
            assert!(
                folded_dead,
                "case `{case}` keeps dead_successor on folded Goto"
            );
        });
    }
}

#[test]
fn labeled_break_and_continue_target_outer_loop_and_labeled_blocks() {
    let nested = concat!(
        "class C { int f(boolean a, boolean b, boolean c, boolean d) { ",
        "outer: while (a) { while (b) { ",
        "if (c) break outer; if (d) continue outer; } } return 0; } }"
    );
    with_java(nested, "f", |bwsm| {
        let graph = java_cfg(bwsm);
        assert!(unreachable_code(&graph).blocks.is_empty());
        assert!(graph.completes_normally());
    });

    let escape = "class C { int g() { outer: { while (true) { break outer; } } return 1; } }";
    with_java(escape, "g", |bwsm| {
        assert!(
            ret_reachable(&java_cfg(bwsm), bwsm),
            "labeled break escapes (REQ-2703)"
        );
    });

    let block_da = concat!(
        "class C { int h(boolean c) { int x; ",
        "outer: { if (c) { x = 1; break outer; } x = 2; } return x; } }"
    );
    with_java(block_da, "h", |bwsm| {
        assert!(
            definite_assignment(&java_cfg(bwsm)).errors.is_empty(),
            "REQ-2704"
        );
    });

    let diverging = "class C { int k() { outer: { return 1; } int dead = 2; return dead; } }";
    with_java(diverging, "k", |bwsm| {
        let graph = java_cfg(bwsm);
        assert!(!reachable_blocks(&graph).contains(&block_of_declare(&graph, bwsm, "dead")));
    });
}

#[test]
fn kotlin_safe_call_and_chain_evaluate_each_receiver_once() {
    let cases = [
        (
            "single_prop_and_method",
            "fun f(a: Any?): Any? { val p = a?.prop; return a?.call(1) }",
            2,
            2,
        ),
        (
            "chained_calls",
            "fun f(a: Any?): Any? { return a?.f(1)?.p?.f(2) }",
            1,
            3,
        ),
    ];
    for (case, src, expected_reads, expected_branches) in cases {
        with_kotlin_skeleton(src, "f", |bwsm, skeleton| {
            let graph = kotlin_cfg_default(bwsm, skeleton);
            let a_b = binding_named(bwsm, "a");
            let reads = all_ops(&graph)
                .into_iter()
                .filter(|op| matches!(op, CfgOp::Read(b, _) if *b == a_b))
                .count();
            assert_eq!(reads, expected_reads, "case `{case}` receiver reads");
            assert_eq!(
                count_branches(&graph),
                expected_branches,
                "case `{case}` branches"
            );
        });
    }
}

#[test]
fn kotlin_elvis_splits_null_fallback_and_handles_diverging_fallback() {
    let normal = concat!(
        "fun f(a: String?, c: Boolean): Int { val x: Int; ",
        "val r = a ?: if (c) { x = 1; \"a\" } else { x = 2; \"b\" }; return x }"
    );
    with_kotlin_skeleton(normal, "f", |bwsm, skeleton| {
        let graph = kotlin_cfg_default(bwsm, skeleton);
        assert!(count_branches(&graph) >= 2);
        assert_single_da_error(&graph, bwsm, "x");
    });

    let diverging = "fun g(a: String?): String { val v = a ?: return \"empty\"; return v }";
    with_kotlin_skeleton(diverging, "g", |bwsm, skeleton| {
        let graph = kotlin_cfg_default(bwsm, skeleton);
        assert!(definite_assignment(&graph).errors.is_empty());
        assert!(graph.completes_normally());
    });
}

#[test]
fn kotlin_typed_dead_null_branch_emits_goto_and_dead_successor() {
    let elvis_src = concat!(
        "fun f(a: String?, c: Boolean): Int { val x: Int; ",
        "val r = a ?: if (c) { x = 1; \"a\" } else { x = 2; \"b\" }; return x }"
    );
    with_kotlin_skeleton(elvis_src, "f", |bwsm, skeleton| {
        let tested = bwsm
            .body
            .exprs
            .iter()
            .find_map(|(_, e)| match *e {
                Expr::Elvis { expr: lhs, .. } => Some(lhs),
                _ => None,
            })
            .expect("Elvis expression must exist");
        let graph = kotlin_null_only_cfg(bwsm, skeleton, tested);
        let split = graph.expr_block_map[&tested];
        assert!(matches!(
            graph.blocks[split].terminator,
            Terminator::Goto(_)
        ));
        assert!(graph.blocks[split].dead_successor.is_some());
        assert!(definite_assignment(&graph).errors.is_empty());
    });

    let safe_call_src = "fun g(a: Any?): Any? { return a?.call(1) }";
    with_kotlin_skeleton(safe_call_src, "g", |bwsm, skeleton| {
        let receiver = bwsm
            .body
            .exprs
            .iter()
            .find_map(|(_, e)| match *e {
                Expr::SafeCall { receiver, .. } => Some(receiver),
                _ => None,
            })
            .expect("SafeCall expression must exist");
        let graph = kotlin_null_only_cfg(bwsm, skeleton, receiver);
        let split = graph.expr_block_map[&receiver];
        assert!(matches!(
            graph.blocks[split].terminator,
            Terminator::Goto(_)
        ));
        let dead_run = graph.blocks[split]
            .dead_successor
            .expect("dead safe-call selector must be dead_successor");
        assert!(!reachable_blocks(&graph).contains(&dead_run));
    });
}

#[test]
fn java_assert_wires_disabled_bypass_and_lazy_message_throw() {
    let no_msg = "class C { int f() { int x; assert (x = 1) > 0; return x; } }";
    with_java(no_msg, "f", |bwsm| {
        let graph = java_cfg(bwsm);
        assert!(graph.blocks.iter().any(|(_, b)| matches!(
            &b.terminator,
            Terminator::Switch { arms, default: Some(_), .. } if arms.len() == 1
        )));
        assert!(graph.blocks.iter().any(
            |(_, b)| matches!(b.terminator, Terminator::Throw { target } if target == graph.exit)
        ));
        assert_eq!(definite_assignment(&graph).errors.len(), 1);
    });

    let with_msg = concat!(
        "class C { int g() { int x; ",
        "try { assert (x = 1) > 0 : x; } catch (AssertionError e) { return 0; } ",
        "return x; } }"
    );
    with_java(with_msg, "g", |bwsm| {
        let graph = java_cfg(bwsm);
        assert_single_da_error(&graph, bwsm, "x");
        assert!(graph.blocks.iter().any(
            |(_, b)| matches!(b.terminator, Terminator::Throw { target } if target != graph.exit)
        ));
    });
}

#[test]
fn java_switch_statement_handles_fallthrough_break_default_and_miss_edge() {
    let fallthrough = concat!(
        "class C { int f(int n) { int x; int y; switch (n) { ",
        "case 1: x = 1; case 2: y = x; break; default: x = 2; y = 3; break; ",
        "} return y; } }"
    );
    with_java(fallthrough, "f", |bwsm| {
        let graph = java_cfg(bwsm);
        let dispatch = graph
            .blocks
            .iter()
            .find_map(|(_, b)| match &b.terminator {
                Terminator::Switch { arms, default, .. } => Some((arms.len(), *default)),
                _ => None,
            })
            .expect("switch terminator must exist");
        assert_eq!(dispatch, (3, None));
        let da = definite_assignment(&graph);
        assert!(
            da.errors
                .iter()
                .any(|e| e.binding == binding_named(bwsm, "x"))
        );
        assert!(
            !da.errors
                .iter()
                .any(|e| e.binding == binding_named(bwsm, "y"))
        );
    });

    let miss = "class C { void g(int n) { switch (n) { case 1: break; case 2: break; } } }";
    with_java(miss, "g", |bwsm| {
        let graph = java_cfg(bwsm);
        assert!(graph.blocks.iter().any(|(_, b)| matches!(
            b.terminator,
            Terminator::Switch {
                default: Some(_),
                ..
            }
        )));
    });
}

#[test]
fn java_switch_expression_records_arm_blocks_yield_and_no_result() {
    let mixed = concat!(
        "class C { int f(int n) { return switch (n) { ",
        "case 1 -> 10; case 2 -> { yield 20; } default -> { int a = 30; } }; } }"
    );
    with_java(mixed, "f", |bwsm| {
        let sw = find_expr(bwsm, |e| matches!(e, Expr::Match { .. }));
        let graph = java_cfg(bwsm);
        assert!(graph.switch_no_result.is_empty());
        assert_eq!(graph.switch_arm_blocks.len(), 2);
        assert!(
            graph
                .switch_arm_blocks
                .iter()
                .all(|&(owner, _)| owner == sw)
        );
    });

    let no_result = concat!(
        "class C { int g(int n) { return switch (n) { ",
        "case 1 -> throw new RuntimeException(); ",
        "default -> { throw new RuntimeException(); } }; } }"
    );
    with_java(no_result, "g", |bwsm| {
        let sw = find_expr(bwsm, |e| matches!(e, Expr::Match { .. }));
        assert_eq!(java_cfg(bwsm).switch_no_result.as_ref(), &[sw]);
    });

    let uncovered = concat!(
        "class C { int h(int n) { int x; int r = switch (n) { ",
        "case 1: x = 1; yield 10; case 2: int u = 0; }; return x; } }"
    );
    with_java_skeleton(uncovered, "h", |bwsm, skeleton| {
        let sw = find_expr(bwsm, |e| matches!(e, Expr::Match { .. }));
        let infer = InferenceResult::empty().with_match_flow(Vec::new(), vec![sw]);
        let switches = SwitchCoverage {
            expected_exhaustive: FxHashSet::from_iter([sw]),
            uncovered_groups: FxHashSet::from_iter([sw]),
        };
        let graph = cfg_with_flow(
            &bwsm.body,
            &bwsm.scopes,
            &BodyConstants::default(),
            &switches,
            TypedFlow::new(skeleton, &infer),
        );
        assert!(has_vacuous(&graph));
        assert!(definite_assignment(&graph).errors.is_empty());
    });
}

#[test]
fn java_switch_guarded_pattern_declares_binding_before_guard_and_folds_constant_guards() {
    let guarded = concat!(
        "class C { int f(Object o) { return switch (o) { ",
        "case String s when s.length() > 0 -> s.length(); default -> 0; }; } }"
    );
    with_java(guarded, "f", |bwsm| {
        let graph = java_cfg(bwsm);
        let s_b = binding_named(bwsm, "s");
        let ops = all_ops(&graph);
        assert!(ops.contains(&CfgOp::Declare(s_b)));
        assert!(
            ops.iter()
                .any(|op| matches!(op, CfgOp::Write(b, _) if *b == s_b))
        );
        assert!(definite_assignment(&graph).errors.is_empty());
    });

    let false_guard = concat!(
        "class C { int g(Object o) { return switch (o) { ",
        "case String s when false -> { int dead = 1; yield dead; } default -> 0; }; } }"
    );
    with_java(false_guard, "g", |bwsm| {
        let graph = java_cfg(bwsm);
        assert!(!reachable_blocks(&graph).contains(&block_of_declare(&graph, bwsm, "dead")));
    });
}

#[test]
fn kotlin_when_tests_comma_alternatives_sequentially_and_subjectless_booleans() {
    let comma = "fun f(n: Int): Int { return when (n) { 1, 2, 3 -> 10; else -> 20 } }";
    with_kotlin_skeleton(comma, "f", |bwsm, skeleton| {
        let graph = kotlin_cfg_default(bwsm, skeleton);
        // Follow the sequential test chain from the entry Goto through each
        // alternative's default fallback until the irrefutable `else` arm.
        let Terminator::Goto(mut cur) = graph.blocks[graph.entry].terminator else {
            panic!("entry should jump to the first when test");
        };
        let mut chain = Vec::new();
        loop {
            match &graph.blocks[cur].terminator {
                Terminator::Switch { arms, default, .. } => {
                    assert_eq!(arms.len(), 1, "each sequential when test has one arm");
                    chain.push((cur, arms[0].1, *default));
                    match default {
                        Some(next) => cur = *next,
                        None => break,
                    }
                }
                other => panic!("expected sequential Switch at {cur:?}, got {other:?}"),
            }
        }
        assert_eq!(chain.len(), 4, "three comma alternatives plus else arm");
        assert!(chain[..3].iter().all(|&(_, _, d)| d.is_some()));
        // All three comma alternatives jump to the same arm body block.
        assert_eq!(chain[0].1, chain[1].1);
        assert_eq!(chain[1].1, chain[2].1);
        assert_ne!(chain[2].1, chain[3].1);
        assert_eq!(chain[3].2, None);
    });

    let subjectless = concat!(
        "fun g(a: Boolean, b: Boolean): Int { val x: Int; ",
        "when { a && b -> { x = 1 }; else -> { x = 2 } }; return x }"
    );
    with_kotlin_skeleton(subjectless, "g", |bwsm, skeleton| {
        let graph = kotlin_cfg_default(bwsm, skeleton);
        assert!(count_branches(&graph) >= 2);
        assert!(definite_assignment(&graph).errors.is_empty());
    });
}

#[test]
fn kotlin_when_handles_guarded_irrefutable_arm_constant_guard_and_exhaustive_empty_when() {
    let guarded_else =
        "fun f(x: Int, flag: Boolean): Int { val r = when (x) { else if flag -> 1 }; return 0 }";
    with_kotlin_skeleton(guarded_else, "f", |bwsm, skeleton| {
        let graph = kotlin_cfg_default(bwsm, skeleton);
        let irrefutable_dead = graph.blocks.iter().any(|(_, b)| {
            matches!(b.terminator, Terminator::Switch { default: None, .. })
                && b.dead_successor.is_some()
        });
        assert!(irrefutable_dead);
    });

    let constant_guard =
        "fun k(x: Int) { when (x) { 1 if false -> { val kept = 1 }; else -> {} } }";
    with_kotlin_skeleton(constant_guard, "k", |bwsm, skeleton| {
        let graph = kotlin_cfg_default(bwsm, skeleton);
        assert!(reachable_blocks(&graph).contains(&block_of_declare(&graph, bwsm, "kept")));
        assert!(has_vacuous(&graph));
    });

    let misplaced_else = "fun g(x: Int): Int { return when (x) { else -> 1; 2 -> 2 } }";
    with_kotlin_skeleton(misplaced_else, "g", |bwsm, skeleton| {
        let graph = kotlin_cfg_default(bwsm, skeleton);
        let arm_switches = graph
            .blocks
            .iter()
            .filter(|(_, b)| matches!(b.terminator, Terminator::Switch { .. }))
            .count();
        assert_eq!(arm_switches, 2);
    });

    let empty_when = "fun h(x: Nothing) { when (x) {} }";
    with_kotlin_skeleton(empty_when, "h", |bwsm, skeleton| {
        let when_expr = find_expr(bwsm, |e| matches!(e, Expr::Match { .. }));
        assert!(kotlin_cfg_default(bwsm, skeleton).completes_normally());
        let infer = InferenceResult::empty()
            .with_match_flow(vec![(when_expr, WhenCoverage::Exhaustive)], Vec::new());
        let exhaustive =
            kotlin_cfg_with(bwsm, skeleton, &infer, &KotlinInputs::default(), &|_, _| {
                true
            });
        assert!(!exhaustive.completes_normally());
        assert!(exhaustive.blocks.iter().any(|(_, b)| {
            matches!(&b.terminator, Terminator::Switch { arms, default: None, .. }
                if arms.is_empty())
        }));
    });
}
