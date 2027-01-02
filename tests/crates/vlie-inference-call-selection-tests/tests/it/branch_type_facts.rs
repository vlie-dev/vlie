// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_inference_call_selection::branch_type_facts`.

use vlie_inference_call_selection::branch_type_facts::{
    complete, is_nothing, is_unknown, join, of_types,
};
use vlie_salsa::{DeclOrigin, FqName, SourceFile, TestDb, TypeId};
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type, TypeArg, TypeKind};

use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, array_ty, context_for, fn_ty,
    member_index_named, resolve_class,
};

fn kotlin_fixture() -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Pair<out A, out B>(val first: A, val second: B)\n\
         class Box<T>(val value: T)\n\
         open class Base\n\
         class Sub : Base()\n\
         class Outer<A> {\n\
             inner class Inner<B>\n\
         }\n\
         class Host {\n\
             fun test() {}\n\
         }\n",
    );
    db.seal_workspace();
    (db, sf)
}

fn host_ctx<'db>(
    db: &'db TestDb,
    sf: SourceFile,
) -> vlie_inference_context::context::InferenceContext<'db> {
    let host = resolve_class(db.db(), "p", "Host");
    let test_idx = member_index_named(db.db(), host, "test");
    let tree = vlie_item_tree::queries::item_tree(db.db(), sf);
    let host_top = tree
        .items
        .iter()
        .position(|item| {
            matches!(item, vlie_item_tree::Item::Class(c) if c.name.as_ref().is_some_and(|n| n.as_str() == "Host"))
        })
        .expect("Host class");
    context_for(db.db(), sf, u32::try_from(host_top).unwrap(), test_idx)
}

fn kt_class<'db>(db: &'db TestDb, pkg: &str, name: &str, nullability: Nullability) -> Type<'db> {
    applied_ty(db.db(), resolve_class(db.db(), pkg, name), &[], nullability)
}

#[test]
fn is_unknown_identifies_resolved_error_and_unified_error_vars() {
    let (db, sf) = kotlin_fixture();
    let mut ctx = host_ctx(&db, sf);
    let err = Type::new_error(db.db());
    assert!(is_unknown(&mut ctx, &InferTy::Resolved(err)));

    let v_err = ctx.table.fresh_var();
    assert!(
        ctx.table
            .unify(db.db(), v_err.clone(), InferTy::Resolved(err))
    );
    assert!(is_unknown(&mut ctx, &v_err));

    let v_open = ctx.table.fresh_var();
    assert!(!is_unknown(&mut ctx, &v_open));

    let int_ty = ctx.value_type(PrimitiveType::Int);
    assert!(!is_unknown(&mut ctx, &InferTy::Resolved(int_ty)));
    assert!(!is_unknown(&mut ctx, &InferTy::IntLiteral));
    assert!(!is_unknown(&mut ctx, &InferTy::LongLiteral));
    assert!(!is_unknown(&mut ctx, &InferTy::FloatLiteral));
    assert!(!is_unknown(&mut ctx, &InferTy::DoubleLiteral));

    // Applied type wrapping an Error argument is NOT top-level TypeKind::Error.
    let box_tid = resolve_class(db.db(), "p", "Box");
    let box_err = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Invariant(err)],
        Nullability::NotNull,
    );
    assert!(!is_unknown(&mut ctx, &InferTy::Resolved(box_err)));
}

#[test]
fn is_nothing_recognizes_never_null_kotlin_nothing_and_unified_vars() {
    let (db, sf) = kotlin_fixture();
    let mut ctx = host_ctx(&db, sf);

    let never = Type::new_never(db.db(), Nullability::NotNull);
    let null_ty = Type::null_type(db.db());
    let nothing = kt_class(&db, "kotlin", "Nothing", Nullability::NotNull);
    let nullable_nothing = kt_class(&db, "kotlin", "Nothing", Nullability::Nullable);

    assert!(is_nothing(&mut ctx, &InferTy::Resolved(never)));
    assert!(is_nothing(&mut ctx, &InferTy::Resolved(null_ty)));
    assert!(is_nothing(&mut ctx, &InferTy::Resolved(nothing)));
    assert!(is_nothing(&mut ctx, &InferTy::Resolved(nullable_nothing)));

    let v_null = ctx.table.fresh_var();
    assert!(
        ctx.table
            .unify(db.db(), v_null.clone(), InferTy::Resolved(null_ty))
    );
    assert!(is_nothing(&mut ctx, &v_null));

    let v_nothing = ctx.table.fresh_var();
    assert!(
        ctx.table
            .unify(db.db(), v_nothing.clone(), InferTy::Resolved(nothing))
    );
    assert!(is_nothing(&mut ctx, &v_nothing));

    let v_open = ctx.table.fresh_var();
    assert!(!is_nothing(&mut ctx, &v_open));

    let str_ty = kt_class(&db, "kotlin", "String", Nullability::NotNull);
    let unit_ty = ctx.unit_type();
    let err_ty = Type::new_error(db.db());
    assert!(!is_nothing(&mut ctx, &InferTy::Resolved(str_ty)));
    assert!(!is_nothing(&mut ctx, &InferTy::Resolved(unit_ty)));
    assert!(!is_nothing(&mut ctx, &InferTy::Resolved(err_ty)));
    assert!(!is_nothing(&mut ctx, &InferTy::IntLiteral));
}

#[test]
fn of_types_empty_and_all_unknown_yield_error() {
    let (db, sf) = kotlin_fixture();
    let mut ctx = host_ctx(&db, sf);
    let err = InferTy::Resolved(Type::new_error(db.db()));

    assert_eq!(of_types(&mut ctx, []), err);
    assert_eq!(of_types(&mut ctx, [err.clone()]), err);
    assert_eq!(of_types(&mut ctx, [err.clone(), err.clone()]), err);

    let v = ctx.table.fresh_var();
    ctx.table.unify(db.db(), v.clone(), err.clone());
    assert_eq!(of_types(&mut ctx, [v, err.clone()]), err);
}

#[test]
fn of_types_filters_nothing_when_paired_with_unknown_but_keeps_alone() {
    let (db, sf) = kotlin_fixture();
    let mut ctx = host_ctx(&db, sf);
    let err = InferTy::Resolved(Type::new_error(db.db()));
    let never = InferTy::Resolved(Type::new_never(db.db(), Nullability::NotNull));
    let null_ty = InferTy::Resolved(Type::null_type(db.db()));
    let nothing_q = InferTy::Resolved(kt_class(&db, "kotlin", "Nothing", Nullability::Nullable));

    // Without any unknown branch, bottom/null types survive intact.
    assert_eq!(of_types(&mut ctx, [never.clone()]), never);
    assert_eq!(of_types(&mut ctx, [null_ty.clone()]), null_ty);
    assert_eq!(of_types(&mut ctx, [nothing_q.clone()]), nothing_q);
    assert_eq!(
        of_types(&mut ctx, [never.clone(), null_ty.clone()]),
        null_ty
    );

    // Alongside an error branch, nothing/null alone collapses to Error.
    assert_eq!(of_types(&mut ctx, [err.clone(), null_ty.clone()]), err);
    assert_eq!(of_types(&mut ctx, [null_ty.clone(), err.clone()]), err);
    assert_eq!(of_types(&mut ctx, [never.clone(), err.clone()]), err);
    assert_eq!(of_types(&mut ctx, [nothing_q.clone(), err.clone()]), err);
    assert_eq!(of_types(&mut ctx, [never, null_ty, err.clone()]), err);
}

#[test]
fn of_types_ignores_error_when_known_non_nothing_branch_exists() {
    let (db, sf) = kotlin_fixture();
    let mut ctx = host_ctx(&db, sf);
    let err = InferTy::Resolved(Type::new_error(db.db()));
    let int_ty = InferTy::Resolved(ctx.value_type(PrimitiveType::Int));
    let str_ty = InferTy::Resolved(kt_class(&db, "kotlin", "String", Nullability::NotNull));
    let sub_ty = InferTy::Resolved(kt_class(&db, "p", "Sub", Nullability::NotNull));
    let base_ty = InferTy::Resolved(kt_class(&db, "p", "Base", Nullability::NotNull));
    let null_ty = InferTy::Resolved(Type::null_type(db.db()));
    let str_nullable = InferTy::Resolved(kt_class(&db, "kotlin", "String", Nullability::Nullable));

    assert_eq!(of_types(&mut ctx, [err.clone(), int_ty.clone()]), int_ty);
    assert_eq!(of_types(&mut ctx, [int_ty.clone(), err.clone()]), int_ty);
    assert_eq!(
        of_types(
            &mut ctx,
            [err.clone(), sub_ty, err.clone(), base_ty.clone()]
        ),
        base_ty
    );
    assert_eq!(of_types(&mut ctx, [err, null_ty, str_ty]), str_nullable);
}

#[test]
fn of_types_short_circuits_when_two_known_types_join_to_error() {
    let (db, sf) = kotlin_fixture();
    let mut ctx = host_ctx(&db, sf);
    let err = Type::new_error(db.db());
    let int_ty = ctx.value_type(PrimitiveType::Int);
    let str_ty = kt_class(&db, "kotlin", "String", Nullability::NotNull);

    // Two incompatible function types where one contains Error join to Error.
    let fn_a = fn_ty(db.db(), None, &[err], int_ty, false);
    let fn_b = fn_ty(db.db(), None, &[str_ty, str_ty], str_ty, false);
    let res = of_types(
        &mut ctx,
        [
            InferTy::Resolved(fn_a),
            InferTy::Resolved(fn_b),
            InferTy::Resolved(int_ty),
        ],
    );
    assert_eq!(res, InferTy::Resolved(err));
}

#[test]
fn of_types_completes_mutually_open_pairs_across_branches() {
    let (db, sf) = kotlin_fixture();
    let mut ctx = host_ctx(&db, sf);
    let err = Type::new_error(db.db());
    let int_ty = ctx.value_type(PrimitiveType::Int);
    let str_ty = kt_class(&db, "kotlin", "String", Nullability::NotNull);
    let list_tid = resolve_class(db.db(), "kotlin.collections", "List");
    let pair_tid = resolve_class(db.db(), "p", "Pair");

    let list_err = applied_ty(
        db.db(),
        list_tid,
        &[TypeArg::Invariant(err)],
        Nullability::NotNull,
    );
    let list_int = applied_ty(
        db.db(),
        list_tid,
        &[TypeArg::Invariant(int_ty)],
        Nullability::NotNull,
    );
    let list_str = applied_ty(
        db.db(),
        list_tid,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );

    let pair_left = applied_ty(
        db.db(),
        pair_tid,
        &[TypeArg::Invariant(list_err), TypeArg::Invariant(list_str)],
        Nullability::NotNull,
    );
    let pair_right = applied_ty(
        db.db(),
        pair_tid,
        &[TypeArg::Invariant(list_int), TypeArg::Invariant(list_err)],
        Nullability::NotNull,
    );
    let expected = applied_ty(
        db.db(),
        pair_tid,
        &[TypeArg::Invariant(list_int), TypeArg::Invariant(list_str)],
        Nullability::NotNull,
    );

    let joined = of_types(
        &mut ctx,
        [InferTy::Resolved(pair_left), InferTy::Resolved(pair_right)],
    );
    assert_eq!(joined, InferTy::Resolved(expected));
}

#[test]
fn of_types_unifies_inference_vars_and_resolves_chained_vars() {
    let (db, sf) = kotlin_fixture();
    let mut ctx = host_ctx(&db, sf);
    let str_ty = kt_class(&db, "kotlin", "String", Nullability::NotNull);

    let v1 = ctx.table.fresh_var();
    let v2 = ctx.table.fresh_var();
    let res = of_types(
        &mut ctx,
        [v1.clone(), InferTy::Resolved(str_ty), v2.clone()],
    );
    assert_eq!(ctx.table.shallow_resolve(res), InferTy::Resolved(str_ty));
    assert_eq!(ctx.table.shallow_resolve(v1), InferTy::Resolved(str_ty));
    assert_eq!(ctx.table.shallow_resolve(v2), InferTy::Resolved(str_ty));
}

#[test]
fn join_handles_top_level_error_symmetrically() {
    let (db, sf) = kotlin_fixture();
    let ctx = host_ctx(&db, sf);
    let err = Type::new_error(db.db());
    let str_ty = kt_class(&db, "kotlin", "String", Nullability::NotNull);

    assert_eq!(join(&ctx, err, str_ty), str_ty);
    assert_eq!(join(&ctx, str_ty, err), str_ty);
    assert_eq!(join(&ctx, err, err), err);
}

#[test]
fn join_error_bearing_subtype_preferences() {
    let (db, sf) = kotlin_fixture();
    let ctx = host_ctx(&db, sf);
    let err = Type::new_error(db.db());
    let any_ty = kt_class(&db, "kotlin", "Any", Nullability::NotNull);
    let nothing = Type::new_never(db.db(), Nullability::NotNull);
    let list_tid = resolve_class(db.db(), "kotlin.collections", "List");
    let mlist_tid = resolve_class(db.db(), "kotlin.collections", "MutableList");
    let list_err = applied_ty(
        db.db(),
        list_tid,
        &[TypeArg::Invariant(err)],
        Nullability::NotNull,
    );
    let mlist_err = applied_ty(
        db.db(),
        mlist_tid,
        &[TypeArg::Invariant(err)],
        Nullability::NotNull,
    );

    // !b.has_error && a <: b => picks b (error-free supertype Any).
    assert_eq!(join(&ctx, list_err, any_ty), any_ty);
    // b.has_error && b <: a => picks a (error-free supertype Any).
    assert_eq!(join(&ctx, any_ty, list_err), any_ty);
    // a.has_error && b <: a (Nothing <: List<Error>) => picks a.
    assert_eq!(join(&ctx, list_err, nothing), list_err);
    // b.has_error && a <: b (Nothing <: List<Error>) => picks b.
    assert_eq!(join(&ctx, nothing, list_err), list_err);
    // Both have error and MutableList<Error> <: List<Error> => picks List<Error>.
    assert_eq!(join(&ctx, mlist_err, list_err), list_err);
    assert_eq!(join(&ctx, list_err, mlist_err), list_err);
}

#[test]
fn join_function_types_with_and_without_errors() {
    let (db, sf) = kotlin_fixture();
    let ctx = host_ctx(&db, sf);
    let err = Type::new_error(db.db());
    let int_ty = ctx.value_type(PrimitiveType::Int);
    let str_ty = kt_class(&db, "kotlin", "String", Nullability::NotNull);
    let base_ty = kt_class(&db, "p", "Base", Nullability::NotNull);
    let sub_ty = kt_class(&db, "p", "Sub", Nullability::NotNull);

    // Two incompatible Function types where one has Error -> Error.
    let fn_err_1 = fn_ty(db.db(), None, &[err], int_ty, false);
    let fn_ok_2 = fn_ty(db.db(), None, &[str_ty, str_ty], str_ty, false);
    assert_eq!(join(&ctx, fn_err_1, fn_ok_2), err);
    assert_eq!(join(&ctx, fn_ok_2, fn_err_1), err);

    // Two incompatible Function types where both have Error -> Error.
    let fn_err_2 = fn_ty(db.db(), None, &[str_ty], err, false);
    let fn_err_3 = fn_ty(db.db(), None, &[int_ty, int_ty], err, false);
    assert_eq!(join(&ctx, fn_err_2, fn_err_3), err);

    // Two well-typed Function types with a subtype relation keep their common supertype.
    let fn_sub = fn_ty(db.db(), None, &[base_ty], sub_ty, false);
    let fn_sup = fn_ty(db.db(), None, &[sub_ty], base_ty, false);
    assert_eq!(join(&ctx, fn_sub, fn_sup), fn_sup);
    assert_eq!(join(&ctx, fn_sup, fn_sub), fn_sup);
}

#[test]
fn join_normal_hierarchy_and_nullability() {
    let (db, sf) = kotlin_fixture();
    let ctx = host_ctx(&db, sf);
    let base = kt_class(&db, "p", "Base", Nullability::NotNull);
    let base_q = kt_class(&db, "p", "Base", Nullability::Nullable);
    let sub = kt_class(&db, "p", "Sub", Nullability::NotNull);
    let sub_q = kt_class(&db, "p", "Sub", Nullability::Nullable);
    let any = kt_class(&db, "kotlin", "Any", Nullability::NotNull);
    let str_ty = kt_class(&db, "kotlin", "String", Nullability::NotNull);

    assert_eq!(join(&ctx, sub, base), base);
    assert_eq!(join(&ctx, base, sub), base);
    assert_eq!(join(&ctx, sub_q, base), base_q);
    assert_eq!(join(&ctx, sub, base_q), base_q);
    assert_eq!(join(&ctx, str_ty, base), any);
}

#[test]
fn complete_fast_path_and_non_applied_error_types() {
    let (db, sf) = kotlin_fixture();
    let ctx = host_ctx(&db, sf);
    let err = Type::new_error(db.db());
    let int_ty = ctx.value_type(PrimitiveType::Int);
    let str_ty = kt_class(&db, "kotlin", "String", Nullability::NotNull);
    let box_tid = resolve_class(db.db(), "p", "Box");

    // No error in `ty` -> returned unchanged even when `other` differs.
    let box_int = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Invariant(int_ty)],
        Nullability::NotNull,
    );
    let box_str = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    assert_eq!(complete(&ctx, box_int, box_str), box_int);

    // Non-Applied error-bearing types are returned unchanged.
    assert_eq!(complete(&ctx, err, box_str), err);
    let arr_err = array_ty(db.db(), err);
    let arr_str = array_ty(db.db(), str_ty);
    assert_eq!(complete(&ctx, arr_err, arr_str), arr_err);
    let fn_err = fn_ty(db.db(), None, &[err], int_ty, false);
    let fn_ok = fn_ty(db.db(), None, &[str_ty], int_ty, false);
    assert_eq!(complete(&ctx, fn_err, fn_ok), fn_err);
}

#[test]
fn complete_same_class_fills_all_type_arg_projections_and_preserves_nullability() {
    let (db, sf) = kotlin_fixture();
    let ctx = host_ctx(&db, sf);
    let err = Type::new_error(db.db());
    let int_ty = ctx.value_type(PrimitiveType::Int);
    let str_ty = kt_class(&db, "kotlin", "String", Nullability::NotNull);
    let str_q = kt_class(&db, "kotlin", "String", Nullability::Nullable);
    let box_tid = resolve_class(db.db(), "p", "Box");
    let pair_tid = resolve_class(db.db(), "p", "Pair");

    // Invariant(Error) adopts known's projection & nullability verbatim.
    let box_inv_err_nullable = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Invariant(err)],
        Nullability::Nullable,
    );
    let box_cov_str_q = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Covariant(str_q)],
        Nullability::NotNull,
    );
    assert_eq!(
        complete(&ctx, box_inv_err_nullable, box_cov_str_q),
        applied_ty(
            db.db(),
            box_tid,
            &[TypeArg::Covariant(str_q)],
            Nullability::Nullable,
        )
    );

    // Invariant(Error) with Star adopts Star.
    let box_star = applied_ty(db.db(), box_tid, &[TypeArg::Star], Nullability::NotNull);
    let box_inv_err = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Invariant(err)],
        Nullability::NotNull,
    );
    assert_eq!(complete(&ctx, box_inv_err, box_star), box_star);

    // Covariant(Error) keeps Covariant and fills inner from known.
    let box_cov_err = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Covariant(err)],
        Nullability::NotNull,
    );
    let box_inv_str = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    assert_eq!(
        complete(&ctx, box_cov_err, box_inv_str),
        applied_ty(
            db.db(),
            box_tid,
            &[TypeArg::Covariant(str_ty)],
            Nullability::NotNull
        )
    );
    // Covariant(Error) against Star cannot fill inner -> stays Covariant(Error).
    assert_eq!(complete(&ctx, box_cov_err, box_star), box_cov_err);

    // Contravariant(Error) keeps Contravariant and fills inner from known.
    let box_contra_err = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Contravariant(err)],
        Nullability::NotNull,
    );
    let box_inv_int = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Invariant(int_ty)],
        Nullability::NotNull,
    );
    assert_eq!(
        complete(&ctx, box_contra_err, box_inv_int),
        applied_ty(
            db.db(),
            box_tid,
            &[TypeArg::Contravariant(int_ty)],
            Nullability::NotNull
        )
    );
    // Contravariant(Error) against Star stays unchanged.
    assert_eq!(complete(&ctx, box_contra_err, box_star), box_contra_err);

    // Star in ty stays Star even while sibling arg gets completed.
    let pair_star_err = applied_ty(
        db.db(),
        pair_tid,
        &[TypeArg::Star, TypeArg::Invariant(err)],
        Nullability::NotNull,
    );
    let pair_known = applied_ty(
        db.db(),
        pair_tid,
        &[TypeArg::Invariant(int_ty), TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    assert_eq!(
        complete(&ctx, pair_star_err, pair_known),
        applied_ty(
            db.db(),
            pair_tid,
            &[TypeArg::Star, TypeArg::Invariant(str_ty)],
            Nullability::NotNull
        )
    );
}

#[test]
fn complete_recursively_fills_nested_projections_and_handles_star_known() {
    let (db, sf) = kotlin_fixture();
    let ctx = host_ctx(&db, sf);
    let err = Type::new_error(db.db());
    let str_ty = kt_class(&db, "kotlin", "String", Nullability::NotNull);
    let box_tid = resolve_class(db.db(), "p", "Box");

    let inner_err = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Invariant(err)],
        Nullability::NotNull,
    );
    let inner_str = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );

    // Nested inside Covariant and Contravariant.
    let outer_cov_err = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Covariant(inner_err)],
        Nullability::NotNull,
    );
    let outer_cov_str = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Covariant(inner_str)],
        Nullability::NotNull,
    );
    assert_eq!(complete(&ctx, outer_cov_err, outer_cov_str), outer_cov_str);

    let outer_contra_err = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Contravariant(inner_err)],
        Nullability::NotNull,
    );
    let outer_contra_str = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Contravariant(inner_str)],
        Nullability::NotNull,
    );
    assert_eq!(
        complete(&ctx, outer_contra_err, outer_contra_str),
        outer_contra_str
    );

    // Nested inside Invariant against Star keeps inner_err untouched.
    let outer_inv_err = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Invariant(inner_err)],
        Nullability::NotNull,
    );
    let outer_star = applied_ty(db.db(), box_tid, &[TypeArg::Star], Nullability::NotNull);
    assert_eq!(complete(&ctx, outer_inv_err, outer_star), outer_inv_err);
}

#[test]
fn complete_reads_parameterized_supertype_and_handles_mismatches() {
    let (db, sf) = kotlin_fixture();
    let ctx = host_ctx(&db, sf);
    let err = Type::new_error(db.db());
    let str_ty = kt_class(&db, "kotlin", "String", Nullability::NotNull);
    let list_tid = resolve_class(db.db(), "kotlin.collections", "List");
    let mlist_tid = resolve_class(db.db(), "kotlin.collections", "MutableList");
    let coll_tid = resolve_class(db.db(), "kotlin.collections", "Collection");
    let base_ty = kt_class(&db, "p", "Base", Nullability::NotNull);

    // MutableList<String> supplies List<String> and Collection<String> via supertypes.
    let mlist_str = applied_ty(
        db.db(),
        mlist_tid,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    let list_err = applied_ty(
        db.db(),
        list_tid,
        &[TypeArg::Invariant(err)],
        Nullability::NotNull,
    );
    let list_str = applied_ty(
        db.db(),
        list_tid,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    assert_eq!(complete(&ctx, list_err, mlist_str), list_str);

    let coll_err = applied_ty(
        db.db(),
        coll_tid,
        &[TypeArg::Invariant(err)],
        Nullability::NotNull,
    );
    let coll_str = applied_ty(
        db.db(),
        coll_tid,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    assert_eq!(complete(&ctx, coll_err, mlist_str), coll_str);

    // Unrelated class leaves ty unchanged.
    assert_eq!(complete(&ctx, list_err, base_ty), list_err);

    // Raw class with different arg count (0 != 1) leaves ty unchanged.
    let raw_list = applied_ty(db.db(), list_tid, &[], Nullability::NotNull);
    assert_eq!(complete(&ctx, list_err, raw_list), list_err);

    // Both open -> stays open.
    assert_eq!(complete(&ctx, list_err, list_err), list_err);
}

#[test]
fn complete_handles_outer_enclosing_types() {
    let (db, sf) = kotlin_fixture();
    let ctx = host_ctx(&db, sf);
    let err = Type::new_error(db.db());
    let int_ty = ctx.value_type(PrimitiveType::Int);
    let str_ty = kt_class(&db, "kotlin", "String", Nullability::NotNull);
    let outer_tid = resolve_class(db.db(), "p", "Outer");
    let inner_tid = TypeId::new(
        db.db(),
        DeclOrigin::Source(sf.file_id(db.db())),
        FqName::from_segments("p", &["Outer", "Inner"]),
    );

    let outer_err = applied_ty(
        db.db(),
        outer_tid,
        &[TypeArg::Invariant(err)],
        Nullability::NotNull,
    );
    let outer_str = applied_ty(
        db.db(),
        outer_tid,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );

    let inner_both_err = Type::new(
        db.db(),
        TypeKind::Applied {
            base: inner_tid,
            args: Box::new([TypeArg::Invariant(err)]),
            outer: Some(outer_err),
        },
        Nullability::NotNull,
    );
    let inner_both_known = Type::new(
        db.db(),
        TypeKind::Applied {
            base: inner_tid,
            args: Box::new([TypeArg::Invariant(int_ty)]),
            outer: Some(outer_str),
        },
        Nullability::NotNull,
    );
    assert_eq!(
        complete(&ctx, inner_both_err, inner_both_known),
        inner_both_known
    );

    // When `other` lacks `outer`, `ty`'s own `outer` is preserved while `args` still complete.
    let inner_no_outer_known = Type::new(
        db.db(),
        TypeKind::Applied {
            base: inner_tid,
            args: Box::new([TypeArg::Invariant(int_ty)]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let expected_partial = Type::new(
        db.db(),
        TypeKind::Applied {
            base: inner_tid,
            args: Box::new([TypeArg::Invariant(int_ty)]),
            outer: Some(outer_err),
        },
        Nullability::NotNull,
    );
    assert_eq!(
        complete(&ctx, inner_both_err, inner_no_outer_known),
        expected_partial
    );
}
