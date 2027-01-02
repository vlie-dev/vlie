// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for CFG construction and dataflow analyses.

use std::sync::Arc;

use expect_test::{Expect, expect};
use vlie_cfg_queries::*;
use vlie_gold::hir::{collect_java_functions, collect_kotlin_functions};
use vlie_hir_queries::BodyWithSourceMap;
use vlie_salsa::TestDb;

/// Lower the first Java function whose label ends with `name` and run `f`.
fn with_java<R>(src: &str, name: &str, f: impl FnOnce(&BodyWithSourceMap<'_>) -> R) -> R {
    let (db, sf) = TestDb::single_java(src);
    let funcs = collect_java_functions(&db, sf);
    let (_, func) = funcs
        .iter()
        .find(|(l, _)| l.ends_with(name))
        .unwrap_or_else(|| {
            let labels: Vec<_> = funcs.iter().map(|(l, _)| l.as_str()).collect();
            panic!("function `{name}` not found in {labels:?}")
        });
    let body: Arc<BodyWithSourceMap<'_>> = vlie_hir_queries::function_body(db.db(), *func);
    f(&body)
}

fn with_kotlin<R>(src: &str, name: &str, f: impl FnOnce(&BodyWithSourceMap<'_>) -> R) -> R {
    let (db, sf) = TestDb::single_kotlin(src);
    let funcs = collect_kotlin_functions(&db, sf);
    let (_, func) = funcs
        .iter()
        .find(|(l, _)| l.ends_with(name))
        .unwrap_or_else(|| {
            let labels: Vec<_> = funcs.iter().map(|(l, _)| l.as_str()).collect();
            panic!("function `{name}` not found in {labels:?}")
        });
    let body: Arc<BodyWithSourceMap<'_>> = vlie_hir_queries::function_body(db.db(), *func);
    f(&body)
}

fn cfg_of<'db>(bwsm: &BodyWithSourceMap<'db>) -> Cfg<'db> {
    cfg(
        &bwsm.body,
        &bwsm.scopes,
        &Default::default(),
        &Default::default(),
    )
}

fn check_java_cfg(src: &str, name: &str, expect: Expect) {
    with_java(src, name, move |bwsm| {
        expect.assert_eq(&cfg_of(bwsm).display());
    });
}

// ── CFG structure (snapshots) ──────────────────────────────────────────────

#[test]
fn labeled_break_can_leave_a_do_while() {
    check_java_cfg(
        "class C { void f(boolean a, boolean b) { outer: { do { if (a) break outer; \
         continue; } while (b); } } }",
        ".f",
        expect![[r#"
            entry=bb0 exit=bb1 locals=2
            bb0:
                goto bb3
            bb1:
                unreachable
            bb2:
                goto bb1
            bb3:
                read v0
                branch -> bb6 | bb7
            bb4:
                read v1
                branch -> bb10 | bb9
            bb5:
                goto bb2
            bb6:
                goto bb2
            bb7:
                goto bb8
            bb8:
                goto bb4
            bb9:
                goto bb5
            bb10:
                goto bb11
            bb11:
                goto bb3
        "#]],
    );
}

#[test]
fn nested_catch_throws_to_the_enclosing_handler() {
    check_java_cfg(
        "class C { void f(RuntimeException e) { try { try { throw e; } \
         catch (IllegalStateException inner) { throw inner; } } \
         catch (RuntimeException outer) { outer.getMessage(); } } }",
        ".f",
        expect![[r#"
            entry=bb0 exit=bb1 locals=3
            bb0:
                goto bb4
            bb1:
                unreachable
            bb2:
                declare v2
                write v2
                read v2
                expr e9
                goto bb10
            bb3:
                switch -> bb2
                exc -> bb1
            bb4:
                goto bb5
                exc -> bb3
            bb5:
                goto bb8
                exc -> bb3
            bb6:
                declare v1
                write v1
                read v1
                throw -> bb3
                exc -> bb3
            bb7:
                switch -> bb6
                exc -> bb3
            bb8:
                goto bb9
                exc -> bb7
            bb9:
                read v0
                throw -> bb7
                exc -> bb7
            bb10:
                goto bb1
        "#]],
    );
}

#[test]
fn diverging_finally_overrides_a_return_and_runs_the_outer_finally() {
    check_java_cfg(
        "class C { int f(RuntimeException e) { try { try { return 1; } \
         finally { throw e; } } finally { e.getMessage(); } } }",
        ".f",
        expect![[r#"
            entry=bb0 exit=bb1 locals=1
            bb0:
                goto bb4
            bb1:
                unreachable
            bb2:
                read v0
                expr e9
                goto bb11
            bb3:
                read v0
                expr e9
                throw -> bb1
            bb4:
                goto bb5
                exc -> bb3
            bb5:
                goto bb8
                exc -> bb3
            bb6:
                read v0
                throw -> bb3
                exc -> bb3
            bb7:
                read v0
                throw -> bb3
                exc -> bb3
            bb8:
                goto bb9
                exc -> bb7
            bb9:
                expr e0
                goto bb10
                exc -> bb7
            bb10:
                read v0
                throw -> bb3
                exc -> bb3
            bb11:
                goto bb1
        "#]],
    );
}

#[test]
fn kotlin_when_tests_alternatives_in_order() {
    let (db, file) =
        TestDb::single_kotlin("fun f(n: Int, x: Int, y: Int) = when (n) { x, y -> x; else -> y }");
    let (_, func) = collect_kotlin_functions(&db, file)[0];
    let body = vlie_hir_queries::function_body(db.db(), func);
    assert!(body.body.exprs.iter().any(|(_, expr)| matches!(
        expr,
        vlie_hir_queries::Expr::Match {
            is_expression: true,
            ..
        }
    )));
    let flow = FlowBody::prepare(db.db(), func).unwrap();
    expect![[r#"
        entry=bb0 exit=bb1 locals=3
        bb0:
            read v0
            goto bb2
        bb1:
            unreachable
        bb2:
            read v1
            switch -> bb4, default bb6
        bb3:
            switch -> bb5
        bb4:
            read v1
            goto bb7
        bb5:
            read v2
            goto bb7
        bb6:
            read v2
            switch -> bb4, default bb3
        bb7:
            goto bb1
    "#]]
    .assert_eq(&flow.graph().display());
}

#[test]
fn kotlin_constant_loop_condition_keeps_a_dead_exit() {
    let (db, file) = TestDb::single_kotlin("fun f() { while (true) { continue } }");
    let (_, func) = collect_kotlin_functions(&db, file)[0];
    let flow = FlowBody::prepare(db.db(), func).unwrap();
    expect![[r#"
        entry=bb0 exit=bb1 locals=0
        bb0:
            goto bb2
        bb1:
            unreachable
        bb2:
            expr e0
            goto bb5
            dead -> bb4
        bb3:
            goto bb1
        bb4:
            goto bb3
            dead -> bb6
        bb5:
            goto bb7
        bb6:
            goto bb7
        bb7:
            goto bb2
            dead -> bb8
        bb8:
            goto bb2
    "#]]
    .assert_eq(&flow.graph().display());
}

#[test]
fn java_folded_short_circuit_evaluates_each_operand_once() {
    let (db, file) =
        TestDb::single_java("class C { int f() { while (true && true) { return 1; } } }");
    let (_, func) = collect_java_functions(&db, file)
        .into_iter()
        .find(|(name, _)| name.ends_with(".f"))
        .unwrap();
    let body = vlie_hir_queries::function_body(db.db(), func);
    let operands = body
        .body
        .exprs
        .iter()
        .find_map(|(_, expr)| match *expr {
            vlie_hir_queries::Expr::BinaryOp {
                op: vlie_hir_queries::BinaryOp::And,
                lhs,
                rhs,
            } => Some([lhs, rhs]),
            _ => None,
        })
        .unwrap();
    let graph = FlowBody::prepare(db.db(), func).unwrap().graph();
    for operand in operands {
        assert!(
            graph.expr_block_map.contains_key(&operand),
            "short circuit skipped an operand"
        );
    }
    assert!(
        graph.expr_copy_blocks.is_empty(),
        "folding duplicated condition evaluation"
    );
}

#[test]
fn kotlin_safe_call_chain_evaluates_each_link_once() {
    assert_links_evaluated_once("fun t(a: A?) { a?.f(1)?.p?.f(2)?.p }");
}

/// `x?.(f)(1)` evaluates `f` too, and passes the `x` it has tested.
#[test]
fn kotlin_safe_value_invocation_evaluates_its_function_once() {
    assert_links_evaluated_once(
        "fun t(a: A?, f: A.(Int) -> A?) { a?.(f)(1)?.(f)(2)?.p?.(if (c()) f else f)(3) }",
    );
}

#[test]
fn kotlin_safe_value_invocation_reads_its_function() {
    with_kotlin("fun t(a: A?, f: A.() -> A?) { a?.(f)() }", "t", |bwsm| {
        let graph = cfg_of(bwsm);
        let reads = graph
            .blocks
            .iter()
            .flat_map(|(_, block)| &block.ops)
            .filter(|op| matches!(op, CfgOp::Read(..)));
        assert_eq!(reads.count(), 2, "`a` and `f` are read once each");
    });
}

/// Assert that the body of `t` in `src`, a chain of four safe calls, evaluates
/// each of its expressions once.
fn assert_links_evaluated_once(src: &str) {
    with_kotlin(src, "t", |bwsm| {
        let graph = cfg_of(bwsm);
        let links = bwsm
            .body
            .exprs
            .iter()
            .filter(|(_, expr)| matches!(expr, vlie_hir_queries::Expr::SafeCall { .. }));
        assert_eq!(links.count(), 4);
        assert!(
            bwsm.body
                .exprs
                .iter()
                .all(|(expr, _)| graph.expr_block_map.contains_key(&expr)),
            "a link isn't evaluated"
        );
        assert!(
            graph.expr_copy_blocks.is_empty(),
            "a selector evaluated its receiver again: {:?}",
            graph.expr_copy_blocks
        );
    });
}

#[test]
fn return_from_a_finally_copy_runs_the_enclosing_finally() {
    with_java(
        "class C { void f() { int x; try { try { return; } finally { return; } } \
         finally { x = 1; } } }",
        ".f",
        |bwsm| {
            let graph = cfg_of(bwsm);
            let reachable = reachable_blocks(&graph);
            let returns: Vec<_> = graph
                .blocks
                .iter()
                .filter(|(id, block)| {
                    reachable.contains(id) && matches!(block.terminator, Terminator::Return { .. })
                })
                .collect();
            assert!(!returns.is_empty());
            for (id, block) in returns {
                assert!(
                    block.ops.iter().any(|op| matches!(op, CfgOp::Write(..))),
                    "return in {id:?} skipped the enclosing finally's write",
                );
            }
        },
    );
}

#[test]
fn deeply_nested_hir_keeps_branches_and_writes_on_a_default_stack() {
    use vlie_hir_queries::{Expr, Stmt};

    std::thread::spawn(|| {
        // Extend a lowered body in its arenas so the parser and HIR lowering's
        // depth budgets cannot hide truncation in the CFG builder.
        with_java(
            "class C { int f(boolean cond, int n) { return n; } }",
            ".f",
            |bwsm| {
                let mut body = bwsm.body.clone();
                let mut params = body.bindings.iter().map(|(id, _)| id);
                let condition_binding = params.next().unwrap();
                let binding = params.next().unwrap();
                let target = body.exprs.alloc(Expr::LocalRef(binding));
                let value = body.exprs.alloc(Expr::LocalRef(binding));
                let write = body.exprs.alloc(Expr::Assign { target, value });
                let mut inner = write;
                let depth = vlie_runtime::depth::MAX_DEPTH as usize + 32;
                for _ in 0..depth {
                    let condition = body.exprs.alloc(Expr::LocalRef(condition_binding));
                    inner = body.exprs.alloc(Expr::If {
                        condition,
                        then_branch: inner,
                        else_branch: None,
                    });
                }
                let after = body.exprs.alloc(Expr::LocalRef(binding));
                let ret = body.exprs.alloc(Expr::Return {
                    value: Some(after),
                    target: None,
                });
                let nested = body.stmts.alloc(Stmt::Expr(inner));
                let ret = body.stmts.alloc(Stmt::Expr(ret));
                body.body_expr = Some(body.exprs.alloc(Expr::Block {
                    stmts: Box::new([nested, ret]),
                    tail: None,
                    label: None,
                }));

                let graph = cfg(
                    &body,
                    &bwsm.scopes,
                    &Default::default(),
                    &Default::default(),
                );
                let reachable = reachable_blocks(&graph);
                let branches = reachable.iter().filter(|&&id| {
                    matches!(graph.blocks[id].terminator, Terminator::Branch { .. })
                });
                assert_eq!(branches.count(), depth, "a nested branch was skipped");
                let block = graph
                    .expr_block_map
                    .get(&write)
                    .expect("deep assignment was skipped");
                assert!(reachable.contains(block));
                assert!(
                    graph.blocks[*block]
                        .ops
                        .contains(&CfgOp::Write(binding, write))
                );
                let block = graph.expr_block_map[&after];
                assert!(reachable.contains(&block));
                assert!(
                    graph.blocks[block]
                        .ops
                        .contains(&CfgOp::Read(binding, after))
                );
            },
        );
    })
    .join()
    .unwrap();
}

#[test]
fn if_else() {
    check_java_cfg(
        "class C { int f(int a) { int b; if (a > 0) b = 1; else b = 2; return b; } }",
        ".f",
        expect![[r#"
            entry=bb0 exit=bb1 locals=2
            bb0:
                declare v1
                read v0
                expr e1
                expr e2
                branch -> bb2 | bb3
            bb1:
                unreachable
            bb2:
                expr e4
                write v1
                goto bb4
            bb3:
                expr e7
                write v1
                goto bb4
            bb4:
                read v1
                return
        "#]],
    );
}

#[test]
fn short_circuit_and() {
    // `a && b` in a condition lowers to nested branches; `b` is only evaluated
    // on the `a == true` path.
    check_java_cfg(
        "class C { int f(boolean a, boolean b) { if (a && b) return 1; return 0; } }",
        ".f",
        expect![[r#"
            entry=bb0 exit=bb1 locals=2
            bb0:
                read v0
                branch -> bb4 | bb3
            bb1:
                unreachable
            bb2:
                expr e3
                return
            bb3:
                goto bb5
            bb4:
                read v1
                branch -> bb2 | bb3
            bb5:
                expr e6
                return
        "#]],
    );
}

#[test]
fn while_loop() {
    check_java_cfg(
        "class C { void f(int n) { int i = 0; while (i < n) { i = i + 1; } } }",
        ".f",
        expect![[r#"
            entry=bb0 exit=bb1 locals=2
            bb0:
                expr e0
                declare v1
                write v1
                goto bb2
            bb1:
                unreachable
            bb2:
                read v1
                read v0
                expr e3
                branch -> bb5 | bb4
            bb3:
                goto bb1
            bb4:
                goto bb3
            bb5:
                goto bb6
            bb6:
                read v1
                expr e6
                expr e7
                write v1
                goto bb2
        "#]],
    );
}

/// JLS 14.14.1.3: a `continue` runs the update list before the next test.
#[test]
fn a_continue_in_a_for_runs_its_update() {
    check_java_cfg(
        "class C { void f(int n) { for (int i = 0; i < n; i++) { continue; } } }",
        ".f",
        expect![[r#"
            entry=bb0 exit=bb1 locals=2
            bb0:
                expr e0
                declare v1
                write v1
                goto bb2
            bb1:
                unreachable
            bb2:
                read v1
                read v0
                expr e3
                branch -> bb6 | bb5
            bb3:
                read v1
                write v1
                goto bb2
            bb4:
                goto bb1
            bb5:
                goto bb4
            bb6:
                goto bb7
            bb7:
                goto bb3
        "#]],
    );
}

/// JLS 14.10: a run without assertions skips the condition and the message.
#[test]
fn an_assert_can_be_skipped() {
    check_java_cfg(
        "class C { void f(int n) { assert n > 0 : n; } }",
        ".f",
        expect![[r#"
            entry=bb0 exit=bb1 locals=1
            bb0:
                switch -> bb2, default bb4
            bb1:
                unreachable
            bb2:
                read v0
                expr e1
                expr e2
                branch -> bb4 | bb3
            bb3:
                read v0
                throw -> bb1
            bb4:
                goto bb1
        "#]],
    );
}

/// JLS 14.20.3.1: what `close()` throws on its own goes to the handler
/// outside, and what it throws while an exception is on its way is
/// suppressed, so both ends of that copy re-raise the first exception.
#[test]
fn a_resource_close_keeps_the_exception_on_its_way() {
    check_java_cfg(
        "class C { void f(AutoCloseable r) throws Exception { try (r) { } } }",
        ".f",
        expect![[r#"
            entry=bb0 exit=bb1 locals=2
            bb0:
                goto bb2
            bb1:
                unreachable
            bb2:
                goto bb3
                exc -> bb1
            bb3:
                read v0
                declare v1
                write v1
                goto bb6
                exc -> bb1
            bb4:
                read v1
                expr e3
                expr e4
                branch -> bb8 | bb9
                exc -> bb1
            bb5:
                read v1
                expr e3
                expr e4
                branch -> bb12 | bb13
                exc -> bb11
            bb6:
                goto bb7
                exc -> bb5
            bb7:
                goto bb4
                exc -> bb5
            bb8:
                read v1
                expr e6
                goto bb10
                exc -> bb1
            bb9:
                goto bb10
                exc -> bb1
            bb10:
                goto bb15
                exc -> bb1
            bb11:
                throw -> bb1
                exc -> bb1
            bb12:
                read v1
                expr e6
                goto bb14
                exc -> bb11
            bb13:
                goto bb14
                exc -> bb11
            bb14:
                goto bb11
                exc -> bb11
            bb15:
                goto bb16
                exc -> bb1
            bb16:
                goto bb1
        "#]],
    );
}

#[test]
fn try_catch_finally() {
    check_java_cfg(
        "class C { void f() { try { g(); } catch (Exception e) { h(); } finally { k(); } } void g(){} void h(){} void k(){} }",
        ".f",
        expect![[r#"
            entry=bb0 exit=bb1 locals=1
            bb0:
                goto bb6
            bb1:
                unreachable
            bb2:
                expr e4
                goto bb9
            bb3:
                expr e4
                throw -> bb1
            bb4:
                declare v0
                write v0
                goto bb8
                exc -> bb3
            bb5:
                switch -> bb4
                exc -> bb3
            bb6:
                goto bb7
                exc -> bb5
            bb7:
                expr e0
                goto bb2
                exc -> bb5
            bb8:
                expr e2
                goto bb2
                exc -> bb3
            bb9:
                goto bb1
        "#]],
    );
}

#[test]
fn try_catch_with_malformed_catch_type_does_not_panic() {
    // `catch (e)` is missing its exception type — CatchClause::exception_types
    // lowers to an empty slice (see `lower_catch_clause`) rather than failing to
    // parse a clause at all. The CFG builder never inspects `exception_types` —
    // a throwing call routes to a `switch`-shaped dispatch block that reaches
    // every catch clause regardless of type (see `lower_try`) — so a malformed
    // catch type cannot desync handler selection; it is exercised by the exact
    // same path as a well-typed catch.
    check_java_cfg(
        "class C { void f() { try { g(); } catch (e) { h(); } } void g(){} void h(){} }",
        ".f",
        expect![[r#"
            entry=bb0 exit=bb1 locals=1
            bb0:
                goto bb4
            bb1:
                unreachable
            bb2:
                declare v0
                write v0
                expr e2
                goto bb6
            bb3:
                switch -> bb2
                exc -> bb1
            bb4:
                goto bb5
                exc -> bb3
            bb5:
                expr e0
                goto bb6
                exc -> bb3
            bb6:
                goto bb1
        "#]],
    );
}

#[test]
fn switch_match() {
    check_java_cfg(
        "class C { int f(int a) { switch (a) { case 1: return 1; case 2: return 2; default: return 0; } } }",
        ".f",
        expect![[r#"
            entry=bb0 exit=bb1 locals=1
            bb0:
                read v0
                switch -> bb2, bb3, bb4
            bb1:
                unreachable
            bb2:
                expr e1
                goto bb6
            bb3:
                expr e2
                goto bb7
            bb4:
                goto bb8
            bb5:
                goto bb1
            bb6:
                expr e3
                return
            bb7:
                expr e6
                return
            bb8:
                expr e9
                return
        "#]],
    );
}

// ── Definite assignment ────────────────────────────────────────────────────

#[test]
fn def_assign_use_before() {
    with_java("class C { int f() { int x; return x; } }", ".f", |bwsm| {
        assert_eq!(definite_assignment(&cfg_of(bwsm)).errors.len(), 1);
    });
}

#[test]
fn def_assign_ok() {
    with_java(
        "class C { int f() { int x = 1; return x; } }",
        ".f",
        |bwsm| {
            assert_eq!(definite_assignment(&cfg_of(bwsm)).errors.len(), 0);
        },
    );
}

#[test]
fn def_assign_partial_if() {
    // Assigned only on the `then` path → not definite.
    with_java(
        "class C { int f(boolean c) { int x; if (c) x = 1; return x; } }",
        ".f",
        |bwsm| {
            assert_eq!(definite_assignment(&cfg_of(bwsm)).errors.len(), 1);
        },
    );
}

#[test]
fn def_assign_both_branches() {
    with_java(
        "class C { int f(boolean c) { int x; if (c) x = 1; else x = 2; return x; } }",
        ".f",
        |bwsm| {
            assert_eq!(definite_assignment(&cfg_of(bwsm)).errors.len(), 0);
        },
    );
}

#[test]
fn def_assign_params_are_assigned() {
    with_java("class C { int f(int a) { return a; } }", ".f", |bwsm| {
        assert_eq!(definite_assignment(&cfg_of(bwsm)).errors.len(), 0);
    });
}

// ── Reachability ───────────────────────────────────────────────────────────

#[test]
fn unreachable_after_return_in_both_branches() {
    with_java(
        "class C { int f(boolean c) { if (c) return 1; else return 2; int x = 3; return x; } }",
        ".f",
        |bwsm| {
            let res = unreachable_code(&cfg_of(bwsm));
            assert!(
                !res.exprs.is_empty(),
                "expected dead code after both branches return"
            );
        },
    );
}

#[test]
fn code_after_for_each_loop_is_reachable() {
    // Regression test: `for-each` desugared to an unconditional `Loop` with no
    // modeled `hasNext()` break, so the CFG builder saw it as never falling
    // through and flagged every statement after it as unreachable — a false
    // positive on the extremely common "iterate then return" shape.
    with_java(
        "class C { String f(java.util.List<String> xs) { for (String x : xs) { System.out.println(x); } return \"done\"; } }",
        ".f",
        |bwsm| {
            assert_eq!(
                source_ranged_unreachable(bwsm),
                0,
                "code after a for-each loop must be reachable"
            );
        },
    );
}

/// The number of unreachable expressions that map to a real source range —
/// the set the unreachable-code diagnostic actually reports (source-less
/// synthetic duplicates from desugaring / dead finally copies are ignored).
fn source_ranged_unreachable(bwsm: &BodyWithSourceMap<'_>) -> usize {
    unreachable_code(&cfg_of(bwsm))
        .exprs
        .iter()
        .filter(|e| {
            bwsm.source_map
                .expr_source(**e)
                .and_then(|p| p.as_ref())
                .is_some()
        })
        .count()
}

#[test]
fn finally_reachable_when_try_returns() {
    // The `return` in the `try` must route through the `finally`, so the
    // `finally` body (`val x = 2`) is reachable — not reported as dead code.
    with_kotlin(
        "fun f(): Int { try { return 1 } finally { val x = 2 } }",
        "f",
        |bwsm| {
            assert_eq!(
                source_ranged_unreachable(bwsm),
                0,
                "a finally reached via a return in the try must not be unreachable"
            );
        },
    );
}

#[test]
fn finally_reachable_when_try_breaks() {
    // A `break` out of a loop's `try` must run the `finally` first.
    with_kotlin(
        "fun f() { while (true) { try { break } finally { val x = 2 } } }",
        "f",
        |bwsm| {
            assert_eq!(
                source_ranged_unreachable(bwsm),
                0,
                "a finally reached via a break in the try must not be unreachable"
            );
        },
    );
}

#[test]
fn reachable_when_branch_falls_through() {
    with_java(
        "class C { int f(boolean c) { if (c) return 1; int x = 3; return x; } }",
        ".f",
        |bwsm| {
            assert!(unreachable_code(&cfg_of(bwsm)).exprs.is_empty());
        },
    );
}

// ── Dataflow over dead code (REQ-7551) ─────────────────────────────────────

#[test]
fn solve_visits_every_block_dead_ones_included() {
    // A dead region after `return` with a loop in it: the traversal holds
    // every block once, and the entry reaches only the live ones.
    with_java(
        "class C { void f() { return; while (true) { int a = 1; } } }",
        ".f",
        |bwsm| {
            let cfg = cfg_of(bwsm);
            let traversal = cfg.traversal();
            let mut seen = traversal.postorder.clone();
            seen.sort_by_key(|b| b.into_raw().into_u32());
            seen.dedup();
            assert_eq!(seen.len(), cfg.blocks.len());
            assert_eq!(traversal.postorder.len(), cfg.blocks.len());
            assert_eq!(traversal.reachable, reachable_blocks(&cfg));
            assert!(traversal.reachable.len() < cfg.blocks.len());
        },
    );
}

#[test]
fn disconnected_cycle_propagates_in_both_directions() {
    with_java("class C { int f(int x) { return x; } }", ".f", |bwsm| {
        let mut cfg = cfg_of(bwsm);
        let x = cfg.locals[cfg.params[0]];
        let expr = bwsm.body.exprs.iter().next().unwrap().0;
        // No root leads into this cycle. A declaration clears assignment
        // going forward, and a read makes x live going backward.
        let declare = cfg.blocks.alloc(BasicBlock {
            ops: [CfgOp::Declare(x)].into_iter().collect(),
            terminator: Terminator::Unreachable,
            exception: None,
            dead_successor: None,
        });
        let read = cfg.blocks.alloc(BasicBlock {
            ops: [CfgOp::Read(x, expr)].into_iter().collect(),
            terminator: Terminator::Goto(declare),
            exception: None,
            dead_successor: None,
        });
        cfg.blocks[declare].terminator = Terminator::Goto(read);
        cfg.predecessors
            .insert(declare, [read].into_iter().collect());
        cfg.predecessors
            .insert(read, [declare].into_iter().collect());
        let assigned = solve(&DefiniteAssignment::new(&cfg), &cfg);
        let live = solve(&Liveness::new(&cfg), &cfg);
        assert!(!assigned.block_entry[read].contains(cfg.params[0]));
        assert!(live.block_exit[declare].contains(cfg.params[0]));
        assert!(!live.block_entry[declare].contains(cfg.params[0]));
        assert!(!cfg.po().contains(&read));
        assert!(!cfg.rpo().contains(&declare));
    });
}

#[test]
fn def_assign_reads_dead_code_from_the_vacuous_state() {
    // After `return` every local declared before it is definitely assigned
    // (JLS 16), so `v++` is fine, while `x`, declared in the dead code, is
    // read there before it is assigned, as javac reports it.
    with_java(
        "class C { void f() { int v; return; v++; int x; x++; } }",
        ".f",
        |bwsm| {
            let cfg = cfg_of(bwsm);
            let names: Vec<_> = definite_assignment(&cfg)
                .errors
                .iter()
                .map(|e| bwsm.body.bindings[e.binding].name.to_string())
                .collect();
            assert_eq!(names, ["x"]);
        },
    );
}

/// Whether a method of the statements `body`, between the declaration of `x`
/// and a read of it, completes normally, and how many reads in it come before
/// an assignment. Every switch expression must be exhaustive, as in the graph
/// the flow diagnostics build.
fn switch_expression_flow(body: &str) -> (bool, usize) {
    let source = format!("class C {{ void f(int v) {{ int x; {body} x++; }} }}");
    with_java(&source, ".f", |bwsm| {
        let expected_exhaustive = bwsm
            .body
            .exprs
            .iter()
            .filter(|(_, expr)| {
                matches!(
                    expr,
                    vlie_hir_queries::Expr::Match {
                        is_expression: true,
                        ..
                    }
                )
            })
            .map(|(id, _)| id)
            .collect();
        let switches = SwitchCoverage {
            expected_exhaustive,
            ..Default::default()
        };
        let graph = cfg(&bwsm.body, &bwsm.scopes, &Default::default(), &switches);
        (
            graph.completes_normally(),
            definite_assignment(&graph).errors.len(),
        )
    })
}

#[test]
fn a_switch_expression_without_a_result_leaves_the_code_after_it_reachable() {
    // javac takes the code after each of these as reachable and `x` as
    // definitely assigned in it.
    for body in [
        "int r = switch (v) { };",
        "int r = switch (v) { default -> throw new Error(); };",
        "int r = switch (v) { default -> { while (true) { } } };",
        "int r = switch (v) { default -> { int q = switch (v) { }; yield q; } };",
        "int r = switch (switch (v) { }) { default -> throw new Error(); };",
        "g(switch (v) { }, 1);",
        "try { int r = switch (v) { }; } finally { v++; }",
    ] {
        assert_eq!(switch_expression_flow(body), (true, 0), "{body}");
    }
}

#[test]
fn a_switch_expression_with_a_result_is_left_through_its_arms_alone() {
    // `x` is unassigned on the arm that gives the value, so no vacuous edge
    // stands beside it.
    assert_eq!(
        switch_expression_flow(
            "int r = switch (v) { case 1 -> throw new Error(); default -> 1; };"
        ),
        (true, 1)
    );
    // A switch in dead code starts no reachable path.
    assert_eq!(
        switch_expression_flow("while (true) { } int r = switch (v) { };"),
        (false, 0)
    );
}

#[test]
fn the_last_group_of_a_partial_switch_expression_leaves_no_state() {
    // javac 27 reads `x` as assigned, and as unassigned, after a switch of
    // groups that miss a value, unless a `yield` leaves it with another state.
    let errors = |body: &str| {
        let source = format!(
            "class C {{ enum E {{ A, B }} void f(int v, E e, boolean b) {{ final int x; {body} }} }}"
        );
        let mut codes = java_flow_codes(&source, "f");
        codes.retain(|code| ["J21001", "J21002", "J21003"].contains(code));
        codes
    };
    for (body, expected) in [
        ("int r = switch (v) { case 1: }; v = x;", &[][..]),
        ("int r = switch (v) { default: }; v = x;", &["J21001"]),
        ("int r = switch (v) { case 1 -> { } }; v = x;", &["J21001"]),
        (
            "int r = switch (v) { case 1: yield 1; case 2: }; v = x;",
            &["J21001"],
        ),
        (
            "int r = switch (v) { case 1: x = 1; yield 1; case 2: }; v = x;",
            &[],
        ),
        ("int r = switch (v) { case 1: x = 1; }; x = 2;", &[]),
        (
            "int r = switch (v) { default: x = 1; }; x = 2;",
            &["J21002"],
        ),
        (
            "int r = switch (e) { case A: case B: }; v = x;",
            &["J21001"],
        ),
        ("int r = switch (e) { case B: }; v = x;", &[]),
        ("while (b) { int r = switch (v) { case 1: x = 1; }; }", &[]),
        (
            "while (b) { int r = switch (v) { default: x = 1; }; }",
            &["J21003"],
        ),
        (
            "Runnable r = () -> { int y; int q = switch (v) { case 1: }; y++; };",
            &[],
        ),
    ] {
        assert_eq!(errors(body), expected, "{body}");
    }
}

#[test]
fn def_assign_reads_a_lambda_in_dead_code() {
    let codes = java_flow_codes(
        "class C { void f() { return; Runnable r = () -> { int q; q++; }; } }",
        "f",
    );
    assert!(codes.contains(&"J21001"), "{codes:?}");
}

#[test]
fn a_dead_predecessor_changes_no_live_join() {
    // The dead `y = 1` reaches the join after the `if`, but the live paths
    // into it leave `y` unassigned, so `y = 2` assigns a `val` once, and
    // kotlinc agrees. Definite assignment, likewise, meets the live paths
    // alone: `v` is unassigned on the `else` path.
    let codes = kotlin_flow_codes(
        "fun use(a: Any?) {}\nfun f(c: Boolean) { val y: Int; if (c) { return; y = 1 } else { }; y = 2; use(y) }",
        "f",
    );
    assert!(!codes.contains(&"K21002"), "{codes:?}");
    let codes = java_flow_codes(
        "class C { void f(boolean c) { int v; if (c) { return; v = 1; } System.out.println(v); } }",
        "f",
    );
    assert!(codes.contains(&"J21001"), "{codes:?}");
}

#[test]
fn a_dead_return_completes_no_body() {
    // The second `return` is dead, so the constructor completes normally only
    // through the first, where the blank final field is assigned.
    let (db, sf) = TestDb::single_java("class C { final int f; C() { f = 1; return; return; } }");
    let codes: Vec<&str> = file_flow_diagnostics(db.db(), sf)
        .iter()
        .map(|d| d.code())
        .collect();
    assert!(!codes.contains(&"J21001"), "{codes:?}");
}

#[test]
fn final_writes_in_dead_code_start_unassigned() {
    // javac reports the second write to the blank final `y` after the
    // `return`: the dead code starts with `y` definitely unassigned, and the
    // first write assigns it.
    let codes = java_flow_codes(
        "class C { void f() { return; final int y; y = 1; y = 2; } }",
        "f",
    );
    assert!(codes.contains(&"J21002"), "{codes:?}");
}

#[test]
fn kotlin_dead_code_reports_its_own_locals() {
    // kotlinc reports both: `x` is read unassigned and `y` assigned twice,
    // each declared in the code after the `return`.
    let codes = kotlin_flow_codes(
        "fun use(a: Any?) {}\nfun f() { return; val x: Int; use(x); val y: Int; y = 1; y = 2 }",
        "f",
    );
    assert!(codes.contains(&"K21001"), "{codes:?}");
    assert!(codes.contains(&"K21002"), "{codes:?}");
}

#[test]
fn a_when_whose_arms_all_jump_carries_their_facts_into_dead_code() {
    // kotlinc reports `x` read unassigned after a `when` whose every arm
    // returns: the code after it starts from the arms' jumps, not from a
    // state where every local is assigned.
    let codes = kotlin_flow_codes(
        "fun f(b: Boolean): Int {\n    val x: Int\n    when (b) {\n        true -> return 0\n        \
         else -> return 1\n    }\n    return x\n}\n",
        "f",
    );
    assert!(codes.contains(&"K21001"), "{codes:?}");
    assert!(codes.contains(&"K20003"), "{codes:?}");
}

#[test]
fn exhaustive_sealed_when_assigns_locals_on_every_path() {
    // kotlinc accepts both reads because every possible Source assigns both locals.
    let codes = kotlin_flow_codes(
        r#"
sealed class Source {
    object Jvm : Source()
    object Android : Source()
    class Test(val detail: String) : Source()
}

fun describe(source: Source): String {
    val detail: String
    val flag: Boolean
    when (source) {
        Source.Jvm -> { detail = ""; flag = false }
        Source.Android -> { detail = ""; flag = true }
        is Source.Test -> { detail = source.detail; flag = true }
    }
    return if (flag) detail else "jvm"
}
"#,
        "describe",
    );
    assert!(!codes.contains(&"K21001"), "{codes:?}");
}

#[test]
fn a_break_in_a_when_leaves_the_enclosing_loop() {
    let codes = kotlin_flow_codes(
        "fun f(n: Int): Int {\n    while (true) {\n        when (n) {\n            0 -> break\n        }\n    }\n    return 1\n}\n",
        "f",
    );
    assert!(!codes.contains(&"K20003"), "{codes:?}");
    assert!(!codes.contains(&"K20001"), "{codes:?}");
}

// ── Dead edges after Kotlin jumps ──────────────────────────────────────────

/// The Kotlin graph the flow diagnostics build for the first function whose
/// label ends with `name`, and its body.
fn with_kotlin_graph<R>(
    src: &str,
    name: &str,
    f: impl for<'db> FnOnce(&BodyWithSourceMap<'db>, &Cfg<'db>) -> R,
) -> R {
    let (db, sf) = TestDb::single_kotlin(src);
    let funcs = collect_kotlin_functions(&db, sf);
    let (_, func) = funcs
        .iter()
        .find(|(l, _)| l.ends_with(name))
        .unwrap_or_else(|| {
            let labels: Vec<_> = funcs.iter().map(|(l, _)| l.as_str()).collect();
            panic!("function `{name}` not found in {labels:?}")
        });
    let graph = FlowBody::prepare(db.db(), *func)
        .expect("the function has a body")
        .graph();
    let body = vlie_hir_queries::function_body(db.db(), *func);
    f(&body, &graph)
}

/// The blocks with a dead successor, each with it.
fn dead_edges<'db>(cfg: &Cfg<'db>) -> Vec<(BasicBlockId<'db>, BasicBlockId<'db>)> {
    cfg.blocks
        .iter()
        .filter_map(|(id, block)| block.dead_successor.map(|dead| (id, dead)))
        .collect()
}

#[test]
fn exhaustive_when_guard_failure_has_no_function_exit_edge() {
    with_kotlin_graph(
        "fun f(flag: Boolean, enabled: Boolean): Int { when (flag) { \
         true -> return 1; false -> return 2; true if enabled -> return 3 } }",
        "f",
        |_, cfg| {
            let guard_failure = cfg
                .blocks
                .iter()
                .find_map(|(_, block)| match block.terminator {
                    Terminator::Branch { else_block, .. } => Some(else_block),
                    _ => None,
                })
                .expect("the guard has a conditional edge");
            assert_ne!(guard_failure, cfg.exit);
            assert_eq!(
                cfg.blocks[guard_failure].terminator,
                Terminator::Unreachable
            );
        },
    );
}

#[test]
fn kotlin_return_from_finally_routes_live_and_dead_outer_copies() {
    with_kotlin_graph(
        "fun f(): Int { var x = 0; try { try { return 1 } finally { return 2 } } \
         finally { x = 3 } }",
        "f",
        |_, cfg| {
            let reachable = reachable_blocks(cfg);
            let inner = cfg
                .blocks
                .iter()
                .find_map(|(id, block)| {
                    let Terminator::Goto(target) = block.terminator else {
                        return None;
                    };
                    (reachable.contains(&id)
                        && block.dead_successor.is_some()
                        && cfg.blocks[target].dead_successor.is_some())
                    .then_some(target)
                })
                .expect("the original return enters the inner finally copy");

            let Terminator::Goto(live_outer) = cfg.blocks[inner].terminator else {
                panic!("the overriding return must enter the outer finally");
            };
            let dead = cfg.blocks[inner].dead_successor.unwrap();
            let Terminator::Goto(dead_outer) = cfg.blocks[dead].terminator else {
                panic!("the original route must resume from the dead successor");
            };
            assert!(reachable.contains(&live_outer));
            assert!(!reachable.contains(&dead));
            assert!(!reachable.contains(&dead_outer));
            for outer in [live_outer, dead_outer] {
                assert!(matches!(
                    cfg.blocks[outer].terminator,
                    Terminator::Return { .. }
                ));
                assert!(
                    cfg.blocks[outer]
                        .ops
                        .iter()
                        .any(|op| matches!(op, CfgOp::Write(..)))
                );
            }
        },
    );
}

#[test]
fn a_kotlin_return_has_a_dead_edge_to_the_code_after_it() {
    with_kotlin_graph(
        "fun use(value: Int) {}\nfun f(): Int { val before: Int; return 1; use(before) }",
        "f",
        |_, cfg| {
            let edges = dead_edges(cfg);
            let [(jump, dead)] = edges.as_slice() else {
                panic!("one dead edge expected: {edges:?}");
            };
            assert_eq!(cfg.dead_predecessors(*dead), [*jump]);
            // The edge is no control flow: the dead block has no
            // predecessor, the jump doesn't lead to it, and the entry
            // doesn't reach it.
            assert!(cfg.predecessors(*dead).is_empty());
            assert!(!cfg.successors(*jump).contains(dead));
            assert!(!reachable_blocks(cfg).contains(dead));
            assert!(!cfg.traversal().is_reachable(*dead));
            assert!(unreachable_blocks(cfg).contains(dead));
            assert!(
                cfg.display()
                    .contains(&format!("dead -> bb{}", dead.into_raw().into_u32()))
            );
            assert!(cfg.to_dot().contains(&format!(
                "  bb{} -> bb{} [style=dashed];",
                jump.into_raw().into_u32(),
                dead.into_raw().into_u32()
            )));
        },
    );
}

/// The one block that reads the local `name`.
fn block_reading<'db>(
    bwsm: &BodyWithSourceMap<'db>,
    cfg: &Cfg<'db>,
    name: &str,
) -> BasicBlockId<'db> {
    let reads: Vec<_> = cfg
        .blocks
        .iter()
        .filter(|(_, block)| {
            block.ops.iter().any(
                |op| matches!(op, CfgOp::Read(b, _) if bwsm.body.bindings[*b].name.as_str() == name),
            )
        })
        .map(|(id, _)| id)
        .collect();
    let [block] = reads[..] else {
        panic!("one block reading `{name}` expected: {reads:?}");
    };
    block
}

#[test]
fn every_jump_of_a_when_leads_to_the_dead_code_after_it() {
    // Both arms of the `when` return, so the dead `return x` joins the dead
    // successors of both.
    with_kotlin_graph(
        "fun f(b: Boolean): Int { val x: Int; when (b) { true -> return 0\n else -> return 1 }; return x }",
        "f",
        |bwsm, cfg| {
            let join = block_reading(bwsm, cfg, "x");
            assert!(!cfg.traversal().is_reachable(join));
            let arms = cfg.predecessors(join);
            assert_eq!(arms.len(), 2, "{arms:?}");
            assert_ne!(arms[0], arms[1]);
            for &arm in arms {
                let [jump] = cfg.dead_predecessors(arm) else {
                    panic!("one jump before {arm:?} expected");
                };
                assert!(matches!(
                    cfg.blocks[*jump].terminator,
                    Terminator::Return { .. }
                ));
            }
        },
    );
}

#[test]
fn every_kotlin_jump_has_a_dead_successor() {
    // Each function reads `a` right after its jump, in the next statement, in
    // the rest of the jump's own expression, or in a `do`-`while` condition.
    for name in [
        "afterReturn",
        "afterThrow",
        "afterBreak",
        "afterContinue",
        "argument",
        "shortCircuit",
        "branch",
        "doWhileReturn",
        "doWhileBreak",
    ] {
        with_kotlin_graph(
            "fun use(value: Boolean) {}\n\
             fun both(first: Int, second: Boolean) {}\n\
             fun afterReturn() { val a: Boolean; return; use(a) }\n\
             fun afterThrow(e: Throwable) { val a: Boolean; throw e; use(a) }\n\
             fun afterBreak(c: Boolean) { while (c) { val a: Boolean; break; use(a) } }\n\
             fun afterContinue(c: Boolean) { while (c) { val a: Boolean; continue; use(a) } }\n\
             fun argument() { val a: Boolean; both(return, a) }\n\
             fun shortCircuit() { val a: Boolean; use((return) && a) }\n\
             fun branch() { val a: Boolean; if (return) { use(a) } }\n\
             fun doWhileReturn() { val a: Boolean; do { return } while (a) }\n\
             fun doWhileBreak() { val a: Boolean; do { break } while (a) }",
            name,
            |bwsm, cfg| {
                let read = block_reading(bwsm, cfg, "a");
                assert!(!cfg.traversal().is_reachable(read), "{name}");
                // The read lies in the jump's dead successor, or in a block
                // that one continues to.
                let mut start = read;
                while let [pred] = cfg.predecessors(start) {
                    start = *pred;
                }
                assert_eq!(cfg.dead_predecessors(start).len(), 1, "{name}");
                assert_eq!(definite_assignment(cfg).errors.len(), 1, "{name}");
            },
        );
    }
}

#[test]
fn a_jump_with_nothing_after_it_has_an_empty_dead_successor() {
    with_kotlin_graph(
        "fun f(c: Boolean): Int { if (c) return 1; return 2 }",
        "f",
        |_, cfg| {
            let edges = dead_edges(cfg);
            assert_eq!(edges.len(), 2, "{edges:?}");
            for (_, dead) in edges {
                assert!(cfg.blocks[dead].ops.is_empty());
            }
            assert!(unreachable_code(cfg).exprs.is_empty());
        },
    );
}

#[test]
fn a_jump_in_an_expression_that_completes_leaves_no_state_after_it() {
    // The elvis completes when `a` isn't null, so the `when` is live, and only
    // its arms' jumps, which leave `x` assigned, precede the dead read.
    with_kotlin_graph(
        "fun f(a: Int?): Int { val x: Int; when (a ?: return 0) { 1 -> { x = 1; return 1 }\n else -> { x = 2; return 2 } }; return x }",
        "f",
        |bwsm, cfg| {
            assert!(!cfg.traversal().is_reachable(block_reading(bwsm, cfg, "x")));
            assert!(definite_assignment(cfg).errors.is_empty());
        },
    );
}

#[test]
fn a_loop_that_never_ends_has_a_dead_edge_to_its_exit() {
    with_kotlin_graph(
        "fun f(): Int { val x: Int; while (true) { }; return x }",
        "f",
        |bwsm, cfg| {
            let read = block_reading(bwsm, cfg, "x");
            assert!(!cfg.traversal().is_reachable(read));
            assert_eq!(definite_assignment(cfg).errors.len(), 1);
        },
    );
}

#[test]
fn a_finally_nothing_completes_into_leaves_no_state() {
    let errors = |src: &str| {
        with_kotlin_graph(src, "f", |_, cfg| {
            (
                definite_assignment(cfg).errors.len(),
                final_write_violations(cfg, |_| true).len(),
            )
        })
    };
    // Every path into the `finally` leaves through its jump, so the code
    // after it starts from no facts: a read of `x` and a second write to it
    // are both vacuous.
    assert_eq!(
        errors("fun f(): Int { val x: Int; try { return 1 } finally { }; return x }"),
        (0, 0)
    );
    assert_eq!(
        errors("fun f(): Int { val x: Int; try { return 1 } finally { x = 1 }; x = 2 }"),
        (0, 0)
    );
    // A `try` that can complete, and one already dead, pass their state on.
    assert_eq!(
        errors("fun f(): Int { val x: Int; try { } finally { return 1 }; return x }"),
        (1, 0)
    );
    assert_eq!(
        errors("fun f(): Int { val x: Int; return 1; try { return 2 } finally { }; return x }"),
        (1, 0)
    );
}

#[test]
fn reverse_postorder_puts_a_jump_before_the_dead_code_after_it() {
    with_kotlin_graph(
        "fun f(c: Boolean): Int { while (c) { if (c) { return return 1 }; break; return 2 }; return 3; return 4 }",
        "f",
        |_, cfg| {
            let order: Vec<_> = cfg.traversal().reverse_postorder().collect();
            let at = |block| order.iter().position(|&b| b == block).expect("visited");
            let edges = dead_edges(cfg);
            assert!(edges.len() >= 6, "{edges:?}");
            for (jump, dead) in edges {
                assert!(at(jump) < at(dead), "{jump:?} -> {dead:?}");
            }
        },
    );
}

#[test]
fn a_java_graph_has_no_dead_edge() {
    // Java's dead code starts from the vacuous state of JLS 16, so its graph
    // records none.
    with_java(
        "class C { void f(boolean c) { int v; if (c) { return; } else { throw null; } v++; }",
        ".f",
        |bwsm| {
            let cfg = cfg_of(bwsm);
            assert!(!unreachable_blocks(&cfg).is_empty());
            assert!(dead_edges(&cfg).is_empty());
            assert!(cfg.dead_predecessors.is_empty());
        },
    );
}

/// Definite assignment that doesn't follow dead edges.
struct DefiniteAssignmentWithoutDeadEdges(DefiniteAssignment);

impl<'db> Analysis<'db> for DefiniteAssignmentWithoutDeadEdges {
    type State = BitSet;
    const DIRECTION: Direction = Direction::Forward;

    fn initial_state(&self, cfg: &Cfg<'db>) -> BitSet {
        self.0.initial_state(cfg)
    }

    fn bottom(&self, cfg: &Cfg<'db>) -> BitSet {
        self.0.bottom(cfg)
    }

    fn merge(&self, a: &BitSet, b: &BitSet) -> BitSet {
        self.0.merge(a, b)
    }

    fn transfer(
        &self,
        block: &BasicBlock<'db>,
        state: &mut BitSet,
        handler: Option<&BitSet>,
        cfg: &Cfg<'db>,
    ) {
        self.0.transfer(block, state, handler, cfg);
    }
}

#[test]
fn only_an_analysis_that_follows_dead_edges_reads_them() {
    with_kotlin_graph(
        "fun use(value: Int) {}\nfun f(): Int { val set: Int = 1; val missing: Int; return 1; use(missing) }",
        "f",
        |bwsm, cfg| {
            let bit = |name: &str| {
                let (binding, _) = bwsm
                    .body
                    .bindings
                    .iter()
                    .find(|(_, b)| b.name.as_str() == name)
                    .expect("binding");
                cfg.local_idx(binding).expect("tracked local")
            };
            let (set, missing) = (bit("set"), bit("missing"));
            let [(jump, dead)] = dead_edges(cfg)[..] else {
                panic!("one dead edge expected");
            };
            // Definite assignment starts the dead code from the state the
            // `return` leaves.
            let follows = solve(&DefiniteAssignment::new(cfg), cfg);
            assert_eq!(follows.block_entry[dead], follows.block_exit[jump]);
            assert!(follows.block_entry[dead].contains(set));
            assert!(!follows.block_entry[dead].contains(missing));
            // An analysis that doesn't follow them starts it from bottom,
            // where every local is assigned.
            let vacuous = solve(
                &DefiniteAssignmentWithoutDeadEdges(DefiniteAssignment::new(cfg)),
                cfg,
            );
            assert_eq!(
                vacuous.block_entry[dead],
                BitSet::new_full(cfg.num_locals())
            );
            assert_eq!(vacuous.block_exit[jump], follows.block_exit[jump]);
        },
    );
}

#[test]
fn liveness_ignores_dead_edges() {
    // The dead read of `a` doesn't make `a` live at the `return` before it:
    // liveness reads no dead edge.
    with_kotlin_graph(
        "fun use(value: Int) {}\nfun f(): Int { val a: Int = 1; return 1; use(a) }",
        "f",
        |_, cfg| {
            let [(jump, dead)] = dead_edges(cfg)[..] else {
                panic!("one dead edge expected");
            };
            // `a` is the body's one local.
            assert_eq!(cfg.num_locals(), 1);
            let a = 0;
            let live = solve(&Liveness::new(cfg), cfg);
            assert!(live.block_entry[dead].contains(a));
            assert!(!live.block_exit[jump].contains(a));
        },
    );
}

#[test]
fn a_val_assigned_before_a_jump_is_assigned_in_the_dead_code_first_pass_included() {
    // The dead `y = 2` follows a `return` that left `y` assigned, without a
    // loop in between, so it's classified as a write to a `val` that might
    // already hold its value, as a live one is.
    with_kotlin_graph(
        "fun f(): Int { val y: Int; y = 1; return y; y = 2 }",
        "f",
        |bwsm, cfg| {
            let found = final_write_violations(cfg, |b| !bwsm.body.bindings[b].is_mutable);
            let [write] = found.as_slice() else {
                panic!("one violation expected: {found:?}");
            };
            assert_eq!(write.violation, FinalViolation::MightAlreadyBeAssigned);
        },
    );
}

#[test]
fn a_val_assigned_only_in_dead_code_is_assigned_once() {
    // Near miss: the `return` leaves `y` unassigned, so its one dead write
    // assigns it and reassigns nothing.
    with_kotlin_graph(
        "fun f(): Int { val y: Int; return 1; y = 2 }",
        "f",
        |bwsm, cfg| {
            assert!(final_write_violations(cfg, |b| !bwsm.body.bindings[b].is_mutable).is_empty());
            assert!(definite_assignment(cfg).errors.is_empty());
        },
    );
}

#[test]
fn def_assign_reads_a_method_reference_receiver() {
    let codes = java_flow_codes(
        "class C { void f() { Object o; Runnable r = o::hashCode; } }",
        "f",
    );
    assert!(codes.contains(&"J21001"), "{codes:?}");
}

#[test]
fn an_erroneous_expression_keeps_its_successors_analyzed() {
    // `g(1 + )` lowers its operand to `Expr::Missing`, an inert leaf, and the
    // read of `x` after it is still checked.
    let codes = java_flow_codes(
        "class C { void g(int a) {} int f() { int x; g(1 + ); return x; } }",
        "f",
    );
    assert!(codes.contains(&"J21001"), "{codes:?}");
}

// ── Every finding of a body (REQ-7555) ─────────────────────────────────────

#[test]
fn every_flow_finding_of_a_body_is_reported() {
    let src = "class C { int f(final int p, boolean c) { int x; p = 1; \
               if (c) return x; return 0; int z; } }";
    let (db, sf) = TestDb::single_java(src);
    let funcs = collect_java_functions(&db, sf);
    let (_, func) = funcs.iter().find(|(l, _)| l.ends_with("f")).unwrap();
    let found: Vec<(&str, &str)> = flow_diagnostics(db.db(), *func)
        .iter()
        .map(|d| {
            let range = d.range;
            (
                d.code(),
                // A stage's raw range keeps the trivia before it, which the
                // diagnostics collection trims.
                src[usize::from(range.start())..usize::from(range.end())].trim(),
            )
        })
        .collect();
    // javac reports these three, the unreachable declaration at its name.
    for expected in [("J21005", "p = 1"), ("J21001", "x"), ("J20001", "z")] {
        assert!(
            found.contains(&expected),
            "{expected:?} missing from {found:?}"
        );
    }
}

// ── Flow diagnostics (#233) ────────────────────────────────────────────────

fn kotlin_flow_codes(src: &str, name: &str) -> Vec<&'static str> {
    // Seal the workspace so the receiver class type resolves cross-declaration.
    let mut db = TestDb::new();
    let (sf, _) = db.add_kotlin(src);
    db.seal_workspace();
    // K20003 is off until a build or the configuration turns it on.
    let inner = db.db_mut();
    let config = vlie_salsa::DiagnosticsConfig::builder(
        std::collections::BTreeSet::new(),
        std::collections::BTreeSet::new(),
        std::collections::BTreeMap::from([(
            "K20003".to_string(),
            vlie_diagnostics::Severity::Warning,
        )]),
        std::collections::BTreeMap::new(),
        true,
        None,
        None,
    )
    .new(inner);
    inner.set_diagnostics_config(config);
    let funcs = collect_kotlin_functions(&db, sf);
    let (_, func) = funcs
        .iter()
        .find(|(l, _)| l.ends_with(name))
        .unwrap_or_else(|| {
            let labels: Vec<_> = funcs.iter().map(|(l, _)| l.as_str()).collect();
            panic!("function `{name}` not found in {labels:?}")
        });
    flow_diagnostics(db.db(), *func)
        .iter()
        .map(|d| d.code())
        .collect()
}

const FLOW_SRC: &str = r#"
class Runner {
    inline fun runInline(block: () -> Unit) { block() }
    fun runPlain(block: () -> Unit) { block() }
    inline fun runCrossinline(crossinline block: () -> Unit) { block() }
}
fun inlineTransparent(r: Runner) {
    for (i in 0..10) {
        r.runInline { break }
    }
}
fun nonInlineOpaque(r: Runner) {
    for (i in 0..10) {
        r.runPlain { break }
    }
}
fun crossinlineOpaque(r: Runner) {
    for (i in 0..10) {
        r.runCrossinline { continue }
    }
}
fun localBreakIsFine() {
    for (i in 0..10) {
        if (i > 5) break
    }
}
"#;

#[test]
fn flow_inline_lambda_allows_break() {
    // break inside a lambda passed to an `inline` parameter is legal.
    assert!(kotlin_flow_codes(FLOW_SRC, "inlineTransparent").is_empty());
}

#[test]
fn flow_non_inline_lambda_flags_break() {
    // break inside a lambda passed to a non-inline function is a non-local jump.
    assert_eq!(
        kotlin_flow_codes(FLOW_SRC, "nonInlineOpaque"),
        vec!["K19010"]
    );
}

#[test]
fn flow_crossinline_flags_continue() {
    assert_eq!(
        kotlin_flow_codes(FLOW_SRC, "crossinlineOpaque"),
        vec!["K19011"]
    );
}

#[test]
fn flow_local_break_not_flagged() {
    // A break with no lambda boundary in between is a normal local jump.
    assert!(kotlin_flow_codes(FLOW_SRC, "localBreakIsFine").is_empty());
}

const RETURN_SRC: &str = r#"
class Runner {
    inline fun runInline(block: () -> Unit) { block() }
    fun runPlain(block: () -> Unit) { block() }
    inline fun runCrossinline(crossinline block: () -> Unit) { block() }
}
fun nonInlineReturn(r: Runner) {
    r.runPlain { return }
}
fun crossinlineReturn(r: Runner) {
    r.runCrossinline { return }
}
fun inlineReturnIsFine(r: Runner) {
    r.runInline { return }
}
fun nestedInlineReturnIsFine(r: Runner) {
    r.runInline { r.runInline { return } }
}
fun inlineThenNonInlineIsFlagged(r: Runner) {
    r.runInline { r.runPlain { return } }
}
fun labeledReturnIsFine(r: Runner) {
    r.runPlain(myLabel@{ return@myLabel })
}
fun anonFunReturnIsFine(r: Runner) {
    r.runPlain(fun() { return })
}
fun anonFunInsideNonInlineLambdaIsFine(r: Runner) {
    r.runPlain {
        r.runPlain(fun() { return })
    }
}
fun implicitLabelToInlineCallIsDeferred(r: Runner) {
    r.runInline { return@runInline }
}
fun implicitLabelToNonInlineCallIsDeferred(r: Runner) {
    r.runPlain { return@runPlain }
}
fun localFunctionReturnIsFine(r: Runner) {
    r.runPlain {
        fun local() { return }
        local()
    }
}
"#;

#[test]
fn flow_non_inline_lambda_flags_return() {
    // An unlabeled return inside a lambda passed to a non-inline function has
    // no legal target: it cannot cross the non-inline lambda boundary.
    assert_eq!(
        kotlin_flow_codes(RETURN_SRC, "nonInlineReturn"),
        vec!["K19009"]
    );
}

#[test]
fn flow_crossinline_flags_return() {
    // `crossinline` explicitly forbids a non-local return even though the
    // enclosing function is `inline`.
    assert_eq!(
        kotlin_flow_codes(RETURN_SRC, "crossinlineReturn"),
        vec!["K19009"]
    );
}

#[test]
fn flow_inline_lambda_allows_return() {
    // A non-local return through a single inline-transparent lambda is legal.
    assert!(kotlin_flow_codes(RETURN_SRC, "inlineReturnIsFine").is_empty());
}

#[test]
fn flow_nested_inline_lambdas_allow_return() {
    // Every lambda frame between the return and the enclosing function is
    // inline-transparent, so the non-local return is legal.
    assert!(kotlin_flow_codes(RETURN_SRC, "nestedInlineReturnIsFine").is_empty());
}

#[test]
fn flow_non_inline_frame_behind_inline_frame_flags_return() {
    // The innermost lambda (`runPlain`) is not inline-transparent, even though
    // an outer frame is — one non-transparent frame anywhere in the chain
    // blocks the non-local return.
    assert_eq!(
        kotlin_flow_codes(RETURN_SRC, "inlineThenNonInlineIsFlagged"),
        vec!["K19009"]
    );
}

#[test]
fn flow_explicit_labeled_return_not_flagged() {
    // An explicitly labeled return targeting the lambda literal itself is a
    // local return, legal regardless of the lambda's inline-transparency.
    assert!(kotlin_flow_codes(RETURN_SRC, "labeledReturnIsFine").is_empty());
}

#[test]
fn flow_anon_fun_return_not_flagged() {
    // An unlabeled return inside an anonymous function expression always
    // targets the anon fun itself — a local return, never non-local.
    assert!(kotlin_flow_codes(RETURN_SRC, "anonFunReturnIsFine").is_empty());
}

#[test]
fn flow_anon_fun_return_ignores_outer_lambda_frame() {
    // The anon-fun-expression boundary is reached before any outer lambda
    // frame, so it is always a local return regardless of what encloses it —
    // even a non-inline lambda.
    assert!(kotlin_flow_codes(RETURN_SRC, "anonFunInsideNonInlineLambdaIsFine").is_empty());
}

#[test]
fn flow_implicit_label_return_is_deferred() {
    // `return@name` that names no explicit `label@` construct is left to the
    // resolution layer (it may resolve to an enclosing inline call's implicit
    // label, which a frame-only walk cannot confirm) — neither call shape is
    // flagged here, whether or not the named call happens to be `inline`.
    assert!(kotlin_flow_codes(RETURN_SRC, "implicitLabelToInlineCallIsDeferred").is_empty());
    assert!(kotlin_flow_codes(RETURN_SRC, "implicitLabelToNonInlineCallIsDeferred").is_empty());
}

#[test]
fn flow_local_function_return_not_flagged() {
    // A local named function declaration lowers to the same `Expr::Lambda`
    // shape as a lambda literal, but an unlabeled return inside it always
    // targets that local function itself — never the enclosing non-inline
    // lambda it happens to sit inside.
    assert!(kotlin_flow_codes(RETURN_SRC, "localFunctionReturnIsFine").is_empty());
}

// ── SSA construction ───────────────────────────────────────────────────────

fn check_java_ssa(src: &str, name: &str, expect: Expect) {
    with_java(src, name, move |bwsm| {
        let cfg = cfg_of(bwsm);
        expect.assert_eq(&SsaForm::compute(&cfg).display());
    });
}

#[test]
fn ssa_phi_at_join() {
    // `b` is written on both branches and read after — the join block needs a
    // φ-function merging the two versions.
    check_java_ssa(
        "class C { int f(int a) { int b; if (a > 0) b = 1; else b = 2; return b; } }",
        ".f",
        expect![[r#"
            bb0:
                read v0.0
                expr e1
                expr e2
            bb1:
            bb2:
                expr e4
                write v1.1
            bb3:
                expr e7
                write v1.2
            bb4:
                v1.3 = phi(bb2: v1.1, bb3: v1.2)
                read v1.3
        "#]],
    );
}

#[test]
fn ssa_loop_phi() {
    // The loop header needs a φ for `i` merging the pre-loop and back-edge
    // versions.
    check_java_ssa(
        "class C { void f(int n) { int i = 0; while (i < n) { i = i + 1; } } }",
        ".f",
        expect![[r#"
            bb0:
                expr e0
                write v1.1
            bb1:
            bb2:
                v1.2 = phi(bb0: v1.1, bb6: v1.3)
                read v1.2
                read v0.0
                expr e3
            bb3:
            bb4:
            bb5:
            bb6:
                read v1.2
                expr e6
                expr e7
                write v1.3
        "#]],
    );
}

#[test]
fn ssa_no_phi_straight_line() {
    // Straight-line code needs no φ-functions; each write is a fresh version.
    check_java_ssa(
        "class C { int f() { int x = 1; x = 2; return x; } }",
        ".f",
        expect![[r#"
            bb0:
                expr e0
                write v0.1
                expr e2
                write v0.2
                read v0.2
            bb1:
        "#]],
    );
}

#[test]
fn dominators_entry_dominates_all() {
    with_java(
        "class C { int f(int a) { int b; if (a > 0) b = 1; else b = 2; return b; } }",
        ".f",
        |bwsm| {
            let cfg = cfg_of(bwsm);
            let doms = Dominators::compute(&cfg);
            for (id, _) in cfg.blocks.iter() {
                if reachable_blocks(&cfg).contains(&id) {
                    assert!(
                        doms.dominates(cfg.entry, id),
                        "entry must dominate bb{id:?}"
                    );
                }
            }
            // The entry's immediate dominator is itself (reported as None).
            assert_eq!(doms.immediate_dominator(cfg.entry), None);
        },
    );
}

#[test]
fn ssa_reaching_definition_is_unique() {
    with_java(
        "class C { int f(int a) { int b; if (a > 0) b = 1; else b = 2; return b; } }",
        ".f",
        |bwsm| {
            let cfg = cfg_of(bwsm);
            let ssa = SsaForm::compute(&cfg);
            // Every read resolves to exactly one defining block (a write or φ).
            for (_, sb) in ssa.blocks.iter() {
                for op in &sb.ops {
                    if let SsaOp::Read(v, _) = op {
                        assert!(
                            reaching_definition(&ssa, *v).is_some(),
                            "read {v:?} has no reaching definition"
                        );
                    }
                }
            }
        },
    );
}

#[test]
fn ssa_rename_does_not_overflow_on_a_deep_dominator_tree() {
    // Regression test: `RenameState::rename` used to recurse one native stack
    // frame per dominator-tree level. A long chain of sequential `if`
    // statements produces a dominator chain as deep as the statement count —
    // this would overflow the stack on a sufficiently large real method
    // before the iterative rewrite. 20_000 is far beyond any real method but
    // well within what the iterative walk must handle without crashing.
    let mut src = String::from("fun f(n: Int) {\n    var x = 0\n");
    for _ in 0..20_000 {
        src.push_str("    if (n > 0) { x = x + 1 }\n");
    }
    src.push('}');

    with_kotlin(&src, "f", |bwsm| {
        let cfg = cfg_of(bwsm);
        let block_count = cfg.blocks.iter().count();
        let ssa = SsaForm::compute(&cfg);
        assert_eq!(ssa.blocks.iter().count(), block_count);
    });
}

// ── Convergence on cyclic graphs ───────────────────────────────────────────

#[test]
fn loop_analyses_terminate() {
    // A loop that assigns and reads across the back edge must converge.
    with_kotlin(
        "fun f(n: Int) { var i = 0; while (i < n) { i = i + 1 } }",
        "f",
        |bwsm| {
            let cfg = cfg_of(bwsm);
            let _ = definite_assignment(&cfg);
            let res = liveness(&cfg, |_| true);
            assert!(res.unread_locals.is_empty() && res.dead_stores.is_empty());
            assert!(cfg.blocks.len() >= 3);
        },
    );
}

// ── Cap 5: constructor-init definite assignment ─────────────────────────────

/// Build the constructor-init body CFG for the first top-level class of `src`
/// and return which of its properties (by name) are unassigned at init exit.
#[cfg(test)]
fn init_unassigned(src: &str, names: &[&str]) -> Vec<String> {
    let (db, sf) = TestDb::single_kotlin(src);
    let func = vlie_hir_queries::FunctionLoc::class_init(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(0),
    );
    let body = vlie_hir_queries::function_body(db.db(), func);
    let graph = cfg(
        &body.body,
        &body.scopes,
        &Default::default(),
        &Default::default(),
    );
    let bind = |name: &str| {
        body.body
            .bindings
            .iter()
            .find(|(_, b)| b.name.as_str() == name)
            .map(|(id, _)| id)
    };
    let candidates: Vec<_> = names.iter().filter_map(|n| bind(n)).collect();
    let unassigned = unassigned_at_exit(&graph, &candidates);
    unassigned
        .iter()
        .filter_map(|u| {
            body.body
                .bindings
                .iter()
                .find(|(id, _)| id == u)
                .map(|(_, b)| b.name.as_str().to_string())
        })
        .collect()
}

#[test]
fn init_property_without_initializer_is_unassigned() {
    // `a` is initialized; `b` has no initializer and no init-block assignment.
    let un = init_unassigned("class C {\n  val a: Int = 1\n  var b: Int\n}", &["a", "b"]);
    assert_eq!(un, ["b"], "only b is uninitialized at constructor exit");
}

#[test]
fn init_property_assigned_in_init_block_is_assigned() {
    // `b` has no initializer but is assigned in an init block on every path.
    let un = init_unassigned("class C {\n  var b: Int\n  init { b = 1 }\n}", &["b"]);
    assert!(un.is_empty(), "b is assigned in the init block: {un:?}");
}

#[test]
fn init_property_assigned_on_only_one_path_is_unassigned() {
    // Assigned only inside an `if` → not definitely assigned at exit.
    let un = init_unassigned(
        "class C {\n  var b: Int\n  init { if (cond()) { b = 1 } }\n}",
        &["b"],
    );
    assert_eq!(un, ["b"], "conditional assignment is not definite");
}

// ── Poison lattice for malformed bodies (#205) ─────────────────────────────

fn java_flow_codes(src: &str, name: &str) -> Vec<&'static str> {
    let (db, sf) = TestDb::single_java(src);
    let funcs = collect_java_functions(&db, sf);
    let (_, func) = funcs
        .iter()
        .find(|(l, _)| l.ends_with(name))
        .unwrap_or_else(|| {
            let labels: Vec<_> = funcs.iter().map(|(l, _)| l.as_str()).collect();
            panic!("function `{name}` not found in {labels:?}")
        });
    flow_diagnostics(db.db(), *func)
        .iter()
        .map(|d| d.code())
        .collect()
}

#[test]
fn definite_assignment_survives_an_unrelated_missing_expr_in_the_same_body() {
    // `1 + ;` lowers its right operand to `Expr::Missing` (a binary expr with
    // no second child node — see `lower_binary_expr`), leaving a genuine
    // `Missing` node in the body, but the CFG builder still emits a normal
    // `Write` for `y` (the initializer as a whole still lowers and is written)
    // — it never desyncs `x`'s own read/write bits. J21001 must still fire for
    // the genuine, unrelated definite-assignment violation on `x`.
    let codes = java_flow_codes(
        "class C { int f(boolean cond) { int y = 1 + ; int x; if (cond) { x = 1; } return x; } }",
        "f",
    );
    assert!(
        codes.contains(&"J21001"),
        "definite assignment must survive an unrelated Missing expr, got {codes:?}"
    );
}

#[test]
fn unreachable_code_stays_suppressed_by_a_missing_expr_in_the_same_body() {
    // J20001 is reachability-sensitive — error recovery around a trailing
    // `Missing` node can itself look unreachable — so it stays behind the
    // `clean_parse` gate even though J21001 above does not.
    let codes = java_flow_codes(
        "class C { int f() { int y = 1 + ; return 1; return 2; } }",
        "f",
    );
    assert!(
        !codes.contains(&"J20001"),
        "unreachable code must stay suppressed on a broken parse, got {codes:?}"
    );
}

/// Regression test: `lower_try` used to route a thrown exception straight to
/// `catch_blocks[0]` — the CFG's own single-target `handler` slot — leaving
/// every later catch clause with no incoming edge at all, so it always read
/// as dead code (J20001) regardless of what the try body could actually
/// throw. A dispatch block fanning out to every catch clause (`lower_try`)
/// fixes this; a second (or later) catch clause must never be reported
/// unreachable just for not being first.
#[test]
fn second_catch_clause_is_not_unreachable() {
    let codes = java_flow_codes(
        "class E1 extends Exception {} class E2 extends Exception {} \
         class C { void g() throws E1, E2 {} void f() { \
         try { g(); } catch (E1 e) {} catch (E2 e) {} } }",
        "f",
    );
    assert!(
        !codes.contains(&"J20001"),
        "a second catch clause must not read as unreachable, got {codes:?}"
    );
}

#[test]
fn switch_default_merged_with_fallthrough_labels_is_exhaustive() {
    // `case 3: case 4: default: throw …` lowers the merged label group to
    // `Pat::Or([Literal(3), Literal(4), Wild])` — the group is exhaustive as
    // soon as any alternative is irrefutable, not only when the whole arm's
    // pattern is bare `Wild`. Every arm here throws or returns, so the
    // function must not be flagged as completing normally without a value.
    let codes = java_flow_codes(
        "class C { static int f(int k) { switch (k) { \
            case 1: case 2: return 10; \
            case 3: case 4: default: throw new RuntimeException(); } } }",
        "f",
    );
    assert!(
        !codes.contains(&"J20003"),
        "an exhaustive switch (default merged into the last fallthrough group) \
         must not be flagged as missing a return, got {codes:?}"
    );
}

#[test]
fn switch_statement_break_targets_code_after_the_switch_not_exit() {
    // A bare `break;` inside a switch *statement* (no enclosing loop) must exit
    // the switch and fall to whatever follows it — not jump straight to the
    // function's exit block, which used to make the trailing `return` look
    // unreachable and the switch itself look like a normal-completion
    // fall-off (a false `J20003` on top of the false `J20001`).
    let codes = java_flow_codes(
        "class C { String f(int k) { switch (k) { \
            case 1: return \"a\"; \
            case 2: break; \
            default: break; } return \"b\"; } }",
        "f",
    );
    assert!(
        !codes.contains(&"J20001"),
        "code after a switch reached via `break;` must not be unreachable, got {codes:?}"
    );
    assert!(
        !codes.contains(&"J20003"),
        "a switch statement's `break` must not make the function look like it \
         falls off the end, got {codes:?}"
    );
}

#[test]
fn for_update_not_flagged_unreachable_when_loop_body_always_throws() {
    // `for (init; cond; update) body` desugars the update clause into an
    // ordinary trailing statement of the loop body block (`lower_for_stmt`), so
    // when `body` diverges on every path the update lands in a
    // predecessor-less block. Per JLS §14.21 `ForUpdate` is a
    // `StatementExpressionList`, not a `Statement`, so javac's "unreachable
    // statement" rule never applies to it — J20001 must not fire here (issue #327).
    let codes = java_flow_codes(
        "class C { void f() { for (int i = 0; i < 10; i++) { throw new RuntimeException(); } } }",
        "f",
    );
    assert!(
        !codes.contains(&"J20001"),
        "a for-loop's ForUpdate must never be reported unreachable, got {codes:?}"
    );
}

#[test]
fn code_after_do_while_reachable_when_body_only_exits_via_continue_or_return() {
    // JLS §14.16: an unlabeled `continue` in a `do`-`while` transfers to the
    // condition test, not back to the top of the body. `do { … if (x)
    // continue; return false; } while (cond)` desugars to `loop { body; if
    // (!cond) break }`; if `continue` wrongly targeted the top of `body`
    // (the loop's entry block, same as it would for `while`) instead of the
    // condition test, the only paths out of `body` here would be `continue`
    // and `return false` — neither reaching the condition test at all — so
    // the code after the loop would misreport as unreachable even though
    // the condition can still be evaluated and fail.
    let codes = java_flow_codes(
        "class C { boolean f(java.util.List<Object> a) { \
            do { \
                if (a.get(0) != null) { \
                    a.remove(0); \
                    continue; \
                } \
                return false; \
            } while (a.size() > 1); \
            return true; \
         } }",
        "f",
    );
    assert!(
        !codes.contains(&"J20001"),
        "code after a do-while must be reachable when the body only exits via \
         `continue` or an early return, got {codes:?}"
    );
}

#[test]
fn catch_block_reachable_when_try_body_only_reads_fields() {
    // JLS 14.21: a catch block's reachability has its own rule — a parameter of
    // `Throwable`/`Exception` or an unchecked type is reachable outright — and
    // the two ways of breaking it are J23003/J23004, never J20001. The CFG only
    // models calls, `new` and casts as throwing, so a `try` body of plain field
    // reads and assignments leaves the handler predecessor-less; lombok's
    // `JavacResolution.attrib` was reported entirely unreachable that way.
    let codes = java_flow_codes(
        "class C { void f(N env) { try { if (env.a == null) { env.a = env.b; } } catch (Throwable t) {} } }",
        "f",
    );
    assert!(
        !codes.contains(&"J20001"),
        "a catch block is never an unreachable statement, got {codes:?}"
    );
}

#[test]
fn catch_block_reachable_when_try_body_only_casts() {
    // A narrowing cast can throw `ClassCastException` at runtime just like a
    // call; when it is the only operation in a `try` body (no `Call`/`New`),
    // the catch clause must still get an exceptional edge — otherwise
    // `catch_dispatch` has no predecessor and the catch body is wrongly
    // reported entirely unreachable (issue #327).
    let codes = java_flow_codes(
        "class C { Object f(Object raw) { try { return (String) raw; } catch (ClassCastException e) { throw e; } } }",
        "f",
    );
    assert!(
        !codes.contains(&"J20001"),
        "a catch block guarding only a cast must be reachable, got {codes:?}"
    );
}

#[test]
fn mutually_exclusive_if_else_assignment_is_effectively_final() {
    // Two writes to the same local in mutually exclusive `if`/`else` branches
    // never both execute on one path, so the local is genuinely assigned once
    // per execution — effectively final per JLS §4.12.4 — even though a flat
    // write count sees two `CfgOp::Write`s (issue #327).
    let codes = java_flow_codes(
        "class C { Runnable f(boolean cond) { String s; if (cond) { s = \"a\"; } else { s = \"b\"; } return () -> { String t = s; }; } }",
        "f",
    );
    assert!(
        !codes.contains(&"J21007"),
        "a variable assigned once per path in if/else must be effectively final, got {codes:?}"
    );
}

#[test]
fn straight_line_reassignment_is_still_flagged_not_effectively_final() {
    // Guards against over-correcting the fix above: an unconditional
    // reassignment before the capture is a genuine second assignment on every
    // execution and must still be flagged.
    let codes = java_flow_codes(
        "class C { Runnable f() { int x = 1; x = 2; return () -> { int y = x; }; } }",
        "f",
    );
    assert!(
        codes.contains(&"J21007"),
        "an unconditionally reassigned captured local must still be flagged, got {codes:?}"
    );
}

#[test]
fn kotlin_nothing_call_ends_normal_flow() {
    let mut db = TestDb::new();
    let (file, _) =
        db.add_kotlin("fun stop(): Nothing = error(\"stop\")\nfun f(): Int { stop(); return 1 }");
    db.seal_workspace();
    let (_, func) = collect_kotlin_functions(&db, file)
        .into_iter()
        .find(|(name, _)| name.ends_with("f"))
        .unwrap();
    let graph = FlowBody::prepare(db.db(), func).unwrap().graph();
    let body = vlie_hir_queries::function_body(db.db(), func);
    let call = body
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, vlie_hir_queries::Expr::Call { .. }).then_some(id))
        .unwrap();
    let block = graph.expr_block_map[&call];
    assert!(matches!(
        graph.blocks[block].terminator,
        Terminator::Throw { .. }
    ));
    assert!(graph.blocks[block].dead_successor.is_some());
    assert!(!graph.completes_normally());
}

#[test]
fn kotlin_do_while_recovers_without_a_block_body() {
    for source in [
        "fun f() { do while (false); }",
        "fun f() { do println() while (false) }",
        "fun f() { do {} while () }",
    ] {
        let (db, file) = TestDb::single_kotlin(source);
        let (_, func) = collect_kotlin_functions(&db, file)[0];
        let graph = FlowBody::prepare(db.db(), func).unwrap().graph();
        assert!(graph.blocks.len() > 2);
        assert!(graph.completes_normally(), "{source}");
        assert!(flow_diagnostics(db.db(), func).is_empty(), "{source}");
    }
}

#[test]
fn kotlin_index_assignment_evaluates_target_before_value() {
    let (db, file) =
        TestDb::single_kotlin("fun f(a: IntArray, i: () -> Int, v: () -> Int) { a[i()] = v() }");
    let (_, func) = collect_kotlin_functions(&db, file)[0];
    let graph = FlowBody::prepare(db.db(), func).unwrap().graph();
    let body = vlie_hir_queries::function_body(db.db(), func);
    let calls: Vec<_> = graph.blocks[graph.entry]
        .ops
        .iter()
        .filter_map(|op| {
            let CfgOp::Expr(id) = op else { return None };
            let vlie_hir_queries::Expr::Call { method_name, .. } = &body.body.exprs[*id] else {
                return None;
            };
            Some(method_name.as_str())
        })
        .collect();
    assert_eq!(calls, ["i", "v"]);
}

#[test]
fn kotlin_nothing_calls_preserve_exceptional_and_nullable_continuations() {
    let source = r#"
fun stop(): Nothing = error("stop")
fun maybe(): Nothing? = null
fun caught(): Int { try { stop() } catch (e: Exception) {} }
fun nullable(): Int { maybe() }
"#;
    for name in ["caught", "nullable"] {
        let codes = kotlin_flow_codes(source, name);
        assert!(codes.contains(&"K20001"), "{name}: {codes:?}");
    }
}

/// A type parameter hides the builtin of its name, so a function that results
/// in one needs a `return`, and so does a function expression in it.
#[test]
fn kotlin_type_parameter_named_unit_is_no_unit_result() {
    let source = r#"
fun <Unit> parameter(): Unit {}
fun <Nothing> never(): Nothing {}
fun <Unit> nonNull(): Unit & Any {}
fun <Unit> expression() { val f = fun(): Unit {} }
fun local() { fun <Unit> inner(): Unit {} }
fun localOther() { fun <T> inner(): Unit {} }
fun nested() { fun <Unit> middle() { fun inner(): Unit {} } }
fun nestedQualified() { fun <Unit> middle() { fun inner(): kotlin.Unit {} } }
fun <T> other(): Unit {}
fun <Unit> qualified(): kotlin.Unit {}
"#;
    for (name, missing) in [
        ("parameter", true),
        ("never", true),
        ("nonNull", true),
        ("expression", true),
        ("local", true),
        ("localOther", false),
        ("nested", true),
        ("nestedQualified", false),
        ("other", false),
        ("qualified", false),
    ] {
        let codes = kotlin_flow_codes(source, name);
        assert_eq!(codes.contains(&"K20001"), missing, "{name}: {codes:?}");
    }
}

#[test]
fn nested_try_catch_finally_does_not_bypass_inner_finally() {
    // JLS 14.20.2: an exception thrown inside an inner `catch` must run the
    // inner `finally` before reaching an enclosing `catch` handler.
    let source = r#"
class C {
    void f() {
        try {
            try { g(); } catch (Exception e) { h(); } finally { k(); }
        } catch (Throwable t) {
            m();
        }
    }
    void g() {}
    void h() {}
    void k() {}
    void m() {}
}
"#;
    let (db, sf) = TestDb::single_java(source);
    let func = collect_java_functions(&db, sf)
        .into_iter()
        .find(|(n, _)| n.ends_with(".f"))
        .unwrap()
        .1;
    let bwsm = vlie_hir_queries::function_body(db.db(), func);
    let graph = vlie_cfg_queries::body_flow_graph(db.db(), func).expect("body graph");
    let find_call = |name: &str| {
        bwsm.body
            .exprs
            .iter()
            .find_map(|(id, expr)| match expr {
                vlie_hir_queries::Expr::Call { method_name, .. }
                    if method_name.as_str() == name =>
                {
                    Some(id)
                }
                _ => None,
            })
            .unwrap()
    };
    let h_expr = find_call("h");
    let k_expr = find_call("k");
    let m_expr = find_call("m");
    let h_block = *graph.expr_block_map.get(&h_expr).unwrap();
    let m_block = *graph.expr_block_map.get(&m_expr).unwrap();
    let k_blocks: Vec<_> = graph
        .expr_block_map
        .get(&k_expr)
        .into_iter()
        .copied()
        .chain(
            graph
                .expr_copy_blocks
                .get(&k_expr)
                .into_iter()
                .flatten()
                .copied(),
        )
        .collect();
    let h_exc = graph.blocks[h_block]
        .exception
        .expect("inner catch block must have an exception handler");
    assert_ne!(
        h_exc, m_block,
        "inner catch must not jump directly to outer catch bypassing inner finally"
    );
    // Walking from h_exc along normal edges must reach the exceptional copy of `k()`.
    let mut visited = rustc_hash::FxHashSet::default();
    let mut stack = vec![h_exc];
    let mut reaches_k = false;
    while let Some(b) = stack.pop() {
        if !visited.insert(b) {
            continue;
        }
        if k_blocks.contains(&b) {
            reaches_k = true;
            break;
        }
        if b == m_block {
            continue;
        }
        match &graph.blocks[b].terminator {
            Terminator::Goto(t) => stack.push(*t),
            Terminator::Branch {
                then_block,
                else_block,
                ..
            } => {
                stack.push(*then_block);
                stack.push(*else_block);
            }
            _ => {}
        }
    }
    assert!(
        reaches_k,
        "inner catch exception target must run inner finally `k()` before outer catch"
    );
}

#[test]
fn duplicated_finally_deduplicates_definite_assignment_diagnostics() {
    let source = r#"
class C {
    void f(boolean c) {
        int x;
        try {
            if (c) return;
        } finally {
            int y = x;
        }
    }
}
"#;
    let (db, sf) = TestDb::single_java(source);
    let func = collect_java_functions(&db, sf)
        .into_iter()
        .find(|(n, _)| n.ends_with(".f"))
        .unwrap()
        .1;
    let diags = flow_diagnostics(db.db(), func);
    let j21001: Vec<_> = diags.iter().filter(|d| d.kind.code() == "J21001").collect();
    assert_eq!(
        j21001.len(),
        1,
        "duplicated finally copies must emit one J21001 per source site: {j21001:?}"
    );
}

#[test]
fn malformed_empty_finally_does_not_panic() {
    let source = "class C { void f() { try {} finally } }";
    let (db, sf) = TestDb::single_java(source);
    for (_, func) in collect_java_functions(&db, sf) {
        let _ = flow_diagnostics(db.db(), func);
    }
}

#[test]
fn dot_empty_switch_arms_with_default_omits_leading_comma() {
    use la_arena::{Arena, ArenaMap};
    use rustc_hash::FxHashMap;
    use smallvec::SmallVec;
    use std::sync::Arc;

    let (db, sf) = TestDb::single_java("class C { void f() { int x = 1; } }");
    let func = collect_java_functions(&db, sf)[0].1;
    let bwsm = vlie_hir_queries::function_body(db.db(), func);
    let scrutinee = bwsm.body.exprs.iter().next().unwrap().0;
    let mut blocks = Arena::default();
    let entry = blocks.alloc(BasicBlock {
        ops: SmallVec::new(),
        terminator: Terminator::Switch {
            scrutinee,
            arms: Box::new([]),
            default: None,
        },
        exception: None,
        dead_successor: None,
    });
    let exit = blocks.alloc(BasicBlock {
        ops: SmallVec::new(),
        terminator: Terminator::Unreachable,
        exception: None,
        dead_successor: None,
    });
    blocks[entry].terminator = Terminator::Switch {
        scrutinee,
        arms: Box::new([]),
        default: Some(exit),
    };
    let graph = Cfg {
        blocks,
        entry,
        exit,
        predecessors: ArenaMap::default(),
        dead_predecessors: FxHashMap::default(),
        expr_block_map: FxHashMap::default(),
        expr_copy_blocks: FxHashMap::default(),
        locals: Arc::from([]),
        params: Box::new([]),
        declared_with_value: Arc::default(),
        switch_arm_blocks: Box::new([]),
        switch_no_result: Box::new([]),
        nested: Box::new([]),
        lambda_body: false,
        nonlocal_exits: Box::new([]),
    };
    let dump = graph.display();
    assert!(
        dump.contains("switch -> default bb1"),
        "empty arms with default must not emit a leading comma: {dump}"
    );
    assert!(!dump.contains("switch -> , default"));
}

#[test]
fn bitset_operations_are_total_on_oob_and_mismatched_widths() {
    let mut small = BitSet::new_empty(4);
    small.insert(1);
    small.insert(99);
    small.remove(99);
    assert!(!small.contains(99));
    assert!(small.contains(1));

    let mut large = BitSet::new_empty(128);
    large.insert(1);
    large.insert(100);
    small.union_with(&large);
    assert!(small.contains(1));
    assert!(!small.contains(100));

    let mut empty_wide = BitSet::new_empty(128);
    small.intersect_with(&empty_wide);
    assert!(!small.contains(1));

    empty_wide.union_with(&BitSet::new_full(4));
    assert!(empty_wide.contains(0));
    assert!(empty_wide.contains(3));
    assert!(!empty_wide.contains(4));

    // Huge width does not shift-overflow or loop forever.
    let huge = BitSet::new_empty(usize::MAX);
    assert!(!huge.contains(0));
}

#[test]
fn kotlin_safe_call_method_value_callee_reports_uninitialized() {
    let source = r#"
class A
fun f(x: A?) {
    val g: A.() -> A
    x?.g()
}
"#;
    let mut db = TestDb::new();
    let (sf, _) = db.add_kotlin(source);
    db.seal_workspace();
    let func = collect_kotlin_functions(&db, sf)
        .into_iter()
        .find(|(l, _)| l.ends_with('f'))
        .unwrap()
        .1;
    let bwsm = vlie_hir_queries::function_body(db.db(), func);
    let graph = vlie_cfg_queries::body_flow_graph(db.db(), func).expect("graph");
    let da = vlie_cfg_queries::definite_assignment(&graph);
    let g_binding = bwsm
        .body
        .bindings
        .iter()
        .find_map(|(id, b)| (b.name.as_str() == "g").then_some(id))
        .expect("local `g`");
    assert!(
        da.errors.iter().any(|u| u.binding == g_binding),
        "safe-call method selector on callable local `g` must emit CfgOp::Read and report use-before-assignment, cfg:\n{}",
        graph.display()
    );
}

#[test]
fn kotlin_tailrec_in_duplicated_finally_inside_outer_try_reports_once() {
    let source = r#"
tailrec fun f(c: Boolean) {
    try {
        try {
            if (c) return
        } finally {
            f(false)
        }
    } catch (e: Exception) {}
}
"#;
    let (db, sf) = TestDb::single_kotlin(source);
    let func = collect_kotlin_functions(&db, sf)
        .into_iter()
        .find(|(n, _)| n == "f")
        .unwrap()
        .1;
    let k11010: Vec<_> = flow_diagnostics(db.db(), func)
        .iter()
        .filter(|d| d.kind.code() == "K11010")
        .cloned()
        .collect();
    assert_eq!(
        k11010.len(),
        1,
        "tailrec call inside duplicated finally must report K11010 once: {k11010:?}"
    );
}

#[test]
fn non_exhaustive_java_switch_statement_and_kotlin_when_retain_no_match_edge() {
    // Non-exhaustive Java switch statement (`MatchJoin::Break`): the no-match
    // path reaches the post-switch block, leaving `x` unassigned and any
    // following statement reachable.
    let java_da_src =
        "class C { int f(int a) { int x; switch (a) { case 1: x = 1; break; } return x; } }";
    with_java(java_da_src, ".f", |bwsm| {
        let graph = cfg_of(bwsm);
        assert_eq!(definite_assignment(&graph).errors.len(), 1);
    });
    assert!(java_flow_codes(java_da_src, "f").contains(&"J21001"));

    let java_reach_src = "class C { int f(int a) { switch (a) { case 1: return 1; } return 2; } }";
    with_java(java_reach_src, ".f", |bwsm| {
        let graph = cfg_of(bwsm);
        assert!(unreachable_code(&graph).exprs.is_empty());
    });
    assert!(!java_flow_codes(java_reach_src, "f").contains(&"J20001"));

    let java_open_src = "class C { void f(int a) { switch (a) { case 1: return; } } }";
    with_java(java_open_src, ".f", |bwsm| {
        assert!(cfg_of(bwsm).completes_normally());
    });

    // Non-exhaustive Kotlin `when` (`MatchJoin::Normal`): the no-match path
    // reaches the post-when block for definite assignment, reachability, and
    // normal completion.
    let kt_da_src = "fun f(a: Int): Int { val x: Int; when (a) { 1 -> x = 1 }; return x }";
    with_kotlin_graph(kt_da_src, "f", |_, graph| {
        assert_eq!(definite_assignment(graph).errors.len(), 1);
    });
    assert!(kotlin_flow_codes(kt_da_src, "f").contains(&"K21001"));

    let kt_reach_src = "fun f(a: Int): Int { when (a) { 1 -> return 1 }; return 2 }";
    with_kotlin_graph(kt_reach_src, "f", |_, graph| {
        assert!(unreachable_code(graph).exprs.is_empty());
    });
    assert!(!kotlin_flow_codes(kt_reach_src, "f").contains(&"K20003"));

    let kt_open_src = "fun f(a: Int): Int { when (a) { 1 -> return 1 } }";
    with_kotlin_graph(kt_open_src, "f", |_, graph| {
        assert!(graph.completes_normally());
    });
    assert!(kotlin_flow_codes(kt_open_src, "f").contains(&"K20001"));
}

#[test]
fn captured_try_resource_caches_owner_reassignment_across_inner_bodies() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let source = r#"
class C {
    interface R { void run() throws Exception; }
    interface Res { void close(); }
    void f(Res r) {
        r = null;
        R a = new R() { public void run() throws Exception { try (r) {} } };
        R b = new R() { public void run() throws Exception { try (r) {} } };
        R c = new R() { public void run() throws Exception { try (r) {} } };
        class Local implements R {
            public void run() throws Exception { try (r) {} }
        }
    }
}
"#;
    let owner_solves = Arc::new(AtomicUsize::new(0));
    let hook_counter = Arc::clone(&owner_solves);
    let mut db = TestDb::with_event_hook(move |event| {
        if let salsa::EventKind::WillExecute { .. } = event.kind
            && format!("{event:?}").contains("reassigned_in_body")
        {
            hook_counter.fetch_add(1, Ordering::Relaxed);
        }
    });
    let (sf, _) = db.add_java(source);

    let diags = file_flow_diagnostics(db.db(), sf);
    let resource_errors = diags.iter().filter(|d| d.code() == "J21010").count();
    assert_eq!(
        resource_errors, 4,
        "all four inner bodies must report the captured resource: {diags:?}"
    );

    let outer = collect_java_functions(&db, sf)
        .into_iter()
        .find(|(name, _)| name.ends_with(".f"))
        .expect("outer method `f`")
        .1;
    let not_ef = not_effectively_final_locals(db.db(), outer);
    assert!(
        !not_ef.is_empty(),
        "reassigned parameter `r` must be reported by `not_effectively_final_locals`"
    );

    let count = owner_solves.load(Ordering::Relaxed);
    assert_eq!(
        count, 1,
        "owner `reassigned_in_body` must execute once across all 4 inner bodies and \
         `not_effectively_final_locals`, got {count}"
    );
}

/// A number of 100 or more marks what a constant keeps from running, and a
/// smaller one what some run gets to.
#[test]
fn a_constant_keeps_code_from_running_through_every_operator() {
    for body in [
        "if (!(false && b)) { i(1); } else { i(100); }",
        "if (true && (false && b)) { i(100); } i(1);",
        "if (b && false || b && (a && false)) { i(100); } i(1);",
        "if (!(b || true)) { i(100); } i(1);",
        "if (b ? false : !true) { i(100); } i(1);",
        "if (b || a && false) { i(1); } else { i(2); }",
        "boolean c = false && i(100) == b; boolean d = b && i(1) == false;",
        "int c = !(b && false) ? 1 : 100;",
        "while (b && false) { i(100); } i(1);",
        "for (; !(b || true); i(100)) { i(101); } i(1);",
        "while (b || true) { if (a) break; i(1); } i(2);",
        "do { i(1); } while (b || true); i(100);",
        "if (true) return; i(100);",
        "if (!false) { if (b) return; else throw null; } i(100);",
        "if (b && false) return; i(1);",
        "try { if (true) return; i(100); } finally { i(1); } i(101);",
        "assert true : 100; assert false : 1; i(2);",
        "Runnable r = () -> { if (false) i(100); i(1); };",
        "if (b && false) { Runnable r = () -> { Runnable s = () -> i(100); }; } i(1);",
        "try { if (b) return; } finally { Runnable r = () -> i(1); }",
    ] {
        let source = format!(
            "class C {{ boolean i(int n) {{ return true; }} void f(boolean a, boolean b) {{ {body} }} }}"
        );
        let (db, file) = TestDb::single_java(&source);
        let functions = collect_java_functions(&db, file);
        let (_, func) = functions.iter().find(|(l, _)| l.ends_with(".f")).unwrap();
        let never_run = never_run_exprs(&FlowBody::prepare(db.db(), *func).unwrap().graph());
        let lowered = vlie_hir_queries::function_body(db.db(), *func);
        let mut numbers = 0;
        for (id, expr) in lowered.body.exprs.iter() {
            if let vlie_hir_queries::Expr::Literal(literal) = expr
                && let vlie_hir_queries::LiteralKind::Int(number) = literal.kind
            {
                numbers += 1;
                assert_eq!(never_run.contains(&id), number >= 100, "{number} in {body}");
            }
        }
        assert!(numbers > 0, "{body}");
    }
}
