// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_inference_invocation_checks::assignment_and_nullability_checks`.

use smol_str::SmolStr;
use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::Expr;
use vlie_inference_context::context::CallableRefMeta;
use vlie_inference_invocation_checks::assignment_and_nullability_checks::{
    check_component_on_nullable, check_iterator_on_nullable, check_java_assignment,
    check_unsafe_callable_reference, known_unsafe_call_receiver, receiver_is_local,
    report_unsafe_call, report_unsafe_infix_call,
};
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TestDb;
use vlie_type_model::{
    InferTy, InferVarFlavour, InferVarId, InferenceVarId, Nullability, PrimitiveType, Type,
    TypeKind,
};

use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, context_for, find_all_exprs,
    find_expr, member_index_named, resolve_class,
};

fn kotlin_string_ty<'db>(db: &'db dyn vlie_salsa::Db, nullability: Nullability) -> Type<'db> {
    let string_id = resolve_class(db, "kotlin", "String");
    applied_ty(db, string_id, &[], nullability)
}

fn java_prim<'db>(db: &'db dyn vlie_salsa::Db, prim: PrimitiveType) -> Type<'db> {
    Type::new(db, TypeKind::Primitive(prim), Nullability::NotNull)
}

// ── receiver_is_local ──────────────────────────────────────────────────────

#[test]
fn receiver_is_local_accepts_direct_parameter_and_local_variable() {
    let (mut db, sf) = TestDb::single_kotlin(
        "fun f(p: String?) {\n\
             val x: String? = p\n\
             x\n\
             p\n\
             \"lit\"\n\
         }",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 0, 0);

    let paths = find_all_exprs(&ctx, |e| matches!(e, Expr::Path(_)));
    let lit = find_expr(&ctx, |e| matches!(e, Expr::Literal(_)));

    assert!(paths.len() >= 2, "expected parameter and local path reads");
    for path in paths {
        assert!(
            receiver_is_local(&ctx, path),
            "direct local/parameter path must satisfy receiver_is_local"
        );
    }
    assert!(
        !receiver_is_local(&ctx, lit),
        "string literal must not satisfy receiver_is_local"
    );
}

#[test]
fn receiver_is_local_accepts_grounded_captured_local_and_rejects_ungrounded() {
    let (mut db, sf) = TestDb::single_kotlin("fun f() { 1 }");
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 0);
    let expr = find_expr(&ctx, |e| matches!(e, Expr::Literal(_)));

    let captured = ResolvedName::Captured {
        binding: vlie_hir_queries::BindingId::from_raw(la_arena::RawIdx::from_u32(0)),
        owner: ctx.func,
    };
    ctx.in_progress.path_resolutions.insert(expr, captured);

    // Without a resolved expression type, captured local is not grounded.
    assert!(!receiver_is_local(&ctx, expr));

    // With an error type, still not grounded.
    ctx.in_progress
        .record_expr(expr, InferTy::Resolved(Type::new_error(ctx.db)));
    assert!(!receiver_is_local(&ctx, expr));

    // With a solver variable in the type, still not grounded.
    let infer_var_ty = Type::new(
        ctx.db,
        TypeKind::InferVar {
            id: InferVarId(0),
            flavour: InferVarFlavour::Invocation,
        },
        Nullability::Nullable,
    );
    ctx.in_progress
        .record_expr(expr, InferTy::Resolved(infer_var_ty));
    assert!(!receiver_is_local(&ctx, expr));

    // With a concrete resolved type, captured local is grounded.
    let nullable_str = kotlin_string_ty(ctx.db, Nullability::Nullable);
    ctx.in_progress
        .record_expr(expr, InferTy::Resolved(nullable_str));
    assert!(receiver_is_local(&ctx, expr));
}

#[test]
fn receiver_is_local_accepts_grounded_implicit_it_in_lambda() {
    let (mut db, sf) = TestDb::single_kotlin(
        "fun take(f: (String?) -> Unit) {}\n\
         fun f() { take { it } }",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 0);

    let it_expr = find_expr(
        &ctx,
        |e| matches!(e, Expr::Path(p) if p.segments.len() == 1 && p.segments[0] == "it"),
    );
    // Ungrounded implicit `it` returns false.
    assert!(!receiver_is_local(&ctx, it_expr));

    let nullable_str = kotlin_string_ty(ctx.db, Nullability::Nullable);
    ctx.in_progress
        .record_expr(it_expr, InferTy::Resolved(nullable_str));
    assert!(receiver_is_local(&ctx, it_expr));
}

// ── check_component_on_nullable ────────────────────────────────────────────

#[test]
fn check_component_on_nullable_emits_once_per_receiver_and_skips_non_nullable_or_non_local() {
    let (mut db, sf) = TestDb::single_kotlin(
        "fun f(a: String?, b: String?) {\n\
             a\n\
             b\n\
             \"nonlocal\"\n\
         }",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 0);

    let paths = find_all_exprs(&ctx, |e| matches!(e, Expr::Path(_)));
    let a = paths[0];
    let b = paths[1];
    let lit = find_expr(&ctx, |e| matches!(e, Expr::Literal(_)));

    let nullable_str = InferTy::Resolved(kotlin_string_ty(ctx.db, Nullability::Nullable));
    let non_null_str = InferTy::Resolved(kotlin_string_ty(ctx.db, Nullability::NotNull));
    let unknown_str = InferTy::Resolved(kotlin_string_ty(ctx.db, Nullability::Unknown));

    // Non-local receiver is skipped.
    check_component_on_nullable(&mut ctx, lit, &nullable_str);
    assert!(ctx.in_progress.diagnostics.is_empty());

    // Non-null and platform receivers are skipped.
    check_component_on_nullable(&mut ctx, a, &non_null_str);
    check_component_on_nullable(&mut ctx, a, &unknown_str);
    assert!(ctx.in_progress.diagnostics.is_empty());

    // First component on nullable local `a` emits K12010 anchored on `a`.
    check_component_on_nullable(&mut ctx, a, &nullable_str);
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KComponentFunctionOnNullable
    );
    assert_eq!(
        ctx.in_progress.diagnostics[0].range,
        ctx.expr_diagnostic_range(a)
    );

    // Second component on the same receiver `a` is deduplicated.
    check_component_on_nullable(&mut ctx, a, &nullable_str);
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);

    // Distinct nullable receiver `b` emits its own diagnostic.
    check_component_on_nullable(&mut ctx, b, &nullable_str);
    assert_eq!(ctx.in_progress.diagnostics.len(), 2);
    assert_eq!(
        ctx.in_progress.diagnostics[1].range,
        ctx.expr_diagnostic_range(b)
    );

    // Rolling back diagnostics (as speculative inference does) lets a later real check emit again.
    ctx.in_progress.diagnostics.truncate(1);
    check_component_on_nullable(&mut ctx, b, &nullable_str);
    assert_eq!(ctx.in_progress.diagnostics.len(), 2);
}

// ── check_iterator_on_nullable ─────────────────────────────────────────────

#[test]
fn check_iterator_on_nullable_emits_for_nullable_local_and_formats_display_type() {
    let (mut db, sf) = TestDb::single_kotlin(
        "fun f(xs: String?) {\n\
             xs\n\
             \"literal\"\n\
         }",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 0);

    let xs = find_expr(&ctx, |e| matches!(e, Expr::Path(_)));
    let lit = find_expr(&ctx, |e| matches!(e, Expr::Literal(_)));

    let nullable_str = InferTy::Resolved(kotlin_string_ty(ctx.db, Nullability::Nullable));
    let non_null_str = InferTy::Resolved(kotlin_string_ty(ctx.db, Nullability::NotNull));
    let err_ty = InferTy::Resolved(Type::new_error(ctx.db));

    // Non-local, non-null, and error receivers stay silent.
    check_iterator_on_nullable(&mut ctx, lit, &nullable_str);
    check_iterator_on_nullable(&mut ctx, xs, &non_null_str);
    check_iterator_on_nullable(&mut ctx, xs, &err_ty);
    assert!(ctx.in_progress.diagnostics.is_empty());

    // Nullable local emits K12009 anchored on `xs` with its nullable display name.
    check_iterator_on_nullable(&mut ctx, xs, &nullable_str);
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    let diag = &ctx.in_progress.diagnostics[0];
    assert_eq!(diag.kind, DiagnosticKind::KIteratorOnNullable);
    assert_eq!(diag.range, ctx.expr_diagnostic_range(xs));
    assert_eq!(diag.args.as_ref(), &[SmolStr::new("String?")]);
}

// ── check_unsafe_callable_reference ────────────────────────────────────────

#[test]
fn check_unsafe_callable_reference_honors_nullable_extension_flag_and_local_receiver() {
    let (mut db, sf) = TestDb::single_kotlin(
        "fun f(s: String?) {\n\
             s::length\n\
             \"lit\"::length\n\
         }",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 0);

    let refs = find_all_exprs(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    assert_eq!(refs.len(), 2);
    let local_ref = refs[0];
    let literal_ref = refs[1];
    let Expr::MethodRef {
        receiver: Some(local_recv),
        ..
    } = ctx.bwsm.body.exprs[local_ref]
    else {
        panic!("expected local receiver on first method ref");
    };
    let Expr::MethodRef {
        receiver: Some(lit_recv),
        ..
    } = ctx.bwsm.body.exprs[literal_ref]
    else {
        panic!("expected literal receiver on second method ref");
    };

    let nullable_str = InferTy::Resolved(kotlin_string_ty(ctx.db, Nullability::Nullable));
    let non_null_str = InferTy::Resolved(kotlin_string_ty(ctx.db, Nullability::NotNull));

    // Non-local receiver and non-null receiver are silent.
    check_unsafe_callable_reference(&mut ctx, literal_ref, lit_recv, &nullable_str);
    check_unsafe_callable_reference(&mut ctx, local_ref, local_recv, &non_null_str);
    assert!(ctx.in_progress.diagnostics.is_empty());

    // Extension callable reference accepting nullable receiver suppresses K12011.
    ctx.kotlin_callable_refs.insert(
        local_ref,
        CallableRefMeta {
            property_mutable: None,
            adapted: false,
            accepts_nullable_receiver: true,
        },
    );
    check_unsafe_callable_reference(&mut ctx, local_ref, local_recv, &nullable_str);
    assert!(ctx.in_progress.diagnostics.is_empty());

    // Extension or member rejecting nullable receiver emits K12011 on the receiver.
    ctx.kotlin_callable_refs.insert(
        local_ref,
        CallableRefMeta {
            property_mutable: None,
            adapted: false,
            accepts_nullable_receiver: false,
        },
    );
    check_unsafe_callable_reference(&mut ctx, local_ref, local_recv, &nullable_str);
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    let diag = &ctx.in_progress.diagnostics[0];
    assert_eq!(diag.kind, DiagnosticKind::KUnsafeCallableReference);
    assert_eq!(diag.range, ctx.expr_diagnostic_range(local_recv));
    assert_eq!(diag.args.as_ref(), &[SmolStr::new("String?")]);
}

// ── known_unsafe_call_receiver ─────────────────────────────────────────────

#[test]
fn known_unsafe_call_receiver_accepts_clean_branching_and_cast_and_rejects_error_or_unsolved() {
    let (mut db, sf) = TestDb::single_kotlin(
        "fun f(c: Boolean, x: Any?) {\n\
             x as String?\n\
             if (c) null else \"a\"\n\
             when (c) { true -> null else -> \"a\" }\n\
             x ?: null\n\
             try { null } catch (e: Any) { \"a\" }\n\
             123\n\
         }",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 0, 0);

    let cast = find_expr(&ctx, |e| matches!(e, Expr::Cast { .. }));
    let if_expr = find_expr(&ctx, |e| matches!(e, Expr::If { .. }));
    let match_expr = find_expr(&ctx, |e| matches!(e, Expr::Match { .. }));
    let elvis = find_expr(&ctx, |e| matches!(e, Expr::Elvis { .. }));
    let try_expr = find_expr(&ctx, |e| matches!(e, Expr::Try { .. }));
    let lit = find_expr(&ctx, |e| matches!(e, Expr::Literal(_)));

    let clean_nullable = InferTy::Resolved(kotlin_string_ty(ctx.db, Nullability::Nullable));
    let error_ty = InferTy::Resolved(Type::new_error(ctx.db));
    let solver_ty = InferTy::Resolved(Type::new(
        ctx.db,
        TypeKind::InferVar {
            id: InferVarId(1),
            flavour: InferVarFlavour::Invocation,
        },
        Nullability::Nullable,
    ));

    for expr in [cast, if_expr, match_expr, elvis, try_expr] {
        assert!(
            known_unsafe_call_receiver(&ctx, expr, &clean_nullable),
            "clean resolved branching/cast expr must be a known receiver"
        );
        assert!(!known_unsafe_call_receiver(&ctx, expr, &error_ty));
        assert!(!known_unsafe_call_receiver(&ctx, expr, &solver_ty));
        assert!(!known_unsafe_call_receiver(
            &ctx,
            expr,
            &InferTy::Var(InferenceVarId::new(0))
        ));
    }
    assert!(!known_unsafe_call_receiver(&ctx, lit, &clean_nullable));
}

#[test]
fn known_unsafe_call_receiver_accepts_resolved_property_and_completed_generic_call() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Box {\n\
             val prop: String? = null\n\
             fun <T> get(): T? = null\n\
         }\n\
         fun f(b: Box) {\n\
             b.prop\n\
             b.get<String>()\n\
         }",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 0);

    let box_id = resolve_class(ctx.db, "", "Box");
    let field_expr = find_expr(&ctx, |e| matches!(e, Expr::FieldAccess { .. }));
    let call_expr = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));
    let nullable_str = kotlin_string_ty(ctx.db, Nullability::Nullable);
    let non_null_str = kotlin_string_ty(ctx.db, Nullability::NotNull);
    let recv_ty = InferTy::Resolved(nullable_str);

    // Unresolved field access and call without completed type args are rejected.
    assert!(!known_unsafe_call_receiver(&ctx, field_expr, &recv_ty));
    assert!(!known_unsafe_call_receiver(&ctx, call_expr, &recv_ty));

    // Resolved field access with clean type is accepted; error type is rejected.
    ctx.in_progress
        .field_resolutions
        .insert(field_expr, Some((box_id, 0)));
    assert!(known_unsafe_call_receiver(&ctx, field_expr, &recv_ty));
    assert!(!known_unsafe_call_receiver(
        &ctx,
        field_expr,
        &InferTy::Resolved(Type::new_error(ctx.db))
    ));

    // Call with solver-state type arg is rejected; completed clean type arg is accepted.
    let solver_arg = Type::new(
        ctx.db,
        TypeKind::InferVar {
            id: InferVarId(2),
            flavour: InferVarFlavour::Invocation,
        },
        Nullability::NotNull,
    );
    ctx.in_progress
        .method_type_args
        .insert(call_expr, (box_id, vec![solver_arg]));
    assert!(!known_unsafe_call_receiver(&ctx, call_expr, &recv_ty));

    ctx.in_progress
        .method_type_args
        .insert(call_expr, (box_id, vec![non_null_str]));
    assert!(known_unsafe_call_receiver(&ctx, call_expr, &recv_ty));
}

#[test]
fn known_unsafe_call_receiver_accepts_non_generic_operator_call_with_nullable_result() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Bag {\n\
             operator fun get(i: Int): String? = null\n\
             operator fun get(i: Int, j: Int): String? = null\n\
             operator fun <T> plus(x: Int): T? = null\n\
         }\n\
         fun f(bag: Bag) {\n\
             bag[0]\n\
             bag[0, 1]\n\
             bag + 1\n\
         }",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 0);

    let bag_id = resolve_class(ctx.db, "", "Bag");
    let get_idx = member_index_named(ctx.db, bag_id, "get");
    let plus_idx = member_index_named(ctx.db, bag_id, "plus");

    let single_index = find_expr(&ctx, |e| matches!(e, Expr::Index { .. }));
    let multi_index = find_expr(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name == "get"),
    );
    let plus_expr = find_expr(&ctx, |e| matches!(e, Expr::BinaryOp { .. }));

    let nullable_str = InferTy::Resolved(kotlin_string_ty(ctx.db, Nullability::Nullable));
    let non_null_str = InferTy::Resolved(kotlin_string_ty(ctx.db, Nullability::NotNull));

    // Without call resolution, operator result is not known.
    assert!(!known_unsafe_call_receiver(
        &ctx,
        single_index,
        &nullable_str
    ));
    assert!(!known_unsafe_call_receiver(
        &ctx,
        multi_index,
        &nullable_str
    ));

    // Non-generic `get` operator (both single-index Expr::Index and multi-index Expr::Call)
    // with nullable clean result is accepted; non-null returns false on the operator path.
    ctx.in_progress
        .call_resolutions
        .insert(single_index, Some((bag_id, get_idx)));
    ctx.in_progress
        .call_resolutions
        .insert(multi_index, Some((bag_id, get_idx)));
    assert!(known_unsafe_call_receiver(
        &ctx,
        single_index,
        &nullable_str
    ));
    assert!(known_unsafe_call_receiver(&ctx, multi_index, &nullable_str));
    assert!(!known_unsafe_call_receiver(
        &ctx,
        single_index,
        &non_null_str
    ));

    // Generic `plus` operator without completed type args is rejected, then accepted once completed.
    ctx.in_progress
        .call_resolutions
        .insert(plus_expr, Some((bag_id, plus_idx)));
    assert!(!known_unsafe_call_receiver(&ctx, plus_expr, &nullable_str));
    ctx.in_progress.method_type_args.insert(
        plus_expr,
        (bag_id, vec![kotlin_string_ty(ctx.db, Nullability::NotNull)]),
    );
    assert!(known_unsafe_call_receiver(&ctx, plus_expr, &nullable_str));
}

#[test]
fn known_unsafe_call_receiver_accepts_resolved_path_property_read_candidate() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Holder {\n\
             val item: String? = null\n\
             fun action(): String? = null\n\
             fun use() {\n\
                 item\n\
                 action()\n\
             }\n\
         }",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 2);

    let holder_id = resolve_class(ctx.db, "", "Holder");
    let item_idx = member_index_named(ctx.db, holder_id, "item");
    let action_idx = member_index_named(ctx.db, holder_id, "action");
    let path_expr = find_expr(
        &ctx,
        |e| matches!(e, Expr::Path(p) if p.segments.len() == 1 && p.segments[0] == "item"),
    );
    let nullable_str = InferTy::Resolved(kotlin_string_ty(ctx.db, Nullability::Nullable));

    // Method resolution is not a read candidate, so path resolution is rejected.
    ctx.in_progress.path_resolutions.insert(
        path_expr,
        ResolvedName::Member {
            owner: holder_id,
            member_index: action_idx,
        },
    );
    assert!(!known_unsafe_call_receiver(&ctx, path_expr, &nullable_str));

    // Property member resolution is a read candidate and accepted with clean type.
    ctx.in_progress.path_resolutions.insert(
        path_expr,
        ResolvedName::Member {
            owner: holder_id,
            member_index: item_idx,
        },
    );
    assert!(known_unsafe_call_receiver(&ctx, path_expr, &nullable_str));
}

// ── report_unsafe_call & report_unsafe_infix_call ──────────────────────────

#[test]
fn report_unsafe_call_emits_k12004_unless_safe_call_or_unknown_receiver() {
    let (mut db, sf) = TestDb::single_kotlin(
        "fun f(s: String?) {\n\
             s.length\n\
             \"lit\".length\n\
         }",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 0);

    let accesses = find_all_exprs(&ctx, |e| matches!(e, Expr::FieldAccess { .. }));
    assert_eq!(accesses.len(), 2);
    let local_access = accesses[0];
    let lit_access = accesses[1];
    let Expr::FieldAccess {
        receiver: local_recv,
        ..
    } = ctx.bwsm.body.exprs[local_access]
    else {
        panic!("expected local receiver");
    };
    let Expr::FieldAccess {
        receiver: lit_recv, ..
    } = ctx.bwsm.body.exprs[lit_access]
    else {
        panic!("expected literal receiver");
    };

    let nullable_str = InferTy::Resolved(kotlin_string_ty(ctx.db, Nullability::Nullable));
    let non_null_str = InferTy::Resolved(kotlin_string_ty(ctx.db, Nullability::NotNull));

    // Unknown receiver and non-null receiver stay silent.
    report_unsafe_call(&mut ctx, lit_access, lit_recv, &nullable_str);
    report_unsafe_call(&mut ctx, local_access, local_recv, &non_null_str);
    assert!(ctx.in_progress.diagnostics.is_empty());

    // Safe-call inner access suppresses K12004.
    ctx.safe_call_inner.insert(local_access, local_access);
    report_unsafe_call(&mut ctx, local_access, local_recv, &nullable_str);
    assert!(ctx.in_progress.diagnostics.is_empty());
    ctx.safe_call_inner.remove(&local_access);

    // Unsafe call on nullable local emits K12004 anchored on the receiver.
    report_unsafe_call(&mut ctx, local_access, local_recv, &nullable_str);
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    let diag = &ctx.in_progress.diagnostics[0];
    assert_eq!(diag.kind, DiagnosticKind::KUnsafeCall);
    assert_eq!(diag.range, ctx.expr_diagnostic_range(local_recv));
    assert_eq!(diag.args.as_ref(), &[SmolStr::new("String?")]);
}

#[test]
fn report_unsafe_infix_call_emits_k12008_only_for_nullable_local_receiver() {
    let (mut db, sf) = TestDb::single_kotlin(
        "fun f(s: String?) {\n\
             s\n\
             \"lit\"\n\
         }",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 0);

    let s = find_expr(&ctx, |e| matches!(e, Expr::Path(_)));
    let lit = find_expr(&ctx, |e| matches!(e, Expr::Literal(_)));
    let nullable_str = InferTy::Resolved(kotlin_string_ty(ctx.db, Nullability::Nullable));
    let non_null_str = InferTy::Resolved(kotlin_string_ty(ctx.db, Nullability::NotNull));

    report_unsafe_infix_call(&mut ctx, lit, &nullable_str);
    report_unsafe_infix_call(&mut ctx, s, &non_null_str);
    assert!(ctx.in_progress.diagnostics.is_empty());

    report_unsafe_infix_call(&mut ctx, s, &nullable_str);
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    let diag = &ctx.in_progress.diagnostics[0];
    assert_eq!(diag.kind, DiagnosticKind::KUnsafeInfixCall);
    assert_eq!(diag.range, ctx.expr_diagnostic_range(s));
    assert_eq!(diag.args.as_ref(), &[SmolStr::new("String?")]);
}

// ── check_java_assignment ──────────────────────────────────────────────────

#[test]
fn check_java_assignment_distinguishes_valid_widening_constant_narrowing_and_mismatches() {
    let (mut db, sf) = TestDb::single_java(
        "class C {\n\
             void m(int n, long big, String s, Object o) {\n\
                 byte ok = 42;\n\
                 byte overflow = 300;\n\
                 byte nonConst = n;\n\
                 long wide = n;\n\
                 Object up = s;\n\
                 String down = o;\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 0);

    let byte_ty = InferTy::Resolved(java_prim(ctx.db, PrimitiveType::Byte));
    let int_ty = InferTy::Resolved(java_prim(ctx.db, PrimitiveType::Int));
    let long_ty = InferTy::Resolved(java_prim(ctx.db, PrimitiveType::Long));
    let string_ty = InferTy::Resolved(applied_ty(
        ctx.db,
        resolve_class(ctx.db, "java.lang", "String"),
        &[],
        Nullability::Unknown,
    ));
    let object_ty = InferTy::Resolved(applied_ty(
        ctx.db,
        resolve_class(ctx.db, "java.lang", "Object"),
        &[],
        Nullability::Unknown,
    ));

    let lits = find_all_exprs(&ctx, |e| matches!(e, Expr::Literal(_)));
    let paths = find_all_exprs(&ctx, |e| matches!(e, Expr::Path(_)));
    let lit_42 = lits[0];
    let lit_300 = lits[1];
    let path_n = paths[0];
    let path_s = paths[2];
    let path_o = paths[3];

    // Constant `42` fits in `byte`, widening `int -> long` and upcast `String -> Object` succeed.
    check_java_assignment(&mut ctx, lit_42, &int_ty, &byte_ty);
    check_java_assignment(&mut ctx, path_n, &int_ty, &long_ty);
    check_java_assignment(&mut ctx, path_s, &string_ty, &object_ty);
    assert!(
        ctx.in_progress.diagnostics.is_empty(),
        "valid assignment conversions must emit no diagnostics, got {:?}",
        ctx.in_progress.diagnostics
    );

    // Out-of-range constant `300` and non-constant `int -> byte` emit J08002 LossyConversion.
    check_java_assignment(&mut ctx, lit_300, &int_ty, &byte_ty);
    check_java_assignment(&mut ctx, path_n, &int_ty, &byte_ty);
    assert_eq!(ctx.in_progress.diagnostics.len(), 2);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::LossyConversion
    );
    assert_eq!(
        ctx.in_progress.diagnostics[1].kind,
        DiagnosticKind::LossyConversion
    );

    // Incompatible reference assignment `Object -> String` emits J08001 TypeMismatch.
    check_java_assignment(&mut ctx, path_o, &object_ty, &string_ty);
    assert_eq!(ctx.in_progress.diagnostics.len(), 3);
    assert_eq!(
        ctx.in_progress.diagnostics[2].kind,
        DiagnosticKind::TypeMismatch
    );

    // Unknown or error types stay silent.
    let err_ty = InferTy::Resolved(Type::new_error(ctx.db));
    check_java_assignment(&mut ctx, path_o, &err_ty, &string_ty);
    check_java_assignment(
        &mut ctx,
        path_o,
        &object_ty,
        &InferTy::Var(InferenceVarId::new(0)),
    );
    assert_eq!(ctx.in_progress.diagnostics.len(), 3);
}

#[test]
fn check_java_assignment_keeps_type_variables_rigid_and_allows_boxing() {
    let (mut db, sf) = TestDb::single_java(
        "class C<A, B> {\n\
             void m(A a, int n) {\n\
                 a;\n\
                 n;\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 0);

    let owner = resolve_class(ctx.db, "", "C");
    let ty_a = InferTy::Resolved(Type::new(
        ctx.db,
        TypeKind::TypeParam { owner, index: 0 },
        Nullability::Unknown,
    ));
    let ty_b = InferTy::Resolved(Type::new(
        ctx.db,
        TypeKind::TypeParam { owner, index: 1 },
        Nullability::Unknown,
    ));
    let int_ty = InferTy::Resolved(java_prim(ctx.db, PrimitiveType::Int));
    let boxed_int = InferTy::Resolved(applied_ty(
        ctx.db,
        resolve_class(ctx.db, "java.lang", "Integer"),
        &[],
        Nullability::Unknown,
    ));

    let paths = find_all_exprs(&ctx, |e| matches!(e, Expr::Path(_)));
    let path_a = paths[0];
    let path_n = paths[1];

    // Boxing `int -> Integer` and identity `A -> A` succeed.
    check_java_assignment(&mut ctx, path_n, &int_ty, &boxed_int);
    check_java_assignment(&mut ctx, path_a, &ty_a, &ty_a);
    assert!(ctx.in_progress.diagnostics.is_empty());

    // Distinct rigid type variables `A -> B` emit J08001.
    check_java_assignment(&mut ctx, path_a, &ty_a, &ty_b);
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::TypeMismatch
    );
}
