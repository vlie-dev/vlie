// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! JLS 14.22 for each statement kind, against the answers javac 25 gives:
//! a method whose body can complete normally needs no `return` (javac's
//! `missing.ret.stmt`), and one whose body can't makes the statement after
//! it unreachable (`unreachable.stmt`). REQ-2544 reads the answer to scope
//! pattern variables.

use vlie_hir::{Expr, FunctionLoc, Stmt, function_body};
use vlie_salsa::TestDb;

use super::*;
use crate::import_map::file_import_map;

const SOURCE: &str = r#"
class C {
    static final boolean T = true;
    static final boolean F = false;
    boolean x;
    int n;

    void exprStmt() { n++; }
    void ret() { return; }
    void thr() { throw new RuntimeException(); }
    void ifThen() { if (x) return; }
    void ifElseBoth() { if (x) return; else throw new RuntimeException(); }
    void ifElseOne() { if (x) return; else n++; }
    void ifFalse() { if (false) return; }
    void whileTrue() { while (true) { n++; } }
    void whileConst() { while (T) { n++; } }
    void whileTrueBreak() { while (true) { if (x) break; } }
    void whileTrueReturn() { while (true) { return; } }
    void whileCond() { while (x) { return; } }
    void forEver() { for (;;) { n++; } }
    void forCond() { for (int i = 0; i < n; i++) { return; } }
    void forEach(int[] a) { for (int i : a) { return; } }
    void doTrue() { do { n++; } while (true); }
    void doReturn() { do { return; } while (x); }
    void doContinue() { do { if (x) continue; return; } while (x); }
    void doBreak() { do { break; } while (true); }
    void labeledBreak() { L: { if (x) break L; return; } }
    void labeledLoop() { L: while (true) { while (true) { break L; } } }
    void innerBreak() { while (true) { while (x) { break; } } }
    void continueOuter() { L: while (true) { while (true) { continue L; } } }
    void tryReturn() { try { return; } finally { n++; } }
    void tryCatch() { try { return; } catch (RuntimeException e) { n++; } }
    void tryCatchReturn() { try { return; } catch (RuntimeException e) { return; } }
    void finallyReturn() { try { n++; } finally { return; } }
    void breakThroughAbruptFinally() { while (true) { try { break; } finally { return; } } }
    void sync() { synchronized (this) { return; } }
    void switchNoDefault() { switch (n) { case 1: return; } }
    void switchDefault() { switch (n) { case 1: return; default: throw new RuntimeException(); } }
    void switchBreak() { switch (n) { case 1: break; default: return; } }
    void switchFallsToEnd() { switch (n) { case 1: return; default: n++; } }
    void switchRules() { switch (n) { case 1 -> { return; } default -> throw new RuntimeException(); } }
    void switchRuleExpr() { switch (n) { case 1 -> n++; default -> throw new RuntimeException(); } }
    void switchPattern(Object o) { switch (o) { case String s -> { return; } case Object p -> { return; } } }
    void emptySwitch() { switch (n) { } }
    void switchNullDefault(String s) { switch (s) { case null, default -> { return; } } }
    void lambdaInsideLoop() { while (true) { Runnable r = () -> { while (true) { break; } }; } }
    void switchValueInIf() { if (n == 0) { n = switch (n) { default -> 1; }; return; } }
    void afterReturn() { return; n++; }
    void loopAfterDead() { return; while (n > 0) { } }
    void elseAfterDead() { return; if (n > 0) n++; else return; }
    void ifReturnElseNormalAfterDead() { return; if (n > 0) return; else n++; }
    void ifReturnNoElseAfterDead() { return; if (n > 0) return; }
    void switchValueInDoCondAfterDead() {
        return; do { n++; } while ((switch (n) { default -> true; }));
    }
    void deadBranches() { if (n > 0) { return; n++; } else { return; } }
    void doAfterDead() { return; do { n++; } while (n > 0); }
    void ruleAfterDead() { switch (n) { default -> { return; n++; } } }
    void switchValueAfterDead() { return; n = switch (n) { default -> 1; }; }
    void switchYieldAfterDead() { return; n = switch (n) { default -> { yield 1; } }; }
    void switchWithoutValueAfterDead() { return; n = switch (n) { default -> throw new RuntimeException(); }; }
    void switchYieldInGroupAfterDead() { return; n = switch (n) { default: yield 1; }; }
    void innerSwitchValueAfterDead() { return; n = switch (n) { default -> { n = switch (n) { default -> 1; }; throw new RuntimeException(); } }; }
    void switchYieldPastAbruptFinally() { return; n = switch (n) { default -> { try { yield 1; } finally { throw new RuntimeException(); } } }; }
    void groupAfterDead() { switch (n) { default: return; n++; } }
    void multiArmGroupAfterDead() { switch (n) { case 1: return; default: return; n++; } }
    void stmtAfterGroupAfterDead() { switch (n) { default: return; n++; } n++; }
}
"#;

/// Whether the body of `name` can complete normally, whether javac takes its
/// end as reached, and how many statements 14.22 makes unreachable.
fn method_body_reachability(name: &str) -> (bool, bool, usize) {
    let mut db = TestDb::new();
    let (sf, _) = db.add_java(SOURCE);
    db.add_java("package java.lang; public class RuntimeException { }");
    db.seal_workspace();
    let db = db.db();
    let class = vlie_def::resolve_type_id(db, "", "C").unwrap();
    let member_index = vlie_def::type_decl(db, class)
        .members(db)
        .iter()
        .find(|m| m.name.as_str() == name)
        .unwrap()
        .member_index;
    let func = FunctionLoc::of_member(
        db,
        sf.file_id(db),
        vlie_def::ItemLoc::top_level(0),
        member_index,
    );
    let bwsm = function_body(db, func);
    let fim = file_import_map(db, sf);
    let exhaustive = FxHashSet::default();
    let reach = body_reachability(db, &fim, func, &bwsm, &exhaustive);
    // Synthetic initializer bodies use the same graph projection without
    // a memo. Exercise both entry points for every statement rule.
    let synthetic = bwsm.as_ref().clone();
    assert_eq!(
        reach,
        body_reachability(db, &fim, func, &synthetic, &exhaustive),
        "cached and synthetic completion differ for {name}"
    );
    (
        reach.can_complete_normally,
        reach.reaches_end,
        reach.unreachable.len(),
    )
}

fn method_body_completes(name: &str) -> (bool, usize) {
    let (completes, _, unreachable) = method_body_reachability(name);
    (completes, unreachable)
}

fn completes(name: &str) -> bool {
    method_body_completes(name).0
}

#[test]
fn expression_statements_and_jumps() {
    assert!(completes("exprStmt"));
    assert!(!completes("ret"));
    assert!(!completes("thr"));
}

#[test]
fn if_statements_ignore_their_condition() {
    assert!(completes("ifThen"));
    assert!(!completes("ifElseBoth"));
    assert!(completes("ifElseOne"));
    assert!(completes("ifFalse"));
}

#[test]
fn while_loops_read_a_constant_condition() {
    assert!(!completes("whileTrue"));
    assert!(!completes("whileConst"));
    assert!(completes("whileTrueBreak"));
    assert!(!completes("whileTrueReturn"));
    assert!(completes("whileCond"));
}

#[test]
fn for_loops() {
    assert!(!completes("forEver"));
    assert!(completes("forCond"));
    assert!(completes("forEach"));
}

#[test]
fn do_loops_reach_their_condition_by_the_body_or_a_continue() {
    assert!(!completes("doTrue"));
    assert!(!completes("doReturn"));
    assert!(completes("doContinue"));
    assert!(completes("doBreak"));
}

#[test]
fn breaks_find_their_target() {
    assert!(completes("labeledBreak"));
    assert!(completes("labeledLoop"));
    assert!(!completes("innerBreak"));
    assert!(!completes("continueOuter"));
}

#[test]
fn try_statements_respect_finally() {
    assert!(!completes("tryReturn"));
    assert!(completes("tryCatch"));
    assert!(!completes("tryCatchReturn"));
    assert!(!completes("finallyReturn"));
    // The `break` never leaves the loop, because the `finally` returns.
    assert!(!completes("breakThroughAbruptFinally"));
}

#[test]
fn synchronized_statements() {
    assert!(!completes("sync"));
}

#[test]
fn switch_statements() {
    assert!(completes("switchNoDefault"));
    assert!(!completes("switchDefault"));
    assert!(completes("switchBreak"));
    assert!(completes("switchFallsToEnd"));
    assert!(!completes("switchRules"));
    assert!(completes("switchRuleExpr"));
    assert!(!completes("switchPattern"));
    assert!(completes("emptySwitch"));
}

/// The structural graph supplies the combined default case, the lexical
/// boundary of a Java lambda, and the absence of an ordinary if's else.
#[test]
fn shared_graph_regions_keep_java_statement_rules() {
    assert!(!completes("switchNullDefault"));
    assert!(!completes("lambdaInsideLoop"));
    assert!(completes("switchValueInIf"));
}

#[test]
fn a_statement_after_a_return_is_unreachable() {
    assert_eq!(method_body_completes("afterReturn"), (false, 1));
    assert_eq!(method_body_completes("ret"), (false, 0));
}

/// A loop's own `break` is what JLS 6.3.2.3 reads; one targeting an inner
/// loop isn't.
#[test]
fn a_loop_breaks_to_itself_only_by_its_own_break() {
    let mut db = TestDb::new();
    let (sf, _) = db.add_java(SOURCE);
    db.seal_workspace();
    let db = db.db();
    let class = vlie_def::resolve_type_id(db, "", "C").unwrap();
    let loop_of = |name: &str| {
        let member_index = vlie_def::type_decl(db, class)
            .members(db)
            .iter()
            .find(|m| m.name.as_str() == name)
            .unwrap()
            .member_index;
        let func = FunctionLoc::of_member(
            db,
            sf.file_id(db),
            vlie_def::ItemLoc::top_level(0),
            member_index,
        );
        let bwsm = function_body(db, func);
        let fim = file_import_map(db, sf);
        let Some(root) = bwsm.body.body_expr else {
            panic!("{name} has a body");
        };
        let Expr::Block { stmts, .. } = &bwsm.body.exprs[root] else {
            panic!("{name}'s body is a block");
        };
        let Stmt::Expr(first) = &bwsm.body.stmts[stmts[0]] else {
            panic!("{name} starts with a statement");
        };
        let result = completion(db, &fim, func, &bwsm, *first);
        let synthetic = bwsm.as_ref().clone();
        assert_eq!(result, completion(db, &fim, func, &synthetic, *first));
        result
    };
    assert!(loop_of("whileTrueBreak").breaks_to_itself);
    assert!(!loop_of("innerBreak").breaks_to_itself);
    assert!(!loop_of("whileCond").breaks_to_itself);
}

/// The statements walked to judge a method of `depth` nested `finally`
/// blocks that can't complete, and how many of them javac's liveness
/// reports.
fn nested_finally_work(depth: usize) -> (usize, usize) {
    let open = "try { } finally { ".repeat(depth);
    let close = " }".repeat(depth);
    let source = format!("class C {{ void f() {{ {open}return;{close} }} }}");
    let (mut db, file) = TestDb::single_java(&source);
    db.seal_workspace();
    let db = db.db();
    // The default constructor is the other body.
    let func = FunctionLoc::of_member(db, file.file_id(db), vlie_def::ItemLoc::top_level(0), 0);
    let bwsm = function_body(db, func);
    let fim = file_import_map(db, file);
    reader::tests::STATEMENTS_READ.set(0);
    let walks = body_walks(db, &fim, func, &bwsm, &FxHashSet::default());
    (
        reader::tests::STATEMENTS_READ.get(),
        walks.body.abrupt_finallies.len(),
    )
}

#[test]
fn nested_abrupt_finallies_are_walked_once_per_judgement() {
    for depth in [4, 8, 16] {
        // Each level holds one statement and the innermost one more; the
        // strict walk and javac's each visit them once.
        assert_eq!(nested_finally_work(depth), (2 * (depth + 1), depth));
    }
}

/// javac asks for a missing `return` past a statement it reports as
/// unreachable only when a later statement starts a path of its own.
#[test]
fn the_end_is_reached_past_dead_code_only_by_a_new_path() {
    for name in [
        "loopAfterDead",
        "ruleAfterDead",
        "switchValueAfterDead",
        "switchYieldAfterDead",
        "switchYieldInGroupAfterDead",
    ] {
        assert_eq!(method_body_reachability(name), (false, true, 1), "{name}");
    }
    for name in [
        "afterReturn",
        "elseAfterDead",
        "deadBranches",
        "doAfterDead",
        "groupAfterDead",
        "switchWithoutValueAfterDead",
        "innerSwitchValueAfterDead",
        "switchYieldPastAbruptFinally",
    ] {
        assert_eq!(method_body_reachability(name), (false, false, 1), "{name}");
    }
    assert_eq!(method_body_reachability("exprStmt"), (true, true, 0));
}

#[test]
fn dead_code_if_matches_javac_visit_if_liveness() {
    assert_eq!(
        method_body_reachability("elseAfterDead"),
        (false, false, 1),
        "elseAfterDead"
    );
    for name in [
        "ifReturnElseNormalAfterDead",
        "ifReturnNoElseAfterDead",
        "switchValueInDoCondAfterDead",
    ] {
        assert_eq!(method_body_reachability(name), (false, true, 1), "{name}");
    }
}

#[test]
fn colon_form_switch_group_is_not_treated_as_switch_rule_and_preserves_recovery() {
    let mut db = TestDb::new();
    let (sf, _) = db.add_java(SOURCE);
    db.add_java("package java.lang; public class RuntimeException { }");
    db.seal_workspace();
    let db = db.db();
    let class = vlie_def::resolve_type_id(db, "", "C").unwrap();
    let fim = file_import_map(db, sf);
    let exhaustive = FxHashSet::default();

    let inspect = |name: &str| {
        let member_index = vlie_def::type_decl(db, class)
            .members(db)
            .iter()
            .find(|m| m.name.as_str() == name)
            .unwrap()
            .member_index;
        let func = FunctionLoc::of_member(
            db,
            sf.file_id(db),
            vlie_def::ItemLoc::top_level(0),
            member_index,
        );
        let bwsm = function_body(db, func);
        let graph = graph_for_body(db, func, &bwsm);
        let arm_has_source: Vec<bool> = graph
            .controls()
            .filter_map(|(_, control)| match control {
                FlowControl::Match { arms, .. } => Some(arms),
                _ => None,
            })
            .flat_map(|arms| arms.iter())
            .map(|arm| {
                bwsm.source_map
                    .expr_source(arm.body)
                    .is_some_and(Option::is_some)
            })
            .collect();
        let reach = body_reachability(db, &fim, func, &bwsm, &exhaustive);
        let ends_alive = body_ends_alive(db, &fim, func, &bwsm, &exhaustive);
        (arm_has_source, reach, ends_alive)
    };

    // Colon-form switch groups must NOT carry an `expr_source` CST pointer,
    // so `CompletionReader::is_switch_rule` treats them as groups and
    // preserves `Liveness::Recovery` instead of promoting it to `Alive`.
    for name in ["groupAfterDead", "multiArmGroupAfterDead"] {
        let (arm_has_source, reach, ends_alive) = inspect(name);
        assert!(
            !arm_has_source.is_empty() && arm_has_source.iter().all(|&has| !has),
            "{name}: colon-form switch group arm must not be classified as a switch rule, got {arm_has_source:?}"
        );
        assert!(!reach.can_complete_normally, "{name}");
        assert!(
            !reach.reaches_end,
            "{name}: colon-form switch group must preserve Recovery rather than promoting to Alive"
        );
        assert!(
            ends_alive,
            "{name}: revived dead code ends in Recovery, not Dead"
        );
        assert_eq!(reach.unreachable.len(), 1, "{name}");
        assert_eq!(reach.reported_unreachable.len(), 1, "{name}");
    }

    // A statement following a colon-form switch whose group ended in Recovery
    // is strictly unreachable (2 total) but not re-reported by javac (1
    // reported), and the method still ends in Recovery (`reaches_end == false`).
    let (arm_has_source, reach, ends_alive) = inspect("stmtAfterGroupAfterDead");
    assert_eq!(arm_has_source, vec![false]);
    assert!(!reach.can_complete_normally);
    assert!(!reach.reaches_end);
    assert!(ends_alive);
    assert_eq!(reach.unreachable.len(), 2);
    assert_eq!(reach.reported_unreachable.len(), 1);

    // Positive control: an arrow-form switch rule DOES carry an `expr_source`
    // and promotes revived dead code to `Liveness::Alive` (`reaches_end == true`).
    let (rule_has_source, rule_reach, rule_ends_alive) = inspect("ruleAfterDead");
    assert_eq!(rule_has_source, vec![true]);
    assert!(!rule_reach.can_complete_normally);
    assert!(rule_reach.reaches_end);
    assert!(rule_ends_alive);
    assert_eq!(rule_reach.unreachable.len(), 1);
    assert_eq!(rule_reach.reported_unreachable.len(), 1);
}
