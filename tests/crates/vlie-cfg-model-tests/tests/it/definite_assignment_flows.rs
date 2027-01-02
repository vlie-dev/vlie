// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! End-to-end definite assignment, finality, effective finality, and
//! normal-completion tests over lowered Java and Kotlin CFGs built through
//! `vlie_cfg_model::builder::{cfg, cfg_with_flow, kotlin_cfg}`.

use rustc_hash::FxHashSet;
use vlie_binary_declarations::InvocationKind;
use vlie_cfg_model::builder::KotlinInputs;
use vlie_cfg_model::definite_assignment::{
    FinalViolation, FinalWrite, UseBeforeAssignment, definite_assignment,
    definite_assignment_with_lambdas, definite_assignment_with_lambdas_by_graph,
    final_write_violations, kotlin_reassignments, not_effectively_final,
    partly_assigned_at_normal_completion, solve_definite_assignment_with_lambdas,
    unassigned_at_normal_completion,
};
use vlie_cfg_model::{BitSet, Cfg, SwitchCoverage};
use vlie_hir_queries::flow::{FlowSkeleton, flow_skeleton};
use vlie_hir_queries::{
    BindingId, BodyOwner, BodyWithSourceMap, Expr, ExprId, ExprTypeMap, InferenceExtras,
    InferenceResult, Literal, LiteralKind, Pat, SparseMap, Stmt, file_functions, function_body,
};
use vlie_name_resolution::constant::BodyConstants;
use vlie_salsa::TestDb;

use crate::support::{
    binding_name_set, binding_named, java_cfg, java_cfg_with_infer, kotlin_cfg_default,
    kotlin_cfg_with, sorted_binding_names, with_java, with_java_skeleton, with_kotlin_skeleton,
};

fn is_immutable<'db>(bwsm: &BodyWithSourceMap<'db>, b: BindingId<'db>) -> bool {
    !bwsm.body.bindings[b].is_mutable
}

fn violation_rank(v: FinalViolation) -> u8 {
    match v {
        FinalViolation::Param => 0,
        FinalViolation::Initialized => 1,
        FinalViolation::MightAlreadyBeAssigned => 2,
        FinalViolation::AssignedInLoop => 3,
    }
}

fn da_names<'db>(bwsm: &BodyWithSourceMap<'db>, g: &Cfg<'db>) -> Vec<String> {
    sorted_binding_names(
        bwsm,
        definite_assignment(g).errors.into_iter().map(|e| e.binding),
    )
}

fn final_summary<'db>(
    bwsm: &BodyWithSourceMap<'db>,
    g: &Cfg<'db>,
) -> Vec<(String, FinalViolation)> {
    let mut out: Vec<_> = final_write_violations(g, |b| is_immutable(bwsm, b))
        .into_iter()
        .map(|w| (bwsm.body.bindings[w.binding].name.to_string(), w.violation))
        .collect();
    out.sort_by(|(a, va), (b, vb)| {
        a.cmp(b)
            .then_with(|| violation_rank(*va).cmp(&violation_rank(*vb)))
    });
    out
}

fn kt_reassignment_names<'db>(bwsm: &BodyWithSourceMap<'db>, g: &Cfg<'db>) -> Vec<String> {
    let writes = kotlin_reassignments(g, |b| is_immutable(bwsm, b));
    sorted_binding_names(bwsm, writes.into_iter().map(|(b, _)| b))
}

fn assigned_names<'db>(bwsm: &BodyWithSourceMap<'db>, g: &Cfg<'db>, bits: &BitSet) -> Vec<String> {
    let iter = g
        .locals
        .iter()
        .enumerate()
        .filter_map(|(i, &b)| bits.contains(i).then_some(b));
    sorted_binding_names(bwsm, iter)
}

fn let_init<'db>(bwsm: &BodyWithSourceMap<'db>, name: &str) -> ExprId<'db> {
    let target = binding_named(bwsm, name);
    bwsm.body
        .stmts
        .iter()
        .find_map(|(_, stmt)| {
            let Stmt::Let {
                pat,
                initializer: Some(init),
                ..
            } = stmt
            else {
                return None;
            };
            matches!(bwsm.body.pats[*pat], Pat::Bind { binding, .. } if binding == target)
                .then_some(*init)
        })
        .unwrap_or_else(|| panic!("initializer for `{name}` not found"))
}

fn find_int_assign<'db>(bwsm: &BodyWithSourceMap<'db>, value: i64) -> ExprId<'db> {
    bwsm.body
        .exprs
        .iter()
        .find_map(|(id, expr)| {
            let Expr::Assign { value: rhs, .. } = expr else {
                return None;
            };
            matches!(
                bwsm.body.exprs[*rhs],
                Expr::Literal(Literal { kind: LiteralKind::Int(n) }) if n == value
            )
            .then_some(id)
        })
        .unwrap_or_else(|| panic!("assignment of `{value}` not found"))
}

fn find_call<'db>(bwsm: &BodyWithSourceMap<'db>, name: &str) -> ExprId<'db> {
    bwsm.body
        .exprs
        .iter()
        .find_map(|(id, e)| {
            matches!(e, Expr::Call { method_name, .. } if method_name == name).then_some(id)
        })
        .unwrap_or_else(|| panic!("call `{name}` not found"))
}

fn lambda_of_call<'db>(bwsm: &BodyWithSourceMap<'db>, call_name: &str) -> ExprId<'db> {
    let Expr::Call { args, .. } = &bwsm.body.exprs[find_call(bwsm, call_name)] else {
        panic!("expected Expr::Call for `{call_name}`");
    };
    args.iter()
        .copied()
        .find(|&arg| matches!(bwsm.body.exprs[arg], Expr::Lambda { .. }))
        .unwrap_or_else(|| panic!("no lambda argument on `{call_name}`"))
}

fn infer_callback<'db>(lam: ExprId<'db>, kind: InvocationKind) -> InferenceResult<'db> {
    let extras = InferenceExtras {
        lambda_invocations: SparseMap::from_entries(vec![(lam, Some(kind))]),
        lambda_outcomes: SparseMap::from_entries(vec![(lam, true)]),
        ..InferenceExtras::default()
    };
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

fn with_kotlin_class_init<R>(
    src: &str,
    f: impl for<'db> FnOnce(&BodyWithSourceMap<'db>, &FlowSkeleton<'db>) -> R,
) -> R {
    let (mut db, sf) = TestDb::single_kotlin(src);
    db.seal_workspace();
    let func = file_functions(db.db(), sf)
        .into_iter()
        .find(|&func| func.owner(db.db()) == BodyOwner::ClassInit)
        .expect("Kotlin ClassInit body not found");
    f(&function_body(db.db(), func), &flow_skeleton(db.db(), func))
}

fn assert_da_at<'db>(
    bwsm: &BodyWithSourceMap<'db>,
    g: &Cfg<'db>,
    var: &str,
    init_var: &str,
    ctx: &str,
) {
    let err = UseBeforeAssignment {
        binding: binding_named(bwsm, var),
        use_expr: let_init(bwsm, init_var),
    };
    assert_eq!(definite_assignment(g).errors, vec![err], "{ctx}");
}

fn assert_might_be_assigned<'db>(
    bwsm: &BodyWithSourceMap<'db>,
    g: &Cfg<'db>,
    var: &str,
    rhs: i64,
    allow_copies: bool,
) {
    let expected = FinalWrite {
        binding: binding_named(bwsm, var),
        write_expr: find_int_assign(bwsm, rhs),
        violation: FinalViolation::MightAlreadyBeAssigned,
    };
    let violations = final_write_violations(g, |b| is_immutable(bwsm, b));
    if allow_copies {
        assert!(!violations.is_empty() && violations.iter().all(|w| *w == expected));
    } else {
        assert_eq!(violations, vec![expected]);
    }
}

fn assert_kt_reassign<'db>(bwsm: &BodyWithSourceMap<'db>, g: &Cfg<'db>, var: &str, rhs: i64) {
    let expected = (binding_named(bwsm, var), find_int_assign(bwsm, rhs));
    assert_eq!(
        kotlin_reassignments(g, |b| is_immutable(bwsm, b)),
        vec![expected]
    );
}

fn assert_normal_completion<'db>(
    bwsm: &BodyWithSourceMap<'db>,
    g: &Cfg<'db>,
    cands: &[BindingId<'db>],
    unassigned: &[&str],
    partly: &[&str],
) {
    assert_eq!(
        sorted_binding_names(bwsm, unassigned_at_normal_completion(g, cands)),
        unassigned
    );
    assert_eq!(
        sorted_binding_names(bwsm, partly_assigned_at_normal_completion(g, cands)),
        partly
    );
}

// 1. Java JLS 16.1.2-16.1.5 boolean short-circuit conditional assignment

#[test]
fn java_short_circuit_and_or_not_preserve_taken_branch_assignment() {
    let split_cases = [
        ("and_rhs", "a && (x = 1) > 0", "s"),
        ("or_rhs", "a || (x = 1) > 0", "r"),
        ("not_or", "!(a || (x = 1) > 0)", "s"),
        ("not_and", "!(a && (x = 1) > 0)", "r"),
    ];
    for (label, cond, bad_init) in split_cases {
        let src = format!(
            "class C {{ void f(boolean a) {{ int x; \
             if ({cond}) {{ int r = x; }} else {{ int s = x; }} }} }}"
        );
        with_java(&src, "f", |bwsm| {
            assert_da_at(bwsm, &java_cfg(bwsm), "x", bad_init, label);
        });
    }

    let and_lhs = "class C { int f(boolean a) { int x; \
                   if ((x = 1) > 0 && a) { int r = x; } else { int s = x; } return x; } }";
    with_java(and_lhs, "f", |bwsm| {
        assert!(definite_assignment(&java_cfg(bwsm)).errors.is_empty());
    });

    let or_val = "class C { int f(boolean a) { int x; boolean v = a || (x = 1) > 0; return x; } }";
    with_java(or_val, "f", |bwsm| {
        assert_eq!(da_names(bwsm, &java_cfg(bwsm)), vec!["x"]);
    });

    for src in [
        "class C { void f() { final int x; if ((x = 1) > 0 && (x = 2) > 0) {} } }",
        "class C { void f(boolean a) { final int x; if ((a && (x = 1) > 0) || (x = 2) > 0) {} } }",
    ] {
        with_java(src, "f", |bwsm| {
            assert_might_be_assigned(bwsm, &java_cfg(bwsm), "x", 2, false);
        });
    }
}

#[test]
fn java_ternary_and_nested_boolean_conditions_follow_jls_16_1_5() {
    let ternary_both = "class C { int f(boolean c) { final int x; \
                        if (c ? (x = 1) > 0 : (x = 2) > 0) { int r = x; } \
                        else { int s = x; } return x; } }";
    with_java(ternary_both, "f", |bwsm| {
        let g = java_cfg(bwsm);
        assert!(definite_assignment(&g).errors.is_empty());
        assert!(final_write_violations(&g, |b| is_immutable(bwsm, b)).is_empty());
    });

    let nested_cases = [
        ("ternary_asym", "c ? (x = 1) > 0 : (a && (x = 2) > 0)", "s"),
        ("nested_or", "(a && (x = 1) > 0) || (b && (x = 2) > 0)", "s"),
        (
            "nested_and",
            "(a || (x = 1) > 0) && (b || (x = 2) > 0)",
            "r",
        ),
    ];
    for (label, cond, bad_init) in nested_cases {
        let src = format!(
            "class C {{ void f(boolean a, boolean b, boolean c) {{ int x; \
             if ({cond}) {{ int r = x; }} else {{ int s = x; }} }} }}"
        );
        with_java(&src, "f", |bwsm| {
            assert_da_at(bwsm, &java_cfg(bwsm), "x", bad_init, label);
        });
    }
}

// 2. Java JLS 16.2.15 try-catch-finally DA and blank-final violations

#[test]
fn java_try_catch_finally_definite_assignment_follows_jls_16_2_15() {
    let clean_bodies = [
        (
            "try_and_catch",
            "try { work(); x = 1; } catch (Exception e) { x = 2; }",
        ),
        (
            "catch_throws",
            "try { work(); x = 1; } catch (Exception e) { throw new RuntimeException(); }",
        ),
        (
            "finally_all",
            "try { work(); if (c) return 0; } catch (Exception e) {} finally { x = 1; }",
        ),
    ];
    for (label, body) in clean_bodies {
        let src = format!(
            "class C {{ void work() {{}} int f(boolean c) {{ int x; {body} return x; }} }}"
        );
        with_java(&src, "f", |bwsm| {
            assert!(
                definite_assignment(&java_cfg(bwsm)).errors.is_empty(),
                "case `{label}`"
            );
        });
    }

    let only_try = "class C { void work() {} int f() { int x; \
                    try { work(); x = 1; } catch (Exception e) {} return x; } }";
    with_java(only_try, "f", |bwsm| {
        assert_eq!(da_names(bwsm, &java_cfg(bwsm)), vec!["x"]);
    });

    let catch_reads = "class C { void work() {} void f() { int x; \
                       try { work(); x = 1; } catch (Exception e) { int r = x; } } }";
    with_java(catch_reads, "f", |bwsm| {
        assert_da_at(
            bwsm,
            &java_cfg(bwsm),
            "x",
            "r",
            "catch sees pre-try unassigned state",
        );
    });
}

#[test]
fn java_try_catch_finally_blank_final_violations_detect_catch_and_finally_rewrites() {
    let try_catch = "class C { void work() {} void f() { final int x; \
                     try { x = 1; work(); } catch (Exception e) { x = 2; } } }";
    with_java(try_catch, "f", |bwsm| {
        assert_might_be_assigned(bwsm, &java_cfg(bwsm), "x", 2, false);
    });

    for body in [
        "try { x = 1; work(); } finally { x = 2; }",
        "try { work(); } catch (Exception e) { x = 1; } finally { x = 2; }",
    ] {
        let src = format!("class C {{ void work() {{}} void f() {{ final int x; {body} }} }}");
        with_java(&src, "f", |bwsm| {
            assert_might_be_assigned(bwsm, &java_cfg(bwsm), "x", 2, true);
        });
    }

    let only_finally = "class C { void work() {} void f() { final int x; \
                        try { work(); } catch (Exception e) {} finally { x = 1; } } }";
    with_java(only_finally, "f", |bwsm| {
        assert!(final_write_violations(&java_cfg(bwsm), |b| is_immutable(bwsm, b)).is_empty());
    });
}

// 3. Java JLS 16.2.9 switch statement & expression DA and not_effectively_final

#[test]
fn java_switch_fallthrough_and_case_local_reassignment_effective_finality() {
    let fallthrough = "class C { int f(int n) { final int x; int y; switch (n) { \
                       case 1: x = 1; case 2: int r = x; x = 2; y = 10; break; \
                       default: x = 3; y = 20; break; } return x + y; } }";
    with_java(fallthrough, "f", |bwsm| {
        let g = java_cfg(bwsm);
        assert_da_at(bwsm, &g, "x", "r", "case 2 read of x");
        assert_eq!(
            final_summary(bwsm, &g),
            vec![("x".into(), FinalViolation::MightAlreadyBeAssigned)],
        );
        assert_eq!(
            binding_name_set(bwsm, &not_effectively_final(&g)),
            vec!["x"]
        );
    });

    let empty: &[&str] = &[];
    for (sep, expected_non_ef) in [("break;", empty), ("", &["v"][..])] {
        let src = format!(
            "class C {{ int f(int n) {{ switch (n) {{ \
             case 1: int v = 1; {sep} case 2: v = 2; return v; \
             default: return 0; }} return 0; }} }}"
        );
        with_java(&src, "f", |bwsm| {
            let g = java_cfg(bwsm);
            assert!(definite_assignment(&g).errors.is_empty());
            assert_eq!(
                binding_name_set(bwsm, &not_effectively_final(&g)),
                expected_non_ef
            );
        });
    }
}

#[test]
fn java_switch_expression_exhaustive_vs_statement_non_exhaustive() {
    let non_exhaustive = "class C { int f(int n) { int x; switch (n) { \
                          case 1: x = 1; break; case 2: x = 2; break; } return x; } }";
    with_java(non_exhaustive, "f", |bwsm| {
        let g = java_cfg(bwsm);
        assert_eq!(da_names(bwsm, &g), vec!["x"]);
        assert!(not_effectively_final(&g).is_empty());
    });

    let with_default = "class C { int f(int n) { final int x; int r = switch (n) { \
                        case 1 -> { x = 1; yield 10; } default -> { x = 2; yield 20; } }; \
                        return x + r; } }";
    with_java(with_default, "f", |bwsm| {
        let g = java_cfg(bwsm);
        assert!(definite_assignment(&g).errors.is_empty());
        assert!(final_write_violations(&g, |b| is_immutable(bwsm, b)).is_empty());
        assert!(not_effectively_final(&g).is_empty());
    });

    let via_flow = "class C { int f(int n) { int x; int r = switch (n) { \
                    case 1 -> { x = 1; yield 10; } case 2 -> { x = 2; yield 20; } }; \
                    return x + r; } }";
    with_java_skeleton(via_flow, "f", |bwsm, skeleton| {
        let sw = bwsm
            .body
            .exprs
            .iter()
            .find_map(|(id, e)| matches!(e, Expr::Match { .. }).then_some(id))
            .expect("switch expression not found");
        assert_eq!(da_names(bwsm, &java_cfg(bwsm)), vec!["x"]);
        let infer = InferenceResult::empty().with_match_flow(Vec::new(), vec![sw]);
        let switches = SwitchCoverage {
            expected_exhaustive: FxHashSet::from_iter([sw]),
            uncovered_groups: FxHashSet::default(),
        };
        let g = java_cfg_with_infer(bwsm, skeleton, &BodyConstants::default(), &switches, &infer);
        assert!(definite_assignment(&g).errors.is_empty());
    });
}

// 4. Java JLS 16.2.10 assert definite assignment and blank-final violations

#[test]
fn java_assert_condition_and_message_are_possible_not_definite_assignments() {
    let cond = "class C { void f() { final int x; assert (x = 1) > 0 : x; int r = x; x = 2; } }";
    with_java(cond, "f", |bwsm| {
        let g = java_cfg(bwsm);
        assert_da_at(
            bwsm,
            &g,
            "x",
            "r",
            "assert message sees x, post-assert does not",
        );
        assert_might_be_assigned(bwsm, &g, "x", 2, false);
        assert_eq!(
            binding_name_set(bwsm, &not_effectively_final(&g)),
            vec!["x"]
        );
    });

    let msg_after = "class C { int f(boolean c) { int x; assert c : (x = 1); return x; } }";
    with_java(msg_after, "f", |bwsm| {
        assert_eq!(da_names(bwsm, &java_cfg(bwsm)), vec!["x"]);
    });

    for src in [
        "class C { void f(boolean c) { final int x; \
         try { assert c : (x = 1); } catch (AssertionError e) { x = 2; } } }",
        "class C { void f() { final int x; assert (x = 1) > 0 : (x = 2); } }",
    ] {
        with_java(src, "f", |bwsm| {
            assert_might_be_assigned(bwsm, &java_cfg(bwsm), "x", 2, false);
        });
    }
}

// 5. Java loops blank-final violations

#[test]
fn java_loops_distinguish_assigned_in_loop_might_already_be_assigned_and_fresh_inner_decl() {
    let body = "inLoop = 1; beforeLoop = 2; final int fresh; fresh = 3; mutable = 4;";
    let base: &[&str] = &["beforeLoop", "inLoop", "mutable"];
    let with_i: &[&str] = &["beforeLoop", "i", "inLoop", "mutable"];
    let cases = [
        (
            "while",
            "boolean c",
            format!("while (c) {{ {body} }}"),
            base,
        ),
        (
            "do_while",
            "boolean c",
            format!("do {{ {body} }} while (c);"),
            base,
        ),
        (
            "classic_for",
            "int n",
            format!("for (int i = 0; i < n; i++) {{ {body} }}"),
            with_i,
        ),
        (
            "enhanced_for",
            "int[] xs",
            format!("for (int item : xs) {{ {body} }}"),
            base,
        ),
    ];

    for (label, param, loop_stmt, expected_non_ef) in cases {
        let src = format!(
            "class C {{ void f({param}) {{ final int inLoop; final int beforeLoop; \
             beforeLoop = 0; int mutable = 0; {loop_stmt} }} }}"
        );
        with_java(&src, "f", |bwsm| {
            let g = java_cfg(bwsm);
            assert_eq!(
                final_summary(bwsm, &g),
                vec![
                    ("beforeLoop".into(), FinalViolation::MightAlreadyBeAssigned),
                    ("inLoop".into(), FinalViolation::AssignedInLoop),
                ],
                "case `{label}` final_write_violations",
            );
            assert_eq!(
                binding_name_set(bwsm, &not_effectively_final(&g)),
                expected_non_ef,
                "case `{label}` not_effectively_final",
            );
        });
    }
}

#[test]
fn java_loop_unconditional_break_and_for_header_final_violations() {
    let single_pass =
        "class C { int f(boolean c) { final int x; do { x = 1; break; } while (c); return x; } }";
    with_java(single_pass, "f", |bwsm| {
        let g = java_cfg(bwsm);
        assert!(definite_assignment(&g).errors.is_empty());
        assert!(final_write_violations(&g, |b| is_immutable(bwsm, b)).is_empty());
    });

    let header_writes = "class C { void f(final int p, int n, int[] xs) { p = 1; \
                         for (final int i = 0; i < n; i++) {} \
                         for (final int item : xs) { item = 2; } } }";
    with_java(header_writes, "f", |bwsm| {
        assert_eq!(
            final_summary(bwsm, &java_cfg(bwsm)),
            vec![
                ("i".into(), FinalViolation::Initialized),
                ("item".into(), FinalViolation::MightAlreadyBeAssigned),
                ("p".into(), FinalViolation::Param),
            ],
        );
    });
}

// 6. Java lambdas, not_effectively_final, and solve_definite_assignment_with_lambdas

#[test]
fn java_lambda_capture_definite_assignment_and_not_effectively_final() {
    let capture_src = "class C { void f() { int outerAssigned = 1; int outerUnassigned; \
                       java.util.function.IntUnaryOperator fn = (int p) -> { int ownUnassigned; \
                       return p + outerAssigned + outerUnassigned + ownUnassigned; }; \
                       outerUnassigned = 2; } }";
    with_java(capture_src, "f", |bwsm| {
        let g = java_cfg(bwsm);
        assert!(definite_assignment(&g).errors.is_empty());
        let errs = definite_assignment_with_lambdas(&g).errors;
        assert_eq!(
            sorted_binding_names(bwsm, errs.iter().map(|e| e.binding)),
            vec!["outerUnassigned", "ownUnassigned"],
        );
        let lambda_ptr = std::ptr::from_ref(&g.nested[0].graph);
        let by_graph = definite_assignment_with_lambdas_by_graph(&g);
        assert_eq!(by_graph.len(), 2);
        assert!(by_graph.iter().all(|&(_, ptr)| ptr == lambda_ptr));
    });

    let mutate_src = "class C { void g() { int outerInit = 1; int outerBlank; int untouched = 2; \
                      Runnable r = () -> { outerInit = 3; outerBlank = 4; \
                      int ownOnce; ownOnce = 5; int ownTwice; ownTwice = 6; ownTwice = 7; }; } }";
    with_java(mutate_src, "g", |bwsm| {
        assert_eq!(
            binding_name_set(bwsm, &not_effectively_final(&java_cfg(bwsm))),
            vec!["outerBlank", "outerInit", "ownTwice"],
        );
    });
}

#[test]
fn java_solved_definite_assignment_before_intersects_lambda_and_duplicated_finally() {
    let src = "class C { void probeBefore() {} void probeInLambda() {} \
               void probeInFinally() {} void probeAfter() {} void work() {} \
               void f(boolean c) { int beforeTry; int insideTry; int onlyInFinally; \
               probeBefore(); beforeTry = 1; \
               Runnable r = () -> { int lamLocal = 10; probeInLambda(); }; \
               try { work(); insideTry = 2; if (c) return; } \
               finally { probeInFinally(); onlyInFinally = 3; } probeAfter(); } }";
    with_java(src, "f", |bwsm| {
        let g = java_cfg(bwsm);
        let fin_probe = find_call(bwsm, "probeInFinally");
        assert!(
            g.expr_copy_blocks
                .get(&fin_probe)
                .is_some_and(|c| !c.is_empty())
        );

        let solved = solve_definite_assignment_with_lambdas(&g);
        assert!(solved.errors_with_graph.is_empty());

        let probes: [(&str, &[&str]); 4] = [
            ("probeBefore", &["c"]),
            ("probeInLambda", &["beforeTry", "c", "lamLocal"]),
            ("probeInFinally", &["beforeTry", "c", "r"]),
            (
                "probeAfter",
                &["beforeTry", "c", "insideTry", "onlyInFinally", "r"],
            ),
        ];
        for (name, expected) in probes {
            let bits = solved
                .definitely_assigned_before(find_call(bwsm, name))
                .unwrap_or_else(|| panic!("`{name}` must be reachable"));
            assert_eq!(assigned_names(bwsm, &g, &bits), expected, "probe `{name}`");
        }
    });
}

// 7. Kotlin definite assignment, kotlin_reassignments, and in-place callbacks

#[test]
fn kotlin_val_branch_and_loop_reassignment_and_definite_assignment() {
    let both = "fun f(c: Boolean): Int { val x: Int; if (c) { x = 1 } else { x = 2 }; return x }";
    with_kotlin_skeleton(both, "f", |bwsm, sk| {
        let g = kotlin_cfg_default(bwsm, sk);
        assert!(definite_assignment(&g).errors.is_empty());
        assert!(kotlin_reassignments(&g, |b| is_immutable(bwsm, b)).is_empty());
    });

    let reassigned = "fun f(c: Boolean): Int { val x: Int; x = 1; if (c) { x = 2 }; return x }";
    with_kotlin_skeleton(reassigned, "f", |bwsm, sk| {
        let g = kotlin_cfg_default(bwsm, sk);
        assert!(definite_assignment(&g).errors.is_empty());
        assert_kt_reassign(bwsm, &g, "x", 2);
    });

    let loop_src = "fun f(c: Boolean) { val x: Int; var y = 0; while (c) { x = 1; y = 2 } }";
    with_kotlin_skeleton(loop_src, "f", |bwsm, sk| {
        assert_eq!(
            kt_reassignment_names(bwsm, &kotlin_cfg_default(bwsm, sk)),
            vec!["x"]
        );
    });

    let partial = "fun f(c: Boolean): Int { val x: Int; if (c) { x = 1 }; return x }";
    with_kotlin_skeleton(partial, "f", |bwsm, sk| {
        let g = kotlin_cfg_default(bwsm, sk);
        assert_eq!(da_names(bwsm, &g), vec!["x"]);
        assert!(kotlin_reassignments(&g, |b| is_immutable(bwsm, b)).is_empty());
    });
}

#[test]
fn kotlin_dead_code_after_jumps_and_all_jumping_when_preserve_assignment_state() {
    let tail = "val r = unassigned; assigned = 2";
    let jump_cases = [
        (
            "after_return",
            "(): Int",
            format!("return assigned; {tail}; return r"),
        ),
        (
            "after_throw",
            "()",
            format!("throw RuntimeException(); {tail}"),
        ),
        (
            "after_break",
            "(c: Boolean)",
            format!("while (c) {{ break; {tail} }}"),
        ),
        (
            "after_continue",
            "(c: Boolean)",
            format!("while (c) {{ continue; {tail} }}"),
        ),
    ];
    for (label, sig, body) in jump_cases {
        let src = format!(
            "fun f{sig} {{ val assigned: Int; val unassigned: Int; assigned = 1; {body} }}"
        );
        with_kotlin_skeleton(&src, "f", |bwsm, sk| {
            let g = kotlin_cfg_default(bwsm, sk);
            assert_eq!(da_names(bwsm, &g), vec!["unassigned"], "case `{label}` DA");
            assert_eq!(
                kt_reassignment_names(bwsm, &g),
                vec!["assigned"],
                "case `{label}` val"
            );
        });
    }

    let all_jumping_when = "fun f(n: Int): Int { val both: Int; val onlyOne: Int; \
                            val neither: Int; when (n) { \
                            1 -> { both = 1; onlyOne = 10; return both } \
                            else -> { both = 2; throw RuntimeException() } }; \
                            val u1 = both; val u2 = onlyOne; val u3 = neither; \
                            both = 3; onlyOne = 20; neither = 30; return 0 }";
    with_kotlin_skeleton(all_jumping_when, "f", |bwsm, sk| {
        let g = kotlin_cfg_default(bwsm, sk);
        assert_eq!(da_names(bwsm, &g), vec!["neither", "onlyOne"]);
        assert_eq!(kt_reassignment_names(bwsm, &g), vec!["both", "onlyOne"]);
    });
}

#[test]
fn kotlin_try_catch_finally_cuts_uncompleted_finally_and_propagates_completing_writes() {
    let uncompleted = "fun f(): Int { val x: Int; val y: Int; \
                       try { return 1 } finally { x = 1 }; x = 2; return y }";
    with_kotlin_skeleton(uncompleted, "f", |bwsm, sk| {
        let g = kotlin_cfg_default(bwsm, sk);
        assert!(definite_assignment(&g).errors.is_empty());
        assert!(kotlin_reassignments(&g, |b| is_immutable(bwsm, b)).is_empty());
    });

    let completing = "fun g(flag: Boolean): Int { val x: Int; val y: Int; \
                      try { if (flag) return 1 } finally { x = 1 }; x = 2; return y }";
    with_kotlin_skeleton(completing, "g", |bwsm, sk| {
        let g = kotlin_cfg_default(bwsm, sk);
        assert_eq!(da_names(bwsm, &g), vec!["y"]);
        assert_kt_reassign(bwsm, &g, "x", 2);
    });

    let abrupt = "fun h(): Int { val x: Int; try { x = 1; return 1 } finally { x = 2 } }";
    with_kotlin_skeleton(abrupt, "h", |bwsm, sk| {
        let g = kotlin_cfg_default(bwsm, sk);
        let expected = (binding_named(bwsm, "x"), find_int_assign(bwsm, 2));
        let violations = kotlin_reassignments(&g, |b| is_immutable(bwsm, b));
        assert!(!violations.is_empty() && violations.iter().all(|&v| v == expected));
    });

    let try_catch = "fun work() {}\n\
                     fun k() { val x: Int; try { x = 1; work() } catch (e: Exception) { x = 2 } }";
    with_kotlin_skeleton(try_catch, "k", |bwsm, sk| {
        assert_kt_reassign(bwsm, &kotlin_cfg_default(bwsm, sk), "x", 2);
    });
}

#[test]
fn kotlin_in_place_callbacks_propagate_definite_and_possible_assignments() {
    let exactly_once = "fun run(block: () -> Unit) {}\n\
                        fun f(): Int { val x: Int; val y: Int; y = 10; \
                        run { x = 1; y = 20 }; val r = x; x = 2; return r }";
    with_kotlin_skeleton(exactly_once, "f", |bwsm, sk| {
        let infer = infer_callback(lambda_of_call(bwsm, "run"), InvocationKind::ExactlyOnce);
        let g = kotlin_cfg_with(bwsm, sk, &infer, &KotlinInputs::default(), &|_, _| true);
        assert!(definite_assignment(&g).errors.is_empty());
        assert_eq!(kt_reassignment_names(bwsm, &g), vec!["x", "y"]);
    });

    let single_src = "fun run(block: () -> Unit) {}\n\
                      fun f(): Int { val x: Int; run { x = 1 }; val r = x; x = 2; return r }";
    with_kotlin_skeleton(single_src, "f", |bwsm, sk| {
        let lam = lambda_of_call(bwsm, "run");
        let opt_infer = infer_callback(lam, InvocationKind::Optional);
        let opt_g = kotlin_cfg_with(bwsm, sk, &opt_infer, &KotlinInputs::default(), &|_, _| true);
        assert_eq!(da_names(bwsm, &opt_g), vec!["x"]);
        assert_kt_reassign(bwsm, &opt_g, "x", 2);

        let stored_g = kotlin_cfg_default(bwsm, sk);
        assert_eq!(da_names(bwsm, &stored_g), vec!["x"]);
        assert!(kotlin_reassignments(&stored_g, |b| is_immutable(bwsm, b)).is_empty());
    });

    let at_least_once = "fun run(block: () -> Unit) {}\n\
                         fun f(): Int { val x: Int; run { x = 1 }; return x }";
    with_kotlin_skeleton(at_least_once, "f", |bwsm, sk| {
        let infer = infer_callback(lambda_of_call(bwsm, "run"), InvocationKind::AtLeastOnce);
        let g = kotlin_cfg_with(bwsm, sk, &infer, &KotlinInputs::default(), &|_, _| true);
        assert!(definite_assignment(&g).errors.is_empty());
        assert_kt_reassign(bwsm, &g, "x", 1);
    });
}

// 8. Normal-completion queries on Java and Kotlin bodies

#[test]
fn java_normal_completion_queries_distinguish_early_return_throw_branch_and_loop_init() {
    let cases = [
        (
            "if (early) return;",
            &[
                "afterGuard",
                "branchInit",
                "doWhileInit",
                "never",
                "whileInit",
            ][..],
            &["afterGuard", "branchInit", "doWhileInit", "whileInit"][..],
        ),
        (
            "if (early) throw new RuntimeException();",
            &["branchInit", "never", "whileInit"][..],
            &["branchInit", "whileInit"][..],
        ),
    ];
    for (guard, exp_unassigned, exp_partly) in cases {
        let src = format!(
            "class C {{ void f(boolean early, boolean branch, boolean loop) {{ \
             int always; int afterGuard; int branchInit; int whileInit; \
             int doWhileInit; int never; always = 1; {guard} afterGuard = 2; \
             if (branch) {{ branchInit = 3; }} while (loop) {{ whileInit = 4; }} \
             do {{ doWhileInit = 5; }} while (loop); }} }}"
        );
        with_java(&src, "f", |bwsm| {
            let names = [
                "always",
                "afterGuard",
                "branchInit",
                "whileInit",
                "doWhileInit",
                "never",
            ];
            let cands: Vec<_> = names.iter().map(|n| binding_named(bwsm, n)).collect();
            assert_normal_completion(bwsm, &java_cfg(bwsm), &cands, exp_unassigned, exp_partly);
        });
    }

    let always_throws =
        "class C { void h(boolean c) { int x; if (c) { x = 1; } throw new RuntimeException(); } }";
    with_java(always_throws, "h", |bwsm| {
        assert_normal_completion(bwsm, &java_cfg(bwsm), &[binding_named(bwsm, "x")], &[], &[]);
    });
}

#[test]
fn kotlin_class_init_and_function_normal_completion_queries() {
    let class_init = "class Box(flag: Boolean, loop: Boolean) { \
                      val alwaysInit: Int; val branchInit: Int; val loopInit: Int; \
                      val neverInit: Int; init { alwaysInit = 1; \
                      if (flag) { branchInit = 2 }; while (loop) { loopInit = 3 } } }";
    with_kotlin_class_init(class_init, |bwsm, sk| {
        let prop = |n: &str| {
            bwsm.body
                .property_named(n)
                .unwrap_or_else(|| panic!("property `{n}` not found"))
        };
        let cands = [
            prop("alwaysInit"),
            prop("branchInit"),
            prop("loopInit"),
            prop("neverInit"),
        ];
        assert_normal_completion(
            bwsm,
            &kotlin_cfg_default(bwsm, sk),
            &cands,
            &["branchInit", "loopInit", "neverInit"],
            &["branchInit", "loopInit"],
        );
    });

    let guarded = "class Guarded(ok: Boolean) { val x: Int; \
                   init { if (!ok) throw RuntimeException(); x = 1 } }";
    with_kotlin_class_init(guarded, |bwsm, sk| {
        let x = bwsm
            .body
            .property_named("x")
            .expect("property `x` not found");
        assert_normal_completion(bwsm, &kotlin_cfg_default(bwsm, sk), &[x], &[], &[]);
    });

    let fn_early = "fun f(early: Boolean, branch: Boolean, loop: Boolean) { \
                    val always: Int; val afterReturn: Int; val branchInit: Int; val loopInit: Int; \
                    val never: Int; always = 1; if (early) return; afterReturn = 2; \
                    if (branch) { branchInit = 3 }; while (loop) { loopInit = 4 } }";
    with_kotlin_skeleton(fn_early, "f", |bwsm, sk| {
        let names = ["always", "afterReturn", "branchInit", "loopInit", "never"];
        let cands: Vec<_> = names.iter().map(|n| binding_named(bwsm, n)).collect();
        let exp_u = &["afterReturn", "branchInit", "loopInit", "never"];
        let exp_p = &["afterReturn", "branchInit", "loopInit"];
        assert_normal_completion(bwsm, &kotlin_cfg_default(bwsm, sk), &cands, exp_u, exp_p);
    });
}
