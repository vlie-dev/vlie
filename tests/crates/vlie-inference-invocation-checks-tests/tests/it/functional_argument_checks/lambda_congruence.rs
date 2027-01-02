// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `check_java_lambda_congruence` and lambda body congruence rules.

use smol_str::SmolStr;
use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::Expr;
use vlie_inference_invocation_checks::functional_argument_checks::check_java_lambda_congruence;
use vlie_salsa::TestDb;
use vlie_type_model::{
    InferTy, InferVarFlavour, InferVarId, Nullability, PrimitiveType, Type, TypeKind,
};

use crate::common::{
    add_java_lang_stubs, applied_ty, context_for, find_all_exprs, find_expr, resolve_class,
};

fn java_unit<'db>(db: &'db dyn vlie_salsa::Db) -> Type<'db> {
    Type::new(db, TypeKind::Unit, Nullability::NotNull)
}

fn java_int<'db>(db: &'db dyn vlie_salsa::Db) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Primitive(PrimitiveType::Int),
        Nullability::NotNull,
    )
}

fn java_string<'db>(db: &'db dyn vlie_salsa::Db) -> Type<'db> {
    applied_ty(
        db,
        resolve_class(db, "java.lang", "String"),
        &[],
        Nullability::Unknown,
    )
}

#[test]
fn error_and_unsolved_lambda_targets_are_skipped_for_ordinary_bodies() {
    let (mut db, sf) = TestDb::single_java(
        "class C {\n\
             void m() {\n\
                 Object a = () -> { return 1; };\n\
                 Object b = () -> 42;\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 0);

    let lambdas = find_all_exprs(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    assert_eq!(lambdas.len(), 2);

    let err_target = Type::new_error(ctx.db);
    let unsolved_target = Type::new(
        ctx.db,
        TypeKind::InferVar {
            id: InferVarId(0),
            flavour: InferVarFlavour::Invocation,
        },
        Nullability::Unknown,
    );
    ctx.lambda_targets.insert(lambdas[0], err_target);
    ctx.lambda_targets.insert(lambdas[1], unsolved_target);

    check_java_lambda_congruence(&mut ctx);
    assert!(
        ctx.in_progress.diagnostics.is_empty(),
        "error or unsolved lambda targets must produce no body congruence errors, got {:?}",
        ctx.in_progress.diagnostics
    );
}

#[test]
fn void_block_lambda_allows_bare_return_and_reports_value_returns_for_non_lone_and_lone() {
    let (mut db, sf) = TestDb::single_java(
        "class C {\n\
             void take(Object o) {}\n\
             void m(boolean c) {\n\
                 Object ok = () -> { return; };\n\
                 Object bad = () -> { return 1; };\n\
                 take(() -> { if (c) return 1; return 2; });\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 1);

    let lambdas = find_all_exprs(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    assert_eq!(lambdas.len(), 3);
    let void_ty = java_unit(ctx.db);

    ctx.lambda_targets.insert(lambdas[0], void_ty);
    ctx.lambda_targets.insert(lambdas[1], void_ty);
    ctx.lambda_targets.insert(lambdas[2], void_ty);
    ctx.lone_candidate_lambdas.insert(lambdas[2]);

    check_java_lambda_congruence(&mut ctx);
    assert_eq!(
        ctx.in_progress.diagnostics.len(),
        2,
        "expected one diagnostic for non-lone return value and one collapsed diagnostic for lone candidate, got {:?}",
        ctx.in_progress.diagnostics
    );

    // Non-lone lambda reports at the returned value with before_attribution flag.
    let non_lone = &ctx.in_progress.diagnostics[0];
    assert_eq!(non_lone.kind, DiagnosticKind::LambdaReturnsValueForVoid);
    assert!(
        non_lone
            .context
            .as_ref()
            .is_some_and(|c| c.before_attribution),
        "non-lone value return in void lambda must carry before_attribution"
    );

    // Lone candidate lambda collapses multiple value returns into a single report at the lambda.
    let lone = &ctx.in_progress.diagnostics[1];
    assert_eq!(lone.kind, DiagnosticKind::LambdaReturnsValueForVoid);
    assert_eq!(lone.range, ctx.expr_diagnostic_range(lambdas[2]));
}

#[test]
fn nested_lambda_returns_do_not_leak_into_outer_void_lambda() {
    let (mut db, sf) = TestDb::single_java(
        "class C {\n\
             void m() {\n\
                 Object outer = () -> {\n\
                     Object inner = () -> { return 42; };\n\
                     return;\n\
                 };\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 0);

    let mut lambdas = find_all_exprs(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    assert_eq!(lambdas.len(), 2);
    // Sort by source start so lambdas[0] is outer and lambdas[1] is inner.
    lambdas.sort_by_key(|&l| ctx.expr_diagnostic_range(l).start());
    let lits = find_all_exprs(&ctx, |e| matches!(e, Expr::Literal(_)));
    ctx.in_progress
        .record_expr(lits[0], InferTy::Resolved(java_int(ctx.db)));
    ctx.lambda_targets.insert(lambdas[0], java_unit(ctx.db));
    ctx.lambda_targets.insert(lambdas[1], java_int(ctx.db));

    check_java_lambda_congruence(&mut ctx);
    assert!(
        ctx.in_progress.diagnostics.is_empty(),
        "inner lambda's value return must not trigger LambdaReturnsValueForVoid on outer void lambda, got {:?}",
        ctx.in_progress.diagnostics
    );
}

#[test]
fn value_block_lambda_checks_return_values_bare_returns_and_alive_end() {
    let (mut db, sf) = TestDb::single_java(
        "class C {\n\
             void take(Object o) {}\n\
             void m(boolean c, String s) {\n\
                 Object good = () -> { return 1; };\n\
                 Object badVal = () -> { return s; };\n\
                 Object bareRet = () -> { if (c) return; return; };\n\
                 Object aliveEnd = () -> { int x = 1; };\n\
                 take(() -> { if (c) return; return; });\n\
                 take(() -> { int y = 2; });\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 1);

    let lambdas = find_all_exprs(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    assert_eq!(lambdas.len(), 6);
    let int_ty = java_int(ctx.db);
    let string_ty = java_string(ctx.db);

    for l in find_all_exprs(&ctx, |e| matches!(e, Expr::Literal(_))) {
        ctx.in_progress.record_expr(l, InferTy::Resolved(int_ty));
    }
    for p in find_all_exprs(
        &ctx,
        |e| matches!(e, Expr::Path(p) if p.segments.len() == 1 && p.segments[0] == "s"),
    ) {
        ctx.in_progress.record_expr(p, InferTy::Resolved(string_ty));
    }

    for &lambda in &lambdas {
        ctx.lambda_targets.insert(lambda, int_ty);
    }
    // Mark lambda[4] as lone candidate argument; leave lambda[5] as non-lone argument.
    ctx.lone_candidate_lambdas.insert(lambdas[4]);

    check_java_lambda_congruence(&mut ctx);

    // Expect:
    // - lambdas[0]: ok
    // - lambdas[1]: IncompatibleTypes (String -> int)
    // - lambdas[2]: 2x LambdaMissingReturnValue (one at each bare return)
    // - lambdas[3]: 1x LambdaMissingReturnValue (non-argument block ends alive)
    // - lambdas[4]: 1x LambdaMissingReturnValue (lone candidate collapses both bare returns)
    // - lambdas[5]: 0 (non-lone argument block ending alive is not reported here)
    let kinds: Vec<DiagnosticKind> = ctx.in_progress.diagnostics.iter().map(|d| d.kind).collect();
    assert_eq!(
        kinds,
        vec![
            DiagnosticKind::LambdaReturnNotConvertible,
            DiagnosticKind::LambdaMissingReturnValue,
            DiagnosticKind::LambdaMissingReturnValue,
            DiagnosticKind::LambdaMissingReturnValue,
            DiagnosticKind::LambdaMissingReturnValue,
        ],
        "unexpected diagnostic sequence: {:?}",
        ctx.in_progress.diagnostics
    );
    assert_eq!(
        ctx.in_progress.diagnostics[3].range,
        ctx.expr_diagnostic_range(lambdas[3])
    );
    assert_eq!(
        ctx.in_progress.diagnostics[4].range,
        ctx.expr_diagnostic_range(lambdas[4])
    );
}

#[test]
fn mixed_value_and_void_returns_in_argument_lambda_report_j10007_and_lone_fault() {
    let (mut db, sf) = TestDb::single_java(
        "class C {\n\
             void take(Object o) {}\n\
             void m(boolean c) {\n\
                 take(x -> { if (c) return 1; return; });\n\
                 take((int x) -> { if (c) return 1; return; });\n\
                 take(x -> { if (c) return 1; return; });\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 1);

    let lambdas = find_all_exprs(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    assert_eq!(lambdas.len(), 3);
    let int_ty = java_int(ctx.db);
    let void_ty = java_unit(ctx.db);

    // 1. Implicitly typed lone argument against value target -> J10007 + LambdaMissingReturnValue.
    ctx.lambda_targets.insert(lambdas[0], int_ty);
    ctx.lone_candidate_lambdas.insert(lambdas[0]);

    // 2. Explicitly typed lone argument against value target -> only LambdaMissingReturnValue (no J10007).
    ctx.lambda_targets.insert(lambdas[1], int_ty);
    ctx.lone_candidate_lambdas.insert(lambdas[1]);

    // 3. Implicitly typed lone argument against void target -> only LambdaReturnsValueForVoid (no J10007).
    ctx.lambda_targets.insert(lambdas[2], void_ty);
    ctx.lone_candidate_lambdas.insert(lambdas[2]);

    check_java_lambda_congruence(&mut ctx);
    let kinds: Vec<DiagnosticKind> = ctx.in_progress.diagnostics.iter().map(|d| d.kind).collect();
    assert_eq!(
        kinds,
        vec![
            DiagnosticKind::LambdaBodyNeitherValueNorVoidCompatible,
            DiagnosticKind::LambdaMissingReturnValue,
            DiagnosticKind::LambdaMissingReturnValue,
            DiagnosticKind::LambdaReturnsValueForVoid,
        ],
        "unexpected mixed-return diagnostics: {:?}",
        ctx.in_progress.diagnostics
    );
}

#[test]
fn mixed_value_and_void_returns_with_unsolved_target_still_report_j10007_only() {
    let (mut db, sf) = TestDb::single_java(
        "class C {\n\
             void take(Object o) {}\n\
             void m(boolean c) {\n\
                 take(x -> { if (c) return 1; return; });\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 1);

    let lambda = find_expr(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    let unsolved = Type::new(
        ctx.db,
        TypeKind::InferVar {
            id: InferVarId(3),
            flavour: InferVarFlavour::Invocation,
        },
        Nullability::Unknown,
    );
    ctx.lambda_targets.insert(lambda, unsolved);
    ctx.lone_candidate_lambdas.insert(lambda);

    check_java_lambda_congruence(&mut ctx);
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::LambdaBodyNeitherValueNorVoidCompatible
    );
}

#[test]
fn void_expression_lambda_accepts_statement_expressions_and_rejects_non_statements_parens_and_conditionals()
 {
    let (mut db, sf) = TestDb::single_java(
        "class C {\n\
             void noop() {}\n\
             void m(boolean c, int x) {\n\
                 Object callOk = () -> noop();\n\
                 Object incOk = () -> x++;\n\
                 Object assignOk = () -> x = 1;\n\
                 Object litBad = () -> 42;\n\
                 Object parenBad = () -> (noop());\n\
                 Object condBad = () -> c ? 1 : 2;\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 1);

    let lambdas = find_all_exprs(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    assert_eq!(lambdas.len(), 6);
    let void_ty = java_unit(ctx.db);
    for &lambda in &lambdas {
        ctx.lambda_targets.insert(lambda, void_ty);
    }

    check_java_lambda_congruence(&mut ctx);
    let kinds: Vec<DiagnosticKind> = ctx.in_progress.diagnostics.iter().map(|d| d.kind).collect();
    assert_eq!(
        kinds,
        vec![
            DiagnosticKind::LambdaBodyNotStatementExpression,
            DiagnosticKind::LambdaBodyNotStatementExpression,
            DiagnosticKind::LambdaConditionalBodyForVoid,
        ],
        "expected non-statement, parenthesized statement, and conditional diagnostics, got {:?}",
        ctx.in_progress.diagnostics
    );
}

#[test]
fn value_expression_lambda_rejects_void_body_and_incompatible_value() {
    let (mut db, sf) = TestDb::single_java(
        "class C {\n\
             void noop() {}\n\
             void m(String s) {\n\
                 Object ok = () -> 7;\n\
                 Object voidBody = () -> noop();\n\
                 Object wrongType = () -> s;\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 1);

    let lambdas = find_all_exprs(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    assert_eq!(lambdas.len(), 3);
    let int_ty = java_int(ctx.db);
    let void_ty = java_unit(ctx.db);
    let string_ty = java_string(ctx.db);

    for (idx, body_ty) in [(0, int_ty), (1, void_ty), (2, string_ty)] {
        let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambdas[idx]] else {
            panic!("expected lambda");
        };
        ctx.in_progress
            .record_expr(body, InferTy::Resolved(body_ty));
        ctx.lambda_targets.insert(lambdas[idx], int_ty);
    }

    check_java_lambda_congruence(&mut ctx);
    assert_eq!(ctx.in_progress.diagnostics.len(), 2);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::LambdaReturnNotConvertible
    );
    assert_eq!(
        ctx.in_progress.diagnostics[0].args.as_ref(),
        &[SmolStr::new("void"), SmolStr::new("int")]
    );
    assert_eq!(
        ctx.in_progress.diagnostics[1].kind,
        DiagnosticKind::LambdaReturnNotConvertible
    );
}

#[test]
fn lambda_inference_sites_remap_reported_at_to_enclosing_generic_call_position() {
    let (mut db, sf) = TestDb::single_java(
        "class C {\n\
             void wrap(Object o) {}\n\
             void m(String s) {\n\
                 wrap(() -> s);\n\
                 wrap(() -> 42);\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 1);

    let mut calls = find_all_exprs(&ctx, |e| matches!(e, Expr::Call { .. }));
    calls.sort_by_key(|&c| ctx.expr_diagnostic_range(c).start());
    let mut lambdas = find_all_exprs(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    lambdas.sort_by_key(|&l| ctx.expr_diagnostic_range(l).start());
    assert_eq!(calls.len(), 2);
    assert_eq!(lambdas.len(), 2);

    // Lambda 0: LambdaReturnNotConvertible IS in LAMBDA_BODY_KINDS -> reported_at remapped to call 0.
    let Expr::Lambda { body: body0, .. } = ctx.bwsm.body.exprs[lambdas[0]] else {
        panic!("expected lambda 0");
    };
    ctx.in_progress
        .record_expr(body0, InferTy::Resolved(java_string(ctx.db)));
    ctx.lambda_targets.insert(lambdas[0], java_int(ctx.db));
    ctx.lambda_inference_sites.insert(lambdas[0], calls[0]);

    // Lambda 1: LambdaBodyNotStatementExpression is NOT in LAMBDA_BODY_KINDS -> reported_at stays None.
    ctx.lambda_targets.insert(lambdas[1], java_unit(ctx.db));
    ctx.lambda_inference_sites.insert(lambdas[1], calls[1]);

    check_java_lambda_congruence(&mut ctx);
    assert_eq!(ctx.in_progress.diagnostics.len(), 2);

    let remapped = &ctx.in_progress.diagnostics[0];
    assert_eq!(remapped.kind, DiagnosticKind::LambdaReturnNotConvertible);
    let expected_at = *ctx
        .java_sites()
        .invocation_position_in_body(&calls[0])
        .expect("call 0 must have invocation position");
    assert_eq!(
        remapped.context.as_ref().and_then(|c| c.reported_at),
        Some(expected_at),
        "LAMBDA_BODY_KINDS diagnostic must report at enclosing generic invocation site"
    );

    let unremapped = &ctx.in_progress.diagnostics[1];
    assert_eq!(
        unremapped.kind,
        DiagnosticKind::LambdaBodyNotStatementExpression
    );
    assert_eq!(
        unremapped.context.as_ref().and_then(|c| c.reported_at),
        None,
        "non-LAMBDA_BODY_KINDS diagnostic must keep reported_at untouched"
    );
}
