// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_inference_call_selection::branch_type_join`.

use vlie_inference_call_selection::branch_type_join::lub_infer;
use vlie_salsa::{SourceFile, TestDb};
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type, TypeArg, TypeKind};

use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, context_for, member_index_named,
    prim_ty, resolve_class,
};

fn java_fixture() -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    let (sf, _) = db.add_java(
        "package j;\n\
         class Base {}\n\
         class Sub extends Base {}\n\
         class Host {\n\
             void test() {}\n\
         }\n",
    );
    db.seal_workspace();
    (db, sf)
}

fn java_ctx<'db>(
    db: &'db TestDb,
    sf: SourceFile,
) -> vlie_inference_context::context::InferenceContext<'db> {
    let host = resolve_class(db.db(), "j", "Host");
    let test_idx = member_index_named(db.db(), host, "test");
    context_for(db.db(), sf, 2, test_idx)
}

fn kotlin_fixture() -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package k\n\
         open class Base\n\
         class Sub : Base()\n\
         class Pair<out A, out B>(val a: A, val b: B)\n\
         class Host {\n\
             fun test() {}\n\
         }\n",
    );
    db.seal_workspace();
    (db, sf)
}

fn kotlin_ctx<'db>(
    db: &'db TestDb,
    sf: SourceFile,
) -> vlie_inference_context::context::InferenceContext<'db> {
    let host = resolve_class(db.db(), "k", "Host");
    let test_idx = member_index_named(db.db(), host, "test");
    context_for(db.db(), sf, 3, test_idx)
}

fn cls<'db>(db: &'db TestDb, pkg: &str, name: &str, nullability: Nullability) -> Type<'db> {
    applied_ty(db.db(), resolve_class(db.db(), pkg, name), &[], nullability)
}

#[test]
fn identical_operands_return_immediately_in_java_and_kotlin() {
    let (jdb, jsf) = java_fixture();
    let mut jctx = java_ctx(&jdb, jsf);
    let j_int = InferTy::Resolved(prim_ty(jdb.db(), PrimitiveType::Int));
    let j_err = InferTy::Resolved(Type::new_error(jdb.db()));
    let j_var = jctx.table.fresh_var();

    assert_eq!(lub_infer(&mut jctx, j_int.clone(), j_int.clone()), j_int);
    assert_eq!(lub_infer(&mut jctx, j_err.clone(), j_err.clone()), j_err);
    assert_eq!(lub_infer(&mut jctx, j_var.clone(), j_var.clone()), j_var);
    assert_eq!(
        lub_infer(&mut jctx, InferTy::IntLiteral, InferTy::IntLiteral),
        InferTy::IntLiteral
    );
    assert_eq!(
        lub_infer(&mut jctx, InferTy::DoubleLiteral, InferTy::DoubleLiteral),
        InferTy::DoubleLiteral
    );

    let (kdb, ksf) = kotlin_fixture();
    let mut kctx = kotlin_ctx(&kdb, ksf);
    let k_str = InferTy::Resolved(cls(&kdb, "kotlin", "String", Nullability::NotNull));
    assert_eq!(lub_infer(&mut kctx, k_str.clone(), k_str.clone()), k_str);
    assert_eq!(
        lub_infer(&mut kctx, InferTy::LongLiteral, InferTy::LongLiteral),
        InferTy::LongLiteral
    );
}

#[test]
fn java_same_wrapper_class_preserves_wrapper_and_joins_nullability() {
    let (db, sf) = java_fixture();
    let mut ctx = java_ctx(&db, sf);

    let int_nn = cls(&db, "java.lang", "Integer", Nullability::NotNull);
    let int_q = cls(&db, "java.lang", "Integer", Nullability::Nullable);
    let int_unk = cls(&db, "java.lang", "Integer", Nullability::Unknown);
    let bool_nn = cls(&db, "java.lang", "Boolean", Nullability::NotNull);
    let bool_q = cls(&db, "java.lang", "Boolean", Nullability::Nullable);
    let bool_unk = cls(&db, "java.lang", "Boolean", Nullability::Unknown);

    // Distinct nullability values of the same wrapper keep wrapper (not unboxed).
    assert_eq!(
        lub_infer(
            &mut ctx,
            InferTy::Resolved(int_nn),
            InferTy::Resolved(int_q)
        ),
        InferTy::Resolved(int_q)
    );
    assert_eq!(
        lub_infer(
            &mut ctx,
            InferTy::Resolved(int_q),
            InferTy::Resolved(int_nn)
        ),
        InferTy::Resolved(int_q)
    );
    assert_eq!(
        lub_infer(
            &mut ctx,
            InferTy::Resolved(int_nn),
            InferTy::Resolved(int_unk)
        ),
        InferTy::Resolved(int_nn)
    );
    assert_eq!(
        lub_infer(
            &mut ctx,
            InferTy::Resolved(bool_nn),
            InferTy::Resolved(bool_q)
        ),
        InferTy::Resolved(bool_q)
    );
    assert_eq!(
        lub_infer(
            &mut ctx,
            InferTy::Resolved(bool_unk),
            InferTy::Resolved(bool_nn)
        ),
        InferTy::Resolved(bool_nn)
    );
}

#[test]
fn java_boolean_and_numeric_primitive_promotion_rules() {
    let (db, sf) = java_fixture();
    let mut ctx = java_ctx(&db, sf);

    let p_bool = InferTy::Resolved(prim_ty(db.db(), PrimitiveType::Boolean));
    let w_bool = InferTy::Resolved(cls(&db, "java.lang", "Boolean", Nullability::Unknown));
    let p_byte = InferTy::Resolved(prim_ty(db.db(), PrimitiveType::Byte));
    let p_short = InferTy::Resolved(prim_ty(db.db(), PrimitiveType::Short));
    let p_char = InferTy::Resolved(prim_ty(db.db(), PrimitiveType::Char));
    let p_int = InferTy::Resolved(prim_ty(db.db(), PrimitiveType::Int));
    let p_long = InferTy::Resolved(prim_ty(db.db(), PrimitiveType::Long));
    let p_float = InferTy::Resolved(prim_ty(db.db(), PrimitiveType::Float));
    let p_double = InferTy::Resolved(prim_ty(db.db(), PrimitiveType::Double));
    let w_int = InferTy::Resolved(cls(&db, "java.lang", "Integer", Nullability::Unknown));
    let w_long = InferTy::Resolved(cls(&db, "java.lang", "Long", Nullability::Unknown));
    let w_double = InferTy::Resolved(cls(&db, "java.lang", "Double", Nullability::Unknown));

    // Table 15.25-A: boolean + Boolean -> boolean.
    assert_eq!(lub_infer(&mut ctx, p_bool.clone(), w_bool.clone()), p_bool);
    assert_eq!(lub_infer(&mut ctx, w_bool, p_bool.clone()), p_bool);

    // Table 15.25-B: common_primitive_widening keeps short for (byte, short).
    assert_eq!(
        lub_infer(&mut ctx, p_byte.clone(), p_short.clone()),
        p_short
    );
    assert_eq!(
        lub_infer(&mut ctx, p_short.clone(), p_byte.clone()),
        p_short
    );
    assert_eq!(lub_infer(&mut ctx, p_int.clone(), p_long.clone()), p_long);
    assert_eq!(
        lub_infer(&mut ctx, p_float.clone(), p_double.clone()),
        p_double
    );

    // Boxed + primitive of same or different numeric family unboxes and widens.
    assert_eq!(lub_infer(&mut ctx, w_int.clone(), p_int.clone()), p_int);
    assert_eq!(lub_infer(&mut ctx, w_int.clone(), w_long), p_long);
    assert_eq!(lub_infer(&mut ctx, w_int, w_double), p_double);

    // Literals participate in numeric promotion.
    assert_eq!(
        lub_infer(&mut ctx, InferTy::IntLiteral, InferTy::LongLiteral),
        p_long
    );
    assert_eq!(
        lub_infer(&mut ctx, InferTy::IntLiteral, InferTy::FloatLiteral),
        p_float
    );
    assert_eq!(
        lub_infer(&mut ctx, InferTy::LongLiteral, InferTy::DoubleLiteral),
        p_double
    );

    // No common widening between byte/short and char -> binary_numeric_promotion yields int.
    assert_eq!(lub_infer(&mut ctx, p_byte, p_char.clone()), p_int);
    assert_eq!(lub_infer(&mut ctx, p_short, p_char), p_int);
}

#[test]
fn java_mixed_boolean_and_numeric_boxes_to_reference_lub() {
    let (db, sf) = java_fixture();
    let mut ctx = java_ctx(&db, sf);
    let p_bool = InferTy::Resolved(prim_ty(db.db(), PrimitiveType::Boolean));
    let p_int = InferTy::Resolved(prim_ty(db.db(), PrimitiveType::Int));
    let obj = cls(&db, "java.lang", "Object", Nullability::Unknown);

    let res = lub_infer(&mut ctx, p_bool, p_int);
    let InferTy::Resolved(ty) = res else {
        panic!("expected resolved LUB for boolean vs int");
    };
    assert_eq!(
        ty.with_nullability_stripped(db.db()),
        obj.with_nullability_stripped(db.db())
    );
}

#[test]
fn diverging_never_yields_the_other_branch_in_java_and_kotlin() {
    let (jdb, jsf) = java_fixture();
    let mut jctx = java_ctx(&jdb, jsf);
    let j_never = InferTy::Resolved(Type::new_never(jdb.db(), Nullability::NotNull));
    let j_null = InferTy::Resolved(Type::java_null_type(jdb.db()));
    let j_int = InferTy::Resolved(prim_ty(jdb.db(), PrimitiveType::Int));

    // Non-null Never diverges, so even a primitive or null stays untouched.
    assert_eq!(lub_infer(&mut jctx, j_never.clone(), j_int.clone()), j_int);
    assert_eq!(lub_infer(&mut jctx, j_int.clone(), j_never.clone()), j_int);
    assert_eq!(
        lub_infer(&mut jctx, j_never.clone(), j_null.clone()),
        j_null
    );
    assert_eq!(lub_infer(&mut jctx, j_null.clone(), j_never), j_null);

    let (kdb, ksf) = kotlin_fixture();
    let mut kctx = kotlin_ctx(&kdb, ksf);
    let k_nothing = InferTy::Resolved(cls(&kdb, "kotlin", "Nothing", Nullability::NotNull));
    let k_str = InferTy::Resolved(cls(&kdb, "kotlin", "String", Nullability::NotNull));
    let k_null = InferTy::Resolved(Type::null_type(kdb.db()));

    assert_eq!(
        lub_infer(&mut kctx, k_nothing.clone(), k_str.clone()),
        k_str
    );
    assert_eq!(
        lub_infer(&mut kctx, k_str.clone(), k_nothing.clone()),
        k_str
    );
    assert_eq!(
        lub_infer(&mut kctx, k_nothing.clone(), k_null.clone()),
        k_null
    );
    assert_eq!(lub_infer(&mut kctx, k_null.clone(), k_nothing), k_null);
}

#[test]
fn java_null_literal_boxes_primitive_or_literal_and_passes_var_through() {
    let (db, sf) = java_fixture();
    let mut ctx = java_ctx(&db, sf);
    let j_null = InferTy::Resolved(Type::java_null_type(db.db()));
    let p_long = InferTy::Resolved(prim_ty(db.db(), PrimitiveType::Long));
    let w_long = cls(&db, "java.lang", "Long", Nullability::Unknown);
    let w_int = cls(&db, "java.lang", "Integer", Nullability::Unknown);
    let j_str = InferTy::Resolved(cls(&db, "java.lang", "String", Nullability::Unknown));

    // JLS 15.25.3: null with primitive long -> java.lang.Long (both directions).
    let InferTy::Resolved(res_lr) = lub_infer(&mut ctx, j_null.clone(), p_long.clone()) else {
        panic!("expected boxed Long");
    };
    assert_eq!(
        res_lr.with_nullability_stripped(db.db()),
        w_long.with_nullability_stripped(db.db())
    );
    let InferTy::Resolved(res_rl) = lub_infer(&mut ctx, p_long, j_null.clone()) else {
        panic!("expected boxed Long");
    };
    assert_eq!(
        res_rl.with_nullability_stripped(db.db()),
        w_long.with_nullability_stripped(db.db())
    );

    // null with IntLiteral -> java.lang.Integer.
    let InferTy::Resolved(res_lit) = lub_infer(&mut ctx, j_null.clone(), InferTy::IntLiteral)
    else {
        panic!("expected boxed Integer");
    };
    assert_eq!(
        res_lit.with_nullability_stripped(db.db()),
        w_int.with_nullability_stripped(db.db())
    );

    // null with reference String stays String.
    assert_eq!(lub_infer(&mut ctx, j_null.clone(), j_str.clone()), j_str);
    assert_eq!(lub_infer(&mut ctx, j_str.clone(), j_null.clone()), j_str);

    // null with unsolved Var cannot box -> returns the Var directly.
    let v = ctx.table.fresh_var();
    assert_eq!(lub_infer(&mut ctx, j_null.clone(), v.clone()), v);
    assert_eq!(lub_infer(&mut ctx, v.clone(), j_null), v);
}

#[test]
fn kotlin_null_preserves_nullability_and_handles_error_var_and_literals() {
    let (db, sf) = kotlin_fixture();
    let mut ctx = kotlin_ctx(&db, sf);
    let k_null = InferTy::Resolved(Type::null_type(db.db()));
    let k_str = cls(&db, "kotlin", "String", Nullability::NotNull);
    let k_str_q = cls(&db, "kotlin", "String", Nullability::Nullable);
    let k_err = InferTy::Resolved(Type::new_error(db.db()));

    // null + String -> String? (both orders).
    assert_eq!(
        lub_infer(&mut ctx, k_null.clone(), InferTy::Resolved(k_str)),
        InferTy::Resolved(k_str_q)
    );
    assert_eq!(
        lub_infer(&mut ctx, InferTy::Resolved(k_str), k_null.clone()),
        InferTy::Resolved(k_str_q)
    );

    // null + IntLiteral -> nullable resolved type.
    let InferTy::Resolved(lit_null_l) = lub_infer(&mut ctx, k_null.clone(), InferTy::IntLiteral)
    else {
        panic!("expected resolved nullable type for null + IntLiteral");
    };
    assert_eq!(lit_null_l.nullability(db.db()), Nullability::Nullable);
    let InferTy::Resolved(lit_null_r) = lub_infer(&mut ctx, InferTy::IntLiteral, k_null.clone())
    else {
        panic!("expected resolved nullable type for IntLiteral + null");
    };
    assert_eq!(lit_null_r.nullability(db.db()), Nullability::Nullable);

    // null + Error -> Error (Error skipped by !matches!(..., Error) guard, returns other).
    assert_eq!(lub_infer(&mut ctx, k_null.clone(), k_err.clone()), k_err);
    assert_eq!(lub_infer(&mut ctx, k_err.clone(), k_null.clone()), k_err);

    // null + unsolved Var -> returns the Var directly.
    let v = ctx.table.fresh_var();
    assert_eq!(lub_infer(&mut ctx, k_null.clone(), v.clone()), v);
    assert_eq!(lub_infer(&mut ctx, v.clone(), k_null.clone()), v);

    // null + LongLiteral -> operand_type is None -> returns LongLiteral.
    assert_eq!(
        lub_infer(&mut ctx, k_null.clone(), InferTy::LongLiteral),
        InferTy::LongLiteral
    );
    assert_eq!(
        lub_infer(&mut ctx, InferTy::LongLiteral, k_null),
        InferTy::LongLiteral
    );
}

#[test]
fn inference_variables_unify_from_either_side() {
    let (db, sf) = kotlin_fixture();
    let mut ctx = kotlin_ctx(&db, sf);
    let k_str = InferTy::Resolved(cls(&db, "kotlin", "String", Nullability::NotNull));

    let v_left = ctx.table.fresh_var();
    let res_left = lub_infer(&mut ctx, v_left.clone(), k_str.clone());
    assert_eq!(res_left, v_left);
    assert_eq!(ctx.table.shallow_resolve(v_left), k_str);

    let v_right = ctx.table.fresh_var();
    let res_right = lub_infer(&mut ctx, k_str.clone(), v_right.clone());
    assert_eq!(res_right, v_right);
    assert_eq!(ctx.table.shallow_resolve(v_right), k_str);

    // Two distinct Vars unify with each other.
    let va = ctx.table.fresh_var();
    let vb = ctx.table.fresh_var();
    let res_both = lub_infer(&mut ctx, va.clone(), vb.clone());
    assert_eq!(res_both, va);
    assert_eq!(ctx.table.shallow_resolve(va), ctx.table.shallow_resolve(vb));
}

#[test]
fn java_reference_lub_propagates_error_symmetrically_and_computes_supertype() {
    let (db, sf) = java_fixture();
    let mut ctx = java_ctx(&db, sf);
    let err = InferTy::Resolved(Type::new_error(db.db()));
    let j_str = InferTy::Resolved(cls(&db, "java.lang", "String", Nullability::Unknown));
    let j_sub = InferTy::Resolved(cls(&db, "j", "Sub", Nullability::Unknown));
    let j_base = InferTy::Resolved(cls(&db, "j", "Base", Nullability::Unknown));
    let j_obj = cls(&db, "java.lang", "Object", Nullability::Unknown);

    // Java error propagation is symmetric: Error wins over concrete reference.
    assert_eq!(lub_infer(&mut ctx, err.clone(), j_str.clone()), err);
    assert_eq!(lub_infer(&mut ctx, j_str.clone(), err.clone()), err);

    // Reference hierarchy LUB.
    let InferTy::Resolved(sub_base) = lub_infer(&mut ctx, j_sub, j_base.clone()) else {
        panic!("expected Base");
    };
    let expected_base = cls(&db, "j", "Base", Nullability::Unknown);
    assert_eq!(
        sub_base.with_nullability_stripped(db.db()),
        expected_base.with_nullability_stripped(db.db())
    );

    // IntLiteral + Base boxes IntLiteral to Integer, then LUB with unrelated Base -> Object.
    let InferTy::Resolved(lit_base) = lub_infer(&mut ctx, InferTy::IntLiteral, j_base) else {
        panic!("expected reference LUB");
    };
    assert_eq!(
        lit_base.with_nullability_stripped(db.db()),
        j_obj.with_nullability_stripped(db.db())
    );
}

#[test]
fn kotlin_resolved_pair_delegates_to_branch_join_and_handles_literals() {
    let (db, sf) = kotlin_fixture();
    let mut ctx = kotlin_ctx(&db, sf);
    let err = Type::new_error(db.db());
    let k_int = ctx.value_type(PrimitiveType::Int);
    let k_long = ctx.value_type(PrimitiveType::Long);
    let k_str = cls(&db, "kotlin", "String", Nullability::NotNull);
    let k_any = cls(&db, "kotlin", "Any", Nullability::NotNull);
    let pair_tid = resolve_class(db.db(), "k", "Pair");

    // Untyped int literal beside Long takes Long; beside String becomes Any.
    assert_eq!(
        lub_infer(&mut ctx, InferTy::IntLiteral, InferTy::Resolved(k_long)),
        InferTy::Resolved(k_long)
    );
    assert_eq!(
        lub_infer(&mut ctx, InferTy::Resolved(k_long), InferTy::IntLiteral),
        InferTy::Resolved(k_long)
    );
    assert_eq!(
        lub_infer(&mut ctx, InferTy::IntLiteral, InferTy::Resolved(k_str)),
        InferTy::Resolved(k_any)
    );

    // Kotlin branch join recovers from Error (unlike Java).
    assert_eq!(
        lub_infer(&mut ctx, InferTy::Resolved(err), InferTy::Resolved(k_str)),
        InferTy::Resolved(k_str)
    );
    assert_eq!(
        lub_infer(&mut ctx, InferTy::Resolved(k_str), InferTy::Resolved(err)),
        InferTy::Resolved(k_str)
    );

    // Pair completion works through lub_infer -> branch_type_facts::join.
    let pair_a = applied_ty(
        db.db(),
        pair_tid,
        &[TypeArg::Invariant(err), TypeArg::Invariant(k_str)],
        Nullability::NotNull,
    );
    let pair_b = applied_ty(
        db.db(),
        pair_tid,
        &[TypeArg::Invariant(k_int), TypeArg::Invariant(err)],
        Nullability::NotNull,
    );
    let pair_done = applied_ty(
        db.db(),
        pair_tid,
        &[TypeArg::Invariant(k_int), TypeArg::Invariant(k_str)],
        Nullability::NotNull,
    );
    assert_eq!(
        lub_infer(
            &mut ctx,
            InferTy::Resolved(pair_a),
            InferTy::Resolved(pair_b)
        ),
        InferTy::Resolved(pair_done)
    );
}

#[test]
fn kotlin_unpaired_non_int_literals_fall_back_to_first_operand() {
    let (db, sf) = kotlin_fixture();
    let mut ctx = kotlin_ctx(&db, sf);
    let k_double = InferTy::Resolved(ctx.value_type(PrimitiveType::Double));

    // operand_type returns None for LongLiteral/FloatLiteral/DoubleLiteral in Kotlin,
    // so resolved_pair is None and lub_infer returns `a`.
    assert_eq!(
        lub_infer(&mut ctx, InferTy::LongLiteral, InferTy::FloatLiteral),
        InferTy::LongLiteral
    );
    assert_eq!(
        lub_infer(&mut ctx, InferTy::FloatLiteral, InferTy::DoubleLiteral),
        InferTy::FloatLiteral
    );
    assert_eq!(
        lub_infer(&mut ctx, InferTy::LongLiteral, k_double.clone()),
        InferTy::LongLiteral
    );
    assert_eq!(
        lub_infer(&mut ctx, k_double.clone(), InferTy::DoubleLiteral),
        k_double
    );

    // Sanity check that TypeKind::Never with NotNull is still handled before fallback.
    let never = InferTy::Resolved(Type::new(db.db(), TypeKind::Never, Nullability::NotNull));
    assert_eq!(
        lub_infer(&mut ctx, never, InferTy::LongLiteral),
        InferTy::LongLiteral
    );
}
