// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Edge-case public-API tests for Java flow diagnostics in
//! `vlie_cfg_queries::flow_diagnostics` and `file_flow_diagnostics`.

use std::collections::{BTreeMap, BTreeSet};

use vlie_cfg_queries::{file_flow_diagnostics, flow_diagnostics};
use vlie_diagnostics::{Diagnostic, DiagnosticKind, Severity};
use vlie_gold::hir::collect_java_functions;
use vlie_salsa::{DiagnosticsConfig, TestDb};

fn java_file_diags(source: &str) -> Vec<Diagnostic> {
    let (mut db, file) = TestDb::single_java(source);
    db.seal_workspace();
    file_flow_diagnostics(db.db(), file).to_vec()
}

fn java_file_diags_with_enabled(source: &str, enabled: &[DiagnosticKind]) -> Vec<Diagnostic> {
    let (mut db, file) = TestDb::single_java(source);
    let levels = enabled
        .iter()
        .map(|k| (k.code().to_string(), Severity::Warning))
        .collect();
    let config = DiagnosticsConfig::builder(
        BTreeSet::new(),
        BTreeSet::new(),
        levels,
        BTreeMap::new(),
        true,
        None,
        None,
    )
    .new(db.db());
    db.db_mut().set_diagnostics_config(config);
    db.seal_workspace();
    file_flow_diagnostics(db.db(), file).to_vec()
}

fn kinds(diags: &[Diagnostic]) -> Vec<DiagnosticKind> {
    diags.iter().map(|d| d.kind).collect()
}

fn slices<'a>(source: &'a str, diags: &[Diagnostic], kind: DiagnosticKind) -> Vec<&'a str> {
    diags
        .iter()
        .filter(|d| d.kind == kind)
        .map(|d| source[usize::from(d.range.start())..usize::from(d.range.end())].trim())
        .collect()
}

#[test]
fn java_final_reassignment_distinguishes_parameter_initialized_branch_and_loop() {
    let src = r#"
class FinalCases {
    void singleCatchFinal() {
        try {
            throw new RuntimeException();
        } catch (final RuntimeException e) {
            e = null;
        }
    }

    void multiCatch() {
        try {
            throw new RuntimeException();
        } catch (IllegalArgumentException | IllegalStateException e) {
            e = null;
        }
    }

    void finalParam(final int p) {
        p = 2;
    }

    void initFinal() {
        final int x = 1;
        x = 2;
    }

    void branchFinal(boolean c) {
        final int y;
        if (c) y = 1;
        y = 2;
    }

    void loopFinal(boolean c) {
        final int z;
        while (c) { z = 1; }
    }
}
"#;
    let (mut db, sf) = TestDb::single_java(src);
    db.seal_workspace();
    let funcs = collect_java_functions(&db, sf);
    let by_name = |suffix: &str| {
        funcs
            .iter()
            .find(|(l, _)| l.ends_with(suffix))
            .unwrap_or_else(|| panic!("missing {suffix}"))
            .1
    };

    assert_eq!(
        kinds(&flow_diagnostics(db.db(), by_name(".finalParam"))),
        vec![DiagnosticKind::FinalParameterAssignment]
    );
    assert_eq!(
        kinds(&flow_diagnostics(db.db(), by_name(".initFinal"))),
        vec![DiagnosticKind::AssignmentToFinal]
    );
    assert_eq!(
        kinds(&flow_diagnostics(db.db(), by_name(".branchFinal"))),
        vec![DiagnosticKind::FinalVariableMightAlreadyBeAssigned]
    );
    assert_eq!(
        kinds(&flow_diagnostics(db.db(), by_name(".loopFinal"))),
        vec![DiagnosticKind::FinalVariableAssignedInLoop]
    );
    assert_eq!(
        kinds(&flow_diagnostics(db.db(), by_name(".singleCatchFinal"))),
        vec![DiagnosticKind::FinalParameterAssignment]
    );
    assert_eq!(
        kinds(&flow_diagnostics(db.db(), by_name(".multiCatch"))),
        vec![DiagnosticKind::AssignmentToFinal]
    );
}

#[test]
fn java_lambda_and_switch_guard_captures_cover_effectively_final_boundaries() {
    let src = r#"
interface Fn { int apply(); }
class Captures {
    void ok(boolean b) {
        final int a = 1;
        int eff;
        if (b) eff = 2; else eff = 3;
        Fn f = () -> a + eff;
        int v = switch ((Object) "x") {
            case String s when s.length() > eff -> 1;
            default -> 0;
        };
        f.apply();
        int u = v;
    }

    void bad(boolean b, Object o) {
        int mut = 1;
        mut = 2;
        Fn f = () -> mut;
        int guardMut = 0;
        guardMut++;
        int v = switch (o) {
            case String s when s.length() > guardMut -> 1;
            default -> 0;
        };
        int uninit;
        if (b) uninit = 1;
        Fn g = () -> uninit;
        f.apply();
        g.apply();
        int u = v;
    }
}
"#;
    let (mut db, sf) = TestDb::single_java(src);
    db.seal_workspace();
    let funcs = collect_java_functions(&db, sf);
    let ok_fn = funcs
        .iter()
        .find(|(l, _)| l.ends_with(".ok"))
        .expect("ok")
        .1;
    let bad_fn = funcs
        .iter()
        .find(|(l, _)| l.ends_with(".bad"))
        .expect("bad")
        .1;

    assert!(flow_diagnostics(db.db(), ok_fn).is_empty());
    let bad_diags = flow_diagnostics(db.db(), bad_fn);
    let capture_hits = slices(src, &bad_diags, DiagnosticKind::NonEffectivelyFinalCapture);
    assert_eq!(capture_hits, vec!["mut", "guardMut"]);
    let uninit_hits = slices(
        src,
        &bad_diags,
        DiagnosticKind::VariableMightNotBeInitialized,
    );
    assert_eq!(uninit_hits, vec!["uninit"]);
}

#[test]
fn java_anonymous_and_local_classes_report_non_effectively_final_captures() {
    let src = r#"
interface RunnableLike { void run(); }
class Outer {
    void f(int p) {
        int mut = 0;
        mut += 1;
        int ok = 5;
        RunnableLike r = new RunnableLike() {
            public void run() {
                int x = mut + ok;
            }
        };
        class Local {
            int read() { return mut + ok; }
        }
        p = 2;
        RunnableLike r2 = new RunnableLike() {
            public void run() { int y = p; }
        };
        r.run();
        r2.run();
        new Local().read();
    }
}
"#;
    let diags = java_file_diags(src);
    let capture_hits = slices(src, &diags, DiagnosticKind::NonEffectivelyFinalCapture);
    assert_eq!(capture_hits, vec!["mut", "p"]);
}

#[test]
fn java_switch_expression_yield_and_missing_return_interactions() {
    let src = r#"
class YieldFlow {
    int exhaustiveSwitchExpr(int n) {
        return switch (n) {
            case 1 -> {
                int x = 10;
                yield x;
            }
            case 2 -> throw new RuntimeException();
            default -> {
                if (n > 0) {
                    yield 1;
                } else {
                    yield 2;
                }
            }
        };
    }

    int unreachableAfterYield(int n) {
        return switch (n) {
            case 1 -> {
                yield 1;
                int dead = 2;
            }
            default -> 0;
        };
    }

    int missingReturnAfterSwitchStmt(int n) {
        switch (n) {
            case 1: return 1;
            case 2: return 2;
        }
    }

    int completeReturnAfterSwitchStmtWithDefault(int n) {
        switch (n) {
            case 1: return 1;
            default: return 2;
        }
    }
}
"#;
    let (mut db, sf) = TestDb::single_java(src);
    db.seal_workspace();
    let funcs = collect_java_functions(&db, sf);
    let by_name = |suffix: &str| {
        funcs
            .iter()
            .find(|(l, _)| l.ends_with(suffix))
            .unwrap_or_else(|| panic!("missing {suffix}"))
            .1
    };

    assert!(flow_diagnostics(db.db(), by_name(".exhaustiveSwitchExpr")).is_empty());
    assert_eq!(
        kinds(&flow_diagnostics(
            db.db(),
            by_name(".unreachableAfterYield")
        )),
        vec![DiagnosticKind::UnreachableStatement]
    );
    assert_eq!(
        kinds(&flow_diagnostics(
            db.db(),
            by_name(".missingReturnAfterSwitchStmt")
        )),
        vec![DiagnosticKind::MissingReturnStatement]
    );
    assert!(
        flow_diagnostics(
            db.db(),
            by_name(".completeReturnAfterSwitchStmtWithDefault")
        )
        .is_empty()
    );
}

#[test]
fn java_finally_abrupt_completion_and_labeled_breaks() {
    let src = r#"
class FinallyCases {
    int returnsInFinally() {
        try {
            return 1;
        } finally {
            return 2;
        }
    }

    void breaksInFinally(boolean c) {
        outer:
        while (c) {
            try {
                if (c) break outer;
            } finally {
                break outer;
            }
        }
    }

    void continuesInFinally(boolean c) {
        loop:
        for (int i = 0; i < 3; i++) {
            try {
                if (c) continue loop;
            } finally {
                continue loop;
            }
        }
    }

    void normalFinally(boolean c) {
        try {
            if (c) throw new RuntimeException();
        } finally {
            int cleanup = 1;
        }
    }
}
"#;
    let diags = java_file_diags_with_enabled(src, &[DiagnosticKind::FinallyCannotComplete]);
    let finally_hits: Vec<_> = diags
        .iter()
        .filter(|d| d.kind == DiagnosticKind::FinallyCannotComplete)
        .collect();
    assert_eq!(
        finally_hits.len(),
        3,
        "expected 3 FinallyCannotComplete diagnostics, got {diags:?}"
    );
}

#[test]
fn java_constant_condition_loops_and_if_false_definite_assignment() {
    let src = r#"
class ConstantConditions {
    int whileTrueNoBreak() {
        while (true) {}
    }

    int whileTrueDeadAfter() {
        while (true) {}
        return 1;
    }

    int whileFalseDeadBody() {
        while (false) {
            int x = 1;
        }
        return 0;
    }

    int ifFalseAllowsUnreachableBranch() {
        int x;
        if (false) {
            x = 1;
        } else {
            x = 2;
        }
        return x;
    }

    int constantFoldedBoolean() {
        final boolean ALWAYS = true;
        while (ALWAYS) {}
    }

    int constantFoldedFalseLoop() {
        final boolean NEVER = false;
        while (NEVER) {
            int dead = 1;
        }
        return 0;
    }
}
"#;
    let (mut db, sf) = TestDb::single_java(src);
    db.seal_workspace();
    let funcs = collect_java_functions(&db, sf);
    let by_name = |suffix: &str| {
        funcs
            .iter()
            .find(|(l, _)| l.ends_with(suffix))
            .unwrap_or_else(|| panic!("missing {suffix}"))
            .1
    };

    assert!(flow_diagnostics(db.db(), by_name(".whileTrueNoBreak")).is_empty());
    assert_eq!(
        kinds(&flow_diagnostics(db.db(), by_name(".whileTrueDeadAfter"))),
        vec![DiagnosticKind::UnreachableStatement]
    );
    assert_eq!(
        kinds(&flow_diagnostics(db.db(), by_name(".whileFalseDeadBody"))),
        vec![DiagnosticKind::UnreachableStatement]
    );
    assert!(flow_diagnostics(db.db(), by_name(".ifFalseAllowsUnreachableBranch")).is_empty());
    assert!(flow_diagnostics(db.db(), by_name(".constantFoldedBoolean")).is_empty());
    assert_eq!(
        kinds(&flow_diagnostics(
            db.db(),
            by_name(".constantFoldedFalseLoop")
        )),
        vec![DiagnosticKind::UnreachableStatement]
    );
}

#[test]
fn java_boolean_short_circuit_definite_assignment_and_unassignment() {
    let src = r#"
class BooleanDA {
    int andShortCircuit(boolean a) {
        int x;
        if (a && (x = 1) > 0) {
            return x;
        }
        return 0;
    }

    int orShortCircuit(boolean a) {
        int x;
        if (a || (x = 1) > 0) {
            return 0;
        }
        return x;
    }

    int ternaryBothBranches(boolean a) {
        int x;
        int y = a ? (x = 1) : (x = 2);
        return x + y;
    }

    int negatedCondition(boolean a) {
        int x;
        if (!(a || (x = 1) > 0)) {
            return x;
        }
        return 0;
    }

    int missingOnElse(boolean a) {
        int x;
        if (a && (x = 1) > 0) {
            return x;
        } else {
            return x;
        }
    }
}
"#;
    let (mut db, sf) = TestDb::single_java(src);
    db.seal_workspace();
    let funcs = collect_java_functions(&db, sf);
    let by_name = |suffix: &str| {
        funcs
            .iter()
            .find(|(l, _)| l.ends_with(suffix))
            .unwrap_or_else(|| panic!("missing {suffix}"))
            .1
    };

    assert!(flow_diagnostics(db.db(), by_name(".andShortCircuit")).is_empty());
    assert!(flow_diagnostics(db.db(), by_name(".orShortCircuit")).is_empty());
    assert!(flow_diagnostics(db.db(), by_name(".ternaryBothBranches")).is_empty());
    assert!(flow_diagnostics(db.db(), by_name(".negatedCondition")).is_empty());
    assert_eq!(
        kinds(&flow_diagnostics(db.db(), by_name(".missingOnElse"))),
        vec![DiagnosticKind::VariableMightNotBeInitialized]
    );
}
