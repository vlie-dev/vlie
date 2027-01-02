// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for exception handling, `finally` routing, try-with-resources,
//! jump continuations, and malformed jumps in `vlie-cfg-model`'s builder.

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_cfg_model::builder::cfg;
use vlie_cfg_model::{
    BasicBlockId, Cfg, CfgOp, SwitchCoverage, Terminator, reachable_blocks, unreachable_blocks,
    unreachable_code,
};
use vlie_hir_queries::{
    Binding, Body, BodyScopes, BodyWithSourceMap, CatchClause, Expr, ExprId, Literal, LiteralKind,
    Stmt, TypeRef,
};
use vlie_name_resolution::constant::BodyConstants;

use crate::support::{
    binding_named, java_cfg, kotlin_cfg_default, with_java, with_kotlin_skeleton,
};

fn find_call<'db>(bwsm: &BodyWithSourceMap<'db>, name: &str) -> ExprId<'db> {
    find_expr(
        bwsm,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name == name),
        name,
    )
}

fn find_expr<'db>(
    bwsm: &BodyWithSourceMap<'db>,
    pred: impl Fn(&Expr<'db>) -> bool,
    label: &str,
) -> ExprId<'db> {
    bwsm.body
        .exprs
        .iter()
        .find_map(|(id, e)| pred(e).then_some(id))
        .unwrap_or_else(|| panic!("expression `{label}` not found"))
}

fn find_exprs<'db>(
    bwsm: &BodyWithSourceMap<'db>,
    pred: impl Fn(&Expr<'db>) -> bool,
) -> Vec<ExprId<'db>> {
    bwsm.body
        .exprs
        .iter()
        .filter_map(|(id, e)| pred(e).then_some(id))
        .collect()
}

fn all_expr_blocks<'db>(g: &Cfg<'db>, expr: ExprId<'db>) -> Vec<BasicBlockId<'db>> {
    let mut blocks = Vec::new();
    if let Some(&first) = g.expr_block_map.get(&expr) {
        blocks.push(first);
    }
    if let Some(copies) = g.expr_copy_blocks.get(&expr) {
        blocks.extend(copies.iter().copied());
    }
    blocks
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

fn follow_goto_chain<'db>(g: &Cfg<'db>, start: BasicBlockId<'db>) -> Vec<BasicBlockId<'db>> {
    let mut chain = Vec::new();
    let mut seen = FxHashSet::default();
    let mut cursor = start;
    while seen.insert(cursor) {
        chain.push(cursor);
        match g.blocks[cursor].terminator {
            Terminator::Goto(next) => cursor = next,
            _ => break,
        }
    }
    chain
}

fn block_evaluates<'db>(g: &Cfg<'db>, block: BasicBlockId<'db>, expr: ExprId<'db>) -> bool {
    g.blocks[block].ops.contains(&CfgOp::Expr(expr))
}

fn catch_dispatch_arms<'db>(g: &Cfg<'db>, dispatch: BasicBlockId<'db>) -> Vec<BasicBlockId<'db>> {
    let Terminator::Switch { arms, default, .. } = &g.blocks[dispatch].terminator else {
        panic!("expected Switch terminator at catch dispatch");
    };
    assert!(
        default.is_none(),
        "catch dispatch must not have a default arm"
    );
    arms.iter().map(|&(_, b)| b).collect()
}

#[test]
fn try_catch_entry_block_carries_pre_try_exception_edge_even_when_body_is_empty() {
    let src = "class C { void f() { try {} catch (Exception e) { int x = 1; } } }";
    with_java(src, "f", |bwsm| {
        let g = java_cfg(bwsm);
        let e = binding_named(bwsm, "e");
        let try_id = find_expr(bwsm, |expr| matches!(expr, Expr::Try { .. }), "try");
        let Expr::Try { body, catches, .. } = &bwsm.body.exprs[try_id] else {
            panic!("expected Expr::Try");
        };
        assert_eq!(catches.len(), 1);
        let catch_body = catches[0].body;

        let Terminator::Goto(try_entry) = g.blocks[g.entry].terminator else {
            panic!("expected entry to Goto try_entry");
        };
        assert!(
            g.blocks[try_entry].ops.is_empty(),
            "try_entry must be empty"
        );
        let dispatch = g.blocks[try_entry]
            .exception
            .expect("try_entry must carry pre-try exception edge to catch dispatch");
        let Terminator::Switch {
            scrutinee,
            arms,
            default,
        } = &g.blocks[dispatch].terminator
        else {
            panic!("catch dispatch must terminate with Switch");
        };
        assert_eq!(*scrutinee, *body);
        assert!(default.is_none());
        assert_eq!(arms.len(), 1);

        let catch_block = arms[0].1;
        assert!(
            g.blocks[catch_block]
                .ops
                .starts_with(&[CfgOp::Declare(e), CfgOp::Write(e, catch_body)]),
            "catch entry must emit Declare + Write for catch parameter"
        );
        assert!(g.declared_with_value.contains(&e));
        assert_eq!(g.blocks[dispatch].exception, Some(g.exit));
    });
}

#[test]
fn multiple_catch_clauses_wire_dispatch_arms_and_declare_each_parameter_in_order() {
    let src = "\
class C {
    void work() {} void handleA() {} void handleB() {}
    void f() {
        try { work(); }
        catch (IllegalArgumentException a) { handleA(); }
        catch (RuntimeException b) { handleB(); }
    }
}";
    with_java(src, "f", |bwsm| {
        let g = java_cfg(bwsm);
        let (a, b) = (binding_named(bwsm, "a"), binding_named(bwsm, "b"));
        let (work, handle_a, handle_b) = (
            find_call(bwsm, "work"),
            find_call(bwsm, "handleA"),
            find_call(bwsm, "handleB"),
        );
        let dispatch = g.blocks[g.expr_block_map[&work]]
            .exception
            .expect("work() must route exceptions to catch dispatch");
        let arms = catch_dispatch_arms(&g, dispatch);
        assert_eq!(arms.len(), 2);
        let (arm_a, arm_b) = (arms[0], arms[1]);
        assert!(g.blocks[arm_a].ops.contains(&CfgOp::Declare(a)));
        assert!(g.blocks[arm_b].ops.contains(&CfgOp::Declare(b)));
        assert!(g.declared_with_value.contains(&a) && g.declared_with_value.contains(&b));
        assert!(normal_reachable_from(&g, arm_a).contains(&g.expr_block_map[&handle_a]));
        assert!(normal_reachable_from(&g, arm_b).contains(&g.expr_block_map[&handle_b]));
    });
}

#[test]
fn malformed_catch_clause_without_type_wires_identically() {
    let src = "\
class C {
    void work() {} void recover() {}
    void f() { try { work(); } catch (e) { recover(); } }
}";
    with_java(src, "f", |bwsm| {
        let g = java_cfg(bwsm);
        let try_id = find_expr(bwsm, |expr| matches!(expr, Expr::Try { .. }), "try");
        let Expr::Try { catches, .. } = &bwsm.body.exprs[try_id] else {
            panic!("expected Expr::Try");
        };
        assert_eq!(
            catches.len(),
            1,
            "malformed catch (e) still lowers a clause"
        );
        let clause = &catches[0];
        let (work, recover) = (find_call(bwsm, "work"), find_call(bwsm, "recover"));
        let dispatch = g.blocks[g.expr_block_map[&work]]
            .exception
            .expect("try body must wire exception edge to catch dispatch");
        let arms = catch_dispatch_arms(&g, dispatch);
        assert_eq!(arms.len(), 1);
        let expected = [
            CfgOp::Declare(clause.binding),
            CfgOp::Write(clause.binding, clause.body),
        ];
        assert!(g.blocks[arms[0]].ops.starts_with(&expected));
        assert!(g.declared_with_value.contains(&clause.binding));
        assert!(normal_reachable_from(&g, arms[0]).contains(&g.expr_block_map[&recover]));
    });

    // Synthetic malformed catch clauses with empty or Error types (REQ-8589).
    for (label, exception_types) in [
        ("empty_types", Box::new([]) as Box<[TypeRef]>),
        ("error_type", Box::new([TypeRef::Error]) as Box<[TypeRef]>),
    ] {
        let mut body = Body::default();
        let catch_b = body.bindings.alloc(Binding {
            name: SmolStr::new_inline("e"),
            is_mutable: true,
            annotations: Box::new([]),
        });
        let try_lit = body.exprs.alloc(Expr::Literal(Literal {
            kind: LiteralKind::Int(1),
        }));
        let catch_lit = body.exprs.alloc(Expr::Literal(Literal {
            kind: LiteralKind::Int(2),
        }));
        body.body_expr = Some(body.exprs.alloc(Expr::Try {
            body: try_lit,
            catches: Box::new([CatchClause {
                binding: catch_b,
                exception_types,
                body: catch_lit,
            }]),
            finally: None,
            resource: None,
        }));
        let g = cfg(
            &body,
            &BodyScopes::empty(),
            &BodyConstants::default(),
            &SwitchCoverage::default(),
        );
        let dispatch = g.blocks[g.expr_block_map[&try_lit]]
            .exception
            .unwrap_or_else(|| panic!("{label}: missing catch dispatch"));
        let arms = catch_dispatch_arms(&g, dispatch);
        assert_eq!(arms.len(), 1, "{label}");
        let expected = [CfgOp::Declare(catch_b), CfgOp::Write(catch_b, catch_lit)];
        assert!(g.blocks[arms[0]].ops.starts_with(&expected), "{label}");
        assert!(g.declared_with_value.contains(&catch_b), "{label}");
    }
}

#[test]
fn nested_try_catch_routes_inner_catch_throw_to_outer_handler() {
    let src = "\
class C {
    void inner() {} void outer() {}
    void f() {
        try {
            try { inner(); } catch (Exception e1) { throw e1; }
        } catch (Exception e2) { outer(); }
    }
}";
    with_java(src, "f", |bwsm| {
        let g = java_cfg(bwsm);
        let (inner, outer) = (find_call(bwsm, "inner"), find_call(bwsm, "outer"));
        let throw_expr = find_expr(bwsm, |e| matches!(e, Expr::Throw(_)), "throw");
        let inner_dispatch = g.blocks[g.expr_block_map[&inner]]
            .exception
            .expect("inner try must have catch dispatch");
        let outer_dispatch = g.blocks[inner_dispatch]
            .exception
            .expect("unhandled inner catch dispatch must reach outer dispatch");
        assert_ne!(outer_dispatch, g.exit);
        assert_eq!(
            g.blocks[g.expr_block_map[&throw_expr]].terminator,
            Terminator::Throw {
                target: outer_dispatch
            },
            "throw inside inner catch must target outer catch dispatch"
        );
        assert!(normal_reachable_from(&g, outer_dispatch).contains(&g.expr_block_map[&outer]));
    });
}

#[test]
fn try_finally_duplicates_normal_and_exceptional_copies_in_expr_copy_blocks() {
    let src = "\
class C {
    void work() {} void cleanup() {} void after() {}
    void f() { try { work(); } finally { cleanup(); } after(); }
}";
    with_java(src, "f", |bwsm| {
        let g = java_cfg(bwsm);
        let (work, cleanup, after) = (
            find_call(bwsm, "work"),
            find_call(bwsm, "cleanup"),
            find_call(bwsm, "after"),
        );
        let copies = all_expr_blocks(&g, cleanup);
        assert_eq!(copies.len(), 2, "must emit normal and exceptional copies");
        assert_ne!(copies[0], copies[1]);
        assert!(g.expr_copy_blocks.contains_key(&cleanup));

        let reachable = reachable_blocks(&g);
        assert!(copies.iter().all(|b| reachable.contains(b)));

        let exc_finally = g.blocks[g.expr_block_map[&work]]
            .exception
            .expect("work() must route exceptions to exceptional finally");
        let exc_chain = follow_goto_chain(&g, exc_finally);
        assert!(exc_chain.iter().any(|&b| block_evaluates(&g, b, cleanup)));
        let exc_end = *exc_chain.last().expect("non-empty chain");
        assert_eq!(
            g.blocks[exc_end].terminator,
            Terminator::Throw { target: g.exit }
        );

        let normal_copy = copies
            .into_iter()
            .find(|b| !exc_chain.contains(b))
            .expect("distinct normal finally copy");
        assert!(normal_reachable_from(&g, normal_copy).contains(&g.expr_block_map[&after]));
    });
}

#[test]
fn try_catch_finally_routes_catch_throw_to_exceptional_finally_before_outer_handler() {
    let src = "\
class C {
    void work() {} void cleanup() {} void outer() {}
    void f() {
        try {
            try { work(); } catch (Exception e1) { throw e1; } finally { cleanup(); }
        } catch (Exception e2) { outer(); }
    }
}";
    with_java(src, "f", |bwsm| {
        let g = java_cfg(bwsm);
        let (work, cleanup, outer) = (
            find_call(bwsm, "work"),
            find_call(bwsm, "cleanup"),
            find_call(bwsm, "outer"),
        );
        let throw_expr = find_expr(bwsm, |e| matches!(e, Expr::Throw(_)), "throw");
        let inner_dispatch = g.blocks[g.expr_block_map[&work]]
            .exception
            .expect("work() must route exceptions to inner catch dispatch");
        let exc_finally = g.blocks[inner_dispatch]
            .exception
            .expect("unhandled inner catch dispatch must route to inner finally");

        assert_eq!(
            g.blocks[g.expr_block_map[&throw_expr]].terminator,
            Terminator::Throw {
                target: exc_finally
            },
            "catch throw must target inner exceptional finally, not bypass to outer catch"
        );
        let exc_chain = follow_goto_chain(&g, exc_finally);
        assert!(exc_chain.iter().any(|&b| block_evaluates(&g, b, cleanup)));
        let exc_end = *exc_chain.last().expect("non-empty chain");
        let Terminator::Throw {
            target: outer_dispatch,
        } = g.blocks[exc_end].terminator
        else {
            panic!("inner exceptional finally must re-throw to outer handler");
        };
        assert_ne!(outer_dispatch, g.exit);
        assert!(normal_reachable_from(&g, outer_dispatch).contains(&g.expr_block_map[&outer]));
    });
}

#[test]
fn route_through_finally_runs_finally_before_return_break_continue_and_yield() {
    let cases = [
        (
            "return",
            "class C { void cleanup() {} int f() { try { return 1; } finally { cleanup(); } } }",
        ),
        (
            "break",
            "class C { void cleanup() {} void after() {} void f(boolean c) { \
             while (c) { try { break; } finally { cleanup(); } } after(); } }",
        ),
        (
            "continue",
            "class C { void cleanup() {} void f(boolean c) { \
             while (c) { try { continue; } finally { cleanup(); } } } }",
        ),
        (
            "yield",
            "class C { void cleanup() {} int f(int k) { int r = switch (k) { \
             case 1 -> { try { yield 10; } finally { cleanup(); } } default -> 0; }; \
             return r; } }",
        ),
    ];

    for (kind, src) in cases {
        with_java(src, "f", |bwsm| {
            let g = java_cfg(bwsm);
            let cleanup = find_call(bwsm, "cleanup");
            assert!(
                all_expr_blocks(&g, cleanup).len() >= 3,
                "{kind}: must emit routed, normal, and exceptional copies of cleanup()"
            );
            assert!(!unreachable_code(&g).exprs.contains(&cleanup), "{kind}");

            let jump_expr = if kind == "break" {
                let try_id = find_expr(bwsm, |e| matches!(e, Expr::Try { .. }), "try");
                let Expr::Try { body, .. } = &bwsm.body.exprs[try_id] else {
                    panic!("expected try");
                };
                let Expr::Block { stmts, .. } = &bwsm.body.exprs[*body] else {
                    panic!("expected try block");
                };
                let Stmt::Expr(brk) = bwsm.body.stmts[stmts[0]] else {
                    panic!("expected break stmt");
                };
                brk
            } else {
                find_expr(
                    bwsm,
                    |expr| {
                        matches!(
                            (kind, expr),
                            ("return", Expr::Return { .. })
                                | ("continue", Expr::Continue { .. })
                                | ("yield", Expr::Yield { .. })
                        )
                    },
                    kind,
                )
            };

            let chain = follow_goto_chain(&g, g.expr_block_map[&jump_expr]);
            assert!(
                chain.iter().any(|&b| block_evaluates(&g, b, cleanup)),
                "{kind}: abrupt exit route must execute cleanup()"
            );
            let end = *chain.last().expect("non-empty chain");
            match kind {
                "return" => {
                    assert_eq!(
                        g.blocks[end].terminator,
                        Terminator::Return { exit: g.exit }
                    );
                }
                "break" => {
                    assert!(chain.contains(&g.expr_block_map[&find_call(bwsm, "after")]));
                }
                "continue" => {
                    assert!(matches!(
                        g.blocks[end].terminator,
                        Terminator::Branch { .. }
                    ));
                }
                "yield" => {
                    let r = binding_named(bwsm, "r");
                    assert!(
                        chain
                            .iter()
                            .any(|&b| g.blocks[b].ops.contains(&CfgOp::Declare(r)))
                    );
                }
                _ => unreachable!(),
            }
        });
    }
}

#[test]
fn nested_try_finally_runs_finally_clauses_innermost_first_on_abrupt_exit() {
    let src = "\
class C {
    void inner() {} void outer() {}
    int f() { try { try { return 1; } finally { inner(); } } finally { outer(); } }
}";
    with_java(src, "f", |bwsm| {
        let g = java_cfg(bwsm);
        let (inner, outer) = (find_call(bwsm, "inner"), find_call(bwsm, "outer"));
        let ret = find_expr(bwsm, |e| matches!(e, Expr::Return { .. }), "return");
        let chain = follow_goto_chain(&g, g.expr_block_map[&ret]);
        let inner_pos = chain
            .iter()
            .position(|&b| block_evaluates(&g, b, inner))
            .expect("return route must execute inner()");
        let outer_pos = chain
            .iter()
            .position(|&b| block_evaluates(&g, b, outer))
            .expect("return route must execute outer()");
        assert!(
            inner_pos < outer_pos,
            "inner finally must run before outer finally"
        );
        let end = *chain.last().expect("non-empty chain");
        assert_eq!(
            g.blocks[end].terminator,
            Terminator::Return { exit: g.exit }
        );
    });
}

#[test]
fn route_through_finally_suspends_and_restores_inner_frames() {
    let src = "\
class C {
    void outerCatch() {} void innerCatch() {}
    void afterLoop() {} void afterLabel() {} void afterSwitch() {} void afterOuter() {}
    int f(boolean a, boolean b, int k) {
        try {
            outer: while (a) {
                try {
                    inner: while (b) { if (a) { break outer; } break inner; }
                    afterLoop();
                    innerLbl: { if (a) { break outer; } break innerLbl; }
                    afterLabel();
                    switch (k) {
                        case 1: if (a) { break outer; } break;
                        default: break;
                    }
                    afterSwitch();
                    int v = switch (k) {
                        case 1 -> { if (a) { break outer; } yield 7; }
                        default -> 0;
                    };
                    try { if (a) { break outer; } throw new RuntimeException(); }
                    catch (Exception e) { innerCatch(); }
                } finally {
                    if (b) { throw new RuntimeException(); }
                }
            }
            afterOuter();
        } catch (Exception e) { outerCatch(); }
        return 0;
    }
}";
    with_java(src, "f", |bwsm| {
        let g = java_cfg(bwsm);
        let reachable = reachable_blocks(&g);
        let outer_catch = find_call(bwsm, "outerCatch");
        let inner_catch = find_call(bwsm, "innerCatch");
        for name in [
            "outerCatch",
            "innerCatch",
            "afterLoop",
            "afterLabel",
            "afterSwitch",
            "afterOuter",
        ] {
            assert!(
                reachable.contains(&g.expr_block_map[&find_call(bwsm, name)]),
                "{name}() must stay reachable after frame suspend/restore"
            );
        }

        let throws = find_exprs(bwsm, |e| matches!(e, Expr::Throw(_)));
        assert_eq!(throws.len(), 2);
        let inner_catch_block = g.expr_block_map[&inner_catch];
        let outer_catch_block = g.expr_block_map[&outer_catch];
        let finally_throw = throws
            .iter()
            .copied()
            .find(|&id| g.expr_copy_blocks.contains_key(&id))
            .expect("finally throw must have copies");

        for block in all_expr_blocks(&g, finally_throw) {
            let Terminator::Throw { target } = g.blocks[block].terminator else {
                panic!("finally throw copy must terminate with Throw");
            };
            let reached = normal_reachable_from(&g, target);
            assert!(reached.contains(&outer_catch_block));
            assert!(
                !reached.contains(&inner_catch_block),
                "suspended inner catch must not intercept finally throw"
            );
        }

        let inner_throw = throws
            .into_iter()
            .find(|&id| id != finally_throw)
            .expect("inner try throw");
        let Terminator::Throw { target } = g.blocks[g.expr_block_map[&inner_throw]].terminator
        else {
            panic!("inner try throw must terminate with Throw");
        };
        assert!(normal_reachable_from(&g, target).contains(&inner_catch_block));
    });
}

#[test]
fn diverging_inner_finally_overrides_pending_exit_and_runs_outer_finally() {
    let src_return = "\
class C {
    void outerCleanup() {}
    int f(boolean b) {
        try { try { if (b) { return 1; } } finally { return 2; } }
        finally { outerCleanup(); }
    }
}";
    with_java(src_return, "f", |bwsm| {
        let g = java_cfg(bwsm);
        let outer_cleanup = find_call(bwsm, "outerCleanup");
        let returns = find_exprs(bwsm, |e| matches!(e, Expr::Return { .. }));
        assert_eq!(returns.len(), 2);
        let ret_two = returns
            .iter()
            .copied()
            .find(|&id| g.expr_copy_blocks.contains_key(&id))
            .expect("inner finally return must be copied");
        let ret_one = returns
            .into_iter()
            .find(|&id| id != ret_two)
            .expect("ret 1");

        let chain = follow_goto_chain(&g, g.expr_block_map[&ret_one]);
        assert!(chain.iter().any(|&b| block_evaluates(&g, b, outer_cleanup)));
        let end = *chain.last().expect("non-empty chain");
        assert_eq!(
            g.blocks[end].terminator,
            Terminator::Return { exit: g.exit }
        );
    });

    let src_throw = "\
class C {
    void outerCleanup() {} void afterLoop() {}
    void f(boolean b) {
        try {
            while (b) { try { break; } finally { throw new RuntimeException(); } }
            afterLoop();
        } finally { outerCleanup(); }
    }
}";
    with_java(src_throw, "f", |bwsm| {
        let g = java_cfg(bwsm);
        let outer_cleanup = find_call(bwsm, "outerCleanup");
        let after_loop = find_call(bwsm, "afterLoop");
        let throw_expr = find_expr(bwsm, |e| matches!(e, Expr::Throw(_)), "throw");
        for block in all_expr_blocks(&g, throw_expr) {
            let Terminator::Throw { target } = g.blocks[block].terminator else {
                panic!("inner finally throw must terminate with Throw");
            };
            let exc_chain = follow_goto_chain(&g, target);
            assert!(
                exc_chain
                    .iter()
                    .any(|&b| block_evaluates(&g, b, outer_cleanup))
            );
            assert!(!exc_chain.contains(&g.expr_block_map[&after_loop]));
        }
    });
}

#[test]
fn try_with_resources_re_raises_original_exception_when_close_throws() {
    let src = "\
class C {
    AutoCloseable open() { return null; }
    void work(AutoCloseable r) {} void handle(Exception e) {}
    void f() {
        try { try (AutoCloseable r = open()) { work(r); } }
        catch (Exception e) { handle(e); }
    }
}";
    with_java(src, "f", |bwsm| {
        let g = java_cfg(bwsm);
        let (work, handle) = (find_call(bwsm, "work"), find_call(bwsm, "handle"));
        let twr = find_expr(
            bwsm,
            |e| {
                matches!(
                    e,
                    Expr::Try {
                        resource: Some(_),
                        ..
                    }
                )
            },
            "twr",
        );
        let Expr::Try {
            finally: Some(close_expr),
            ..
        } = &bwsm.body.exprs[twr]
        else {
            panic!("try-with-resources must desugar to try with resource-closing finally");
        };
        let exc_close = g.blocks[g.expr_block_map[&work]]
            .exception
            .expect("work(r) must route exceptions to exceptional resource close");
        let raise = g.blocks[exc_close]
            .exception
            .expect("exceptional resource close must catch close exceptions into raise");
        assert!(all_expr_blocks(&g, *close_expr).contains(&exc_close));
        assert!(normal_reachable_from(&g, exc_close).contains(&raise));

        let Terminator::Throw {
            target: outer_dispatch,
        } = g.blocks[raise].terminator
        else {
            panic!("raise block must re-raise original exception with Throw");
        };
        assert_ne!(outer_dispatch, g.exit);
        assert!(normal_reachable_from(&g, outer_dispatch).contains(&g.expr_block_map[&handle]));
    });
}

#[test]
fn kotlin_jumps_emit_dead_successor_and_continue_lowering_dead_code() {
    let cases = [
        ("return", "fun after() {}\nfun f() { return; after() }"),
        (
            "throw",
            "fun after() {}\nfun f(e: RuntimeException) { throw e; after() }",
        ),
        (
            "break",
            "fun after() {}\nfun f(c: Boolean) { while (c) { break; after() } }",
        ),
        (
            "continue",
            "fun after() {}\nfun f(c: Boolean) { while (c) { continue; after() } }",
        ),
    ];
    for (kind, src) in cases {
        with_kotlin_skeleton(src, "f", |bwsm, skeleton| {
            let g = kotlin_cfg_default(bwsm, skeleton);
            let after_b = g.expr_block_map[&find_call(bwsm, "after")];
            assert!(unreachable_blocks(&g).contains(&after_b), "{kind}");
            let dead_preds = g.dead_predecessors(after_b);
            assert_eq!(dead_preds.len(), 1, "{kind}: expected one dead predecessor");
            let jb = dead_preds[0];
            assert_eq!(g.blocks[jb].dead_successor, Some(after_b), "{kind}");
            let term = &g.blocks[jb].terminator;
            let ok = match kind {
                "return" => matches!(term, Terminator::Return { .. }),
                "throw" => matches!(term, Terminator::Throw { .. }),
                "break" | "continue" => matches!(term, Terminator::Goto(_)),
                _ => unreachable!(),
            };
            assert!(ok, "{kind}: unexpected terminator {term:?}");
        });
    }
}

#[test]
fn java_jumps_emit_no_dead_successor_and_isolate_unreachable_code() {
    let cases = [
        (
            "return",
            "class C { void after() {} void f() { return; after(); } }",
        ),
        (
            "throw",
            "class C { void after() {} void f(RuntimeException e) { throw e; after(); } }",
        ),
        (
            "break",
            "class C { void after() {} void f(boolean c) { while (c) { break; after(); } } }",
        ),
        (
            "continue",
            "class C { void after() {} void f(boolean c) { while (c) { continue; after(); } } }",
        ),
    ];
    for (kind, src) in cases {
        with_java(src, "f", |bwsm| {
            let g = java_cfg(bwsm);
            assert!(g.dead_predecessors.is_empty(), "{kind}");
            assert!(
                g.blocks.iter().all(|(_, b)| b.dead_successor.is_none()),
                "{kind}"
            );
            let after_b = g.expr_block_map[&find_call(bwsm, "after")];
            assert!(unreachable_blocks(&g).contains(&after_b), "{kind}");
            assert!(g.predecessors(after_b).is_empty(), "{kind}");
        });
    }
}

#[test]
fn malformed_jumps_lower_to_unreachable_without_panicking() {
    let is_jump = |e: &Expr<'_>| matches!(e, Expr::Break { .. } | Expr::Continue { .. });
    for (label, src) in [
        ("java_break", "class C { void f() { break nonexistent; } }"),
        (
            "java_continue",
            "class C { void f() { continue nonexistent; } }",
        ),
    ] {
        with_java(src, "f", |bwsm| {
            let g = java_cfg(bwsm);
            let blk = g.expr_block_map[&find_expr(bwsm, is_jump, label)];
            assert_eq!(g.blocks[blk].terminator, Terminator::Unreachable, "{label}");
        });
    }
    for (label, src) in [
        ("kotlin_break", "fun f() { break@nonexistent }"),
        ("kotlin_continue", "fun f() { continue@nonexistent }"),
    ] {
        with_kotlin_skeleton(src, "f", |bwsm, skeleton| {
            let g = kotlin_cfg_default(bwsm, skeleton);
            let blk = g.expr_block_map[&find_expr(bwsm, is_jump, label)];
            assert_eq!(g.blocks[blk].terminator, Terminator::Unreachable, "{label}");
        });
    }
}
