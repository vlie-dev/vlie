// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for method-reference qualifiers, array constructor references, SAM
//! return checks, member class arguments, and Kotlin local/anonymous function types.

use vlie_hir_queries::Expr;
use vlie_inference_invocation_checks::functional_argument_checks::{
    array_constructor_ref_type, declared_function_type, member_class_args, method_ref_qualifier,
    method_ref_type_args, reference_candidates, sam_return_is_unsolved, value_function_params,
    written_receiver,
};
use vlie_salsa::TestDb;
use vlie_type_model::{
    InferTy, InferVarFlavour, InferVarId, InferenceVarId, Nullability, PrimitiveType, Type,
    TypeArg, TypeKind,
};

use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, context_for, find_all_exprs,
    find_expr, resolve_class,
};

// ── array_constructor_ref_type ─────────────────────────────────────────────

#[test]
fn array_constructor_ref_type_resolves_valid_arrays_and_rejects_unknown_or_non_array_refs() {
    let (mut db, sf) = TestDb::single_java(
        "class C {\n\
             void m(String s) {\n\
                 Object a = int[]::new;\n\
                 Object b = String[][]::new;\n\
                 Object c = UnknownType[]::new;\n\
                 Object d = String::new;\n\
                 Object e = int[]::clone;\n\
                 Object f = s::toString;\n\
                 Object g = s;\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 0, 0);

    let refs = find_all_exprs(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    assert_eq!(refs.len(), 6);
    let path = find_expr(&ctx, |e| matches!(e, Expr::Path(_)));

    // int[]::new -> Some(int[])
    let int_arr = array_constructor_ref_type(&ctx, refs[0]).expect("int[]::new must resolve");
    assert!(matches!(
        int_arr.kind(ctx.db),
        TypeKind::Array(elem) if matches!(elem.kind(ctx.db), TypeKind::Primitive(PrimitiveType::Int))
    ));

    // String[][]::new -> Some(String[][])
    let str_2d = array_constructor_ref_type(&ctx, refs[1]).expect("String[][]::new must resolve");
    let string_id = resolve_class(ctx.db, "java.lang", "String");
    assert!(matches!(
        str_2d.kind(ctx.db),
        TypeKind::Array(outer) if matches!(
            outer.kind(ctx.db),
            TypeKind::Array(inner) if matches!(inner.kind(ctx.db), TypeKind::Applied { base, .. } if *base == string_id)
        )
    ));

    // UnknownType[]::new, String::new, int[]::clone, s::toString, and non-MethodRef -> None.
    assert!(array_constructor_ref_type(&ctx, refs[2]).is_none());
    assert!(array_constructor_ref_type(&ctx, refs[3]).is_none());
    assert!(array_constructor_ref_type(&ctx, refs[4]).is_none());
    assert!(array_constructor_ref_type(&ctx, refs[5]).is_none());
    assert!(array_constructor_ref_type(&ctx, path).is_none());
}

// ── method_ref_qualifier & method_ref_type_args & reference_candidates ─────

#[test]
fn method_ref_qualifier_distinguishes_value_receiver_type_name_type_param_and_type_ref() {
    let (mut db, sf) = TestDb::single_java(
        "class Box<T> {\n\
             void m(String s) {\n\
                 Object a = s::toString;\n\
                 Object b = String::valueOf;\n\
                 Object c = T::toString;\n\
                 Object d = Box<String>::new;\n\
                 Object e = int[]::new;\n\
                 Object f = s;\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 0);

    let refs = find_all_exprs(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    assert_eq!(refs.len(), 5);
    let string_id = resolve_class(ctx.db, "java.lang", "String");
    let box_id = resolve_class(ctx.db, "", "Box");
    let string_ty = applied_ty(ctx.db, string_id, &[], Nullability::Unknown);

    // 1. Value receiver `s::toString`: unsolved inference var receiver yields None,
    //    explicit `resolved_receiver` overrides `expr_ty`, and resolved expr yields (String, true).
    let Expr::MethodRef {
        receiver: Some(recv_s),
        ..
    } = ctx.bwsm.body.exprs[refs[0]]
    else {
        panic!("expected receiver expr on s::toString");
    };
    ctx.in_progress
        .record_expr(recv_s, InferTy::Var(InferenceVarId::new(0)));
    assert!(method_ref_qualifier(&ctx, refs[0], None).is_none());
    assert_eq!(
        method_ref_qualifier(&ctx, refs[0], Some(string_ty)),
        Some((string_ty, true))
    );
    ctx.in_progress
        .record_expr(recv_s, InferTy::Resolved(string_ty));
    assert_eq!(
        method_ref_qualifier(&ctx, refs[0], None),
        Some((string_ty, true))
    );

    // 2. Type-name receiver `String::valueOf` when `is_type_name` is set yields has_expr = false.
    let Expr::MethodRef {
        receiver: Some(recv_str_type),
        ..
    } = ctx.bwsm.body.exprs[refs[1]]
    else {
        panic!("expected receiver expr on String::valueOf");
    };
    ctx.in_progress
        .record_expr(recv_str_type, InferTy::Resolved(string_ty));
    ctx.in_progress.record_type_name(recv_str_type, string_id);
    assert_eq!(
        method_ref_qualifier(&ctx, refs[1], None),
        Some((string_ty, false))
    );

    // 3. Bare `T::toString` whose receiver path failed to resolve as a value recovers TypeParam `T`.
    let Expr::MethodRef {
        receiver: Some(recv_t),
        ..
    } = ctx.bwsm.body.exprs[refs[2]]
    else {
        panic!("expected receiver expr on T::toString");
    };
    ctx.in_progress
        .record_expr(recv_t, InferTy::Resolved(Type::new_error(ctx.db)));
    let (t_ty, t_has_expr) =
        method_ref_qualifier(&ctx, refs[2], None).expect("T::toString must recover type param");
    assert!(!t_has_expr);
    assert!(matches!(
        t_ty.kind(ctx.db),
        TypeKind::TypeParam { owner, index: 0 } if *owner == box_id
    ));

    // 4. Parameterized `Box<String>::new` uses TypeRef qualifier with has_expr = false.
    let (box_ty, box_has_expr) =
        method_ref_qualifier(&ctx, refs[3], None).expect("Box<String>::new must resolve");
    assert!(!box_has_expr);
    assert!(matches!(
        box_ty.kind(ctx.db),
        TypeKind::Applied { base, args, .. } if *base == box_id && args.len() == 1
    ));

    // 5. Array `int[]::new` and non-MethodRef return None.
    assert!(method_ref_qualifier(&ctx, refs[4], None).is_none());
    let path = find_expr(&ctx, |e| matches!(e, Expr::Path(_)));
    assert!(method_ref_qualifier(&ctx, path, None).is_none());
}

#[test]
fn method_ref_type_args_resolves_explicit_type_arguments_and_empty_when_absent() {
    let (mut db, sf) = TestDb::single_java(
        "class Helper {\n\
             static <A, B> void pair(A a, B b) {}\n\
             void m() {\n\
                 Object a = Helper::<String, Integer>pair;\n\
                 Object b = Helper::pair;\n\
                 int x = 1;\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 0, 1);

    let refs = find_all_exprs(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    assert_eq!(refs.len(), 2);
    let lit = find_expr(&ctx, |e| matches!(e, Expr::Literal(_)));

    let explicit = method_ref_type_args(&ctx, refs[0]);
    assert_eq!(explicit.len(), 2);
    let string_id = resolve_class(ctx.db, "java.lang", "String");
    let integer_id = resolve_class(ctx.db, "java.lang", "Integer");
    assert!(matches!(
        explicit[0].kind(ctx.db),
        TypeKind::Applied { base, .. } if *base == string_id
    ));
    assert!(matches!(
        explicit[1].kind(ctx.db),
        TypeKind::Applied { base, .. } if *base == integer_id
    ));

    assert!(method_ref_type_args(&ctx, refs[1]).is_empty());
    assert!(method_ref_type_args(&ctx, lit).is_empty());
}

#[test]
fn reference_candidates_lists_matching_methods_and_empty_for_missing_or_array() {
    let (mut db, sf) = TestDb::single_java(
        "class Ops {\n\
             static void ping() {}\n\
             static void ping(int x) {}\n\
             void m() {\n\
                 Object a = Ops::ping;\n\
                 Object b = int[]::new;\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 2);

    let refs = find_all_exprs(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    let ops_id = resolve_class(ctx.db, "", "Ops");
    let ops_ty = applied_ty(ctx.db, ops_id, &[], Nullability::Unknown);
    let Expr::MethodRef {
        receiver: Some(recv_ops),
        ..
    } = ctx.bwsm.body.exprs[refs[0]]
    else {
        panic!("expected Ops receiver");
    };
    ctx.in_progress
        .record_expr(recv_ops, InferTy::Resolved(ops_ty));
    ctx.in_progress.record_type_name(recv_ops, ops_id);

    let found = reference_candidates(&ctx, refs[0], "ping");
    assert_eq!(found.len(), 2, "both ping overloads must be returned");
    assert!(reference_candidates(&ctx, refs[0], "doesNotExist").is_empty());
    assert!(reference_candidates(&ctx, refs[1], "new").is_empty());
}

// ── member_class_args ──────────────────────────────────────────────────────

#[test]
fn member_class_args_extracts_direct_inherited_and_wildcard_captured_arguments() {
    let (mut db, sf) = TestDb::single_java(
        "interface Base<A, B> {}\n\
         interface Swapped<X, Y> extends Base<Y, X> {}\n\
         class Use { void m() {} }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 2, 0);

    let base_id = resolve_class(ctx.db, "", "Base");
    let swapped_id = resolve_class(ctx.db, "", "Swapped");
    let string_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "java.lang", "String"),
        &[],
        Nullability::Unknown,
    );
    let number_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "java.lang", "Number"),
        &[],
        Nullability::Unknown,
    );

    // None receiver -> empty.
    assert!(member_class_args(&ctx, base_id, None).is_empty());

    // Direct owner match `Base<String, Number>`.
    let direct = applied_ty(
        ctx.db,
        base_id,
        &[TypeArg::Invariant(string_ty), TypeArg::Invariant(number_ty)],
        Nullability::Unknown,
    );
    assert_eq!(
        member_class_args(&ctx, base_id, Some(direct)),
        vec![string_ty, number_ty]
    );

    // Supertype projection `Swapped<String, Number>` -> `Base<Number, String>` preserves reordering.
    let swapped = applied_ty(
        ctx.db,
        swapped_id,
        &[TypeArg::Invariant(string_ty), TypeArg::Invariant(number_ty)],
        Nullability::Unknown,
    );
    assert_eq!(
        member_class_args(&ctx, base_id, Some(swapped)),
        vec![number_ty, string_ty]
    );

    // Wildcard receiver argument `? extends Number` captures to its upper bound `Number`.
    let wild = applied_ty(
        ctx.db,
        base_id,
        &[TypeArg::Covariant(number_ty), TypeArg::Invariant(string_ty)],
        Nullability::Unknown,
    );
    assert_eq!(
        member_class_args(&ctx, base_id, Some(wild)),
        vec![number_ty, string_ty]
    );

    // Raw receiver yields empty args.
    let raw = applied_ty(ctx.db, base_id, &[], Nullability::Unknown);
    assert!(member_class_args(&ctx, base_id, Some(raw)).is_empty());
}

// ── sam_return_is_unsolved ─────────────────────────────────────────────────

#[test]
fn sam_return_is_unsolved_checks_inference_variable_in_sam_return_position() {
    let (mut db, sf) = TestDb::single_java(
        "interface Supplier<R> { R get(); }\n\
         class Plain { void notSam() {} }\n\
         class Use { void m() {} }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 2, 0);

    let supplier_id = resolve_class(ctx.db, "", "Supplier");
    let plain_id = resolve_class(ctx.db, "", "Plain");
    let string_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "java.lang", "String"),
        &[],
        Nullability::Unknown,
    );
    let unsolved_var = Type::new(
        ctx.db,
        TypeKind::InferVar {
            id: InferVarId(0),
            flavour: InferVarFlavour::Invocation,
        },
        Nullability::Unknown,
    );

    let unsolved_supplier = applied_ty(
        ctx.db,
        supplier_id,
        &[TypeArg::Invariant(unsolved_var)],
        Nullability::Unknown,
    );
    let solved_supplier = applied_ty(
        ctx.db,
        supplier_id,
        &[TypeArg::Invariant(string_ty)],
        Nullability::Unknown,
    );
    let plain_ty = applied_ty(ctx.db, plain_id, &[], Nullability::Unknown);

    assert!(sam_return_is_unsolved(&ctx, unsolved_supplier));
    assert!(!sam_return_is_unsolved(&ctx, solved_supplier));
    assert!(!sam_return_is_unsolved(&ctx, plain_ty));
}

// ── declared_function_type, written_receiver, value_function_params ────────

#[test]
fn declared_function_type_and_written_receiver_cover_kotlin_local_and_anonymous_functions() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Host\n\
         fun outer() {\n\
             val lambda = { x: Int -> x }\n\
             val exprNoRet = fun(x: Int) = x\n\
             val blockUnit = fun Host.(x: Int) {}\n\
             val explicitRet = fun(x: Int): String { return \"\" }\n\
         }",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 1, 0);

    let lambdas = find_all_exprs(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    assert_eq!(lambdas.len(), 4);
    let host_id = resolve_class(ctx.db, "", "Host");
    let int_id = resolve_class(ctx.db, "kotlin", "Int");
    let string_id = resolve_class(ctx.db, "kotlin", "String");
    let unit_id = resolve_class(ctx.db, "kotlin", "Unit");

    // Regular lambda is not a function expression -> None.
    assert!(declared_function_type(&ctx, lambdas[0]).is_none());
    assert!(written_receiver(&ctx, lambdas[0]).is_none());

    // Expression-body anonymous function without explicit return type -> None.
    assert!(declared_function_type(&ctx, lambdas[1]).is_none());

    // Block-body anonymous function with receiver `fun Host.(x: Int) {}` defaults return to Unit.
    let recv = written_receiver(&ctx, lambdas[2]).expect("expected Host receiver");
    assert!(matches!(
        recv.kind(ctx.db),
        TypeKind::Applied { base, .. } if *base == host_id
    ));
    let block_fn = declared_function_type(&ctx, lambdas[2]).expect("block fun must have type");
    let TypeKind::Function {
        receiver,
        params,
        ret,
        suspend,
    } = block_fn.kind(ctx.db)
    else {
        panic!("expected Function type, got {:?}", block_fn.kind(ctx.db));
    };
    assert!(!suspend);
    assert_eq!(*receiver, Some(recv));
    assert_eq!(params.len(), 1);
    assert!(matches!(
        params[0].kind(ctx.db),
        TypeKind::Applied { base, .. } if *base == int_id
    ));
    assert!(
        matches!(ret.kind(ctx.db), TypeKind::Unit)
            || matches!(ret.kind(ctx.db), TypeKind::Applied { base, .. } if *base == unit_id)
    );

    // Explicit return type `fun(x: Int): String` preserves String return and no receiver.
    let explicit_fn =
        declared_function_type(&ctx, lambdas[3]).expect("explicit return fun must have type");
    let TypeKind::Function {
        receiver,
        params,
        ret,
        ..
    } = explicit_fn.kind(ctx.db)
    else {
        panic!("expected Function type");
    };
    assert!(receiver.is_none());
    assert_eq!(params.len(), 1);
    assert!(matches!(
        ret.kind(ctx.db),
        TypeKind::Applied { base, .. } if *base == string_id
    ));
}

#[test]
fn value_function_params_returns_params_when_no_context_params_exist() {
    let (mut db, sf) = TestDb::single_kotlin(
        "fun outer() {\n\
             val f = { x: Int -> x }\n\
         }",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 0, 0);

    let lambda = find_expr(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    let int_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let str_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );

    let result = value_function_params(&ctx, lambda, vec![int_ty, str_ty]);
    assert_eq!(result.as_ref(), &[int_ty, str_ty]);
}

#[test]
fn value_function_params_prepends_context_params_using_attributed_binding_or_written_fallback() {
    let (mut db, sf) = TestDb::single_kotlin(
        "fun outer() {\n\
             val f = context(prefix: String, count: Int) fun(flag: Boolean): String = prefix\n\
         }",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 0);

    let lambda = find_expr(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    let any_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Any"),
        &[],
        Nullability::NotNull,
    );
    let str_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let int_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let bool_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Boolean"),
        &[],
        Nullability::NotNull,
    );

    // 1. Neither context parameter has an attributed binding type yet: falls back to written types
    //    prepended in declaration order before regular parameters.
    let written_only = value_function_params(&ctx, lambda, vec![bool_ty]);
    assert_eq!(written_only.as_ref(), &[str_ty, int_ty, bool_ty]);

    let prefix_binding = ctx
        .bwsm
        .body
        .bindings
        .iter()
        .find_map(|(id, b)| (b.name.as_str() == "prefix").then_some(id))
        .expect("expected `prefix` context binding");
    let count_binding = ctx
        .bwsm
        .body
        .bindings
        .iter()
        .find_map(|(id, b)| (b.name.as_str() == "count").then_some(id))
        .expect("expected `count` context binding");

    // 2. Attributed binding type on `prefix` takes precedence while `count` still falls back to written `Int`.
    ctx.binding_types
        .insert(prefix_binding, InferTy::Resolved(any_ty));
    let mixed = value_function_params(&ctx, lambda, vec![bool_ty]);
    assert_eq!(mixed.as_ref(), &[any_ty, int_ty, bool_ty]);

    // 3. Unresolved var on `count` still falls back to written `Int`, while resolved overrides it.
    let var = ctx.table.fresh_var();
    ctx.binding_types.insert(count_binding, var);
    let with_var = value_function_params(&ctx, lambda, vec![bool_ty]);
    assert_eq!(with_var.as_ref(), &[any_ty, int_ty, bool_ty]);

    ctx.binding_types
        .insert(count_binding, InferTy::Resolved(str_ty));
    let both_attributed = value_function_params(&ctx, lambda, vec![bool_ty]);
    assert_eq!(both_attributed.as_ref(), &[any_ty, str_ty, bool_ty]);
}

#[test]
fn written_receiver_returns_none_for_non_lambda_expression() {
    let (mut db, sf) = TestDb::single_kotlin("fun outer() { 1 }");
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 0, 0);
    let lit = find_expr(&ctx, |e| matches!(e, Expr::Literal(_)));
    assert!(written_receiver(&ctx, lit).is_none());
}
