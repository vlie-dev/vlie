// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Standalone and special-case unit tests for `infer_method_ref_combine`:
//! type-parameter qualifiers, `ReferenceSite` caching, Kotlin file facades,
//! vararg expansion, `Object::getClass` adjustment, and no-SAM exact/inexact typing.

use vlie_hir_queries::Expr;
use vlie_inference_context::context::Expected;
use vlie_salsa::{Language, TestDb};
use vlie_type_model::{InferTy, Nullability, PrimitiveType, TypeArg, TypeKind};

use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, context_for, find_all_exprs_sorted,
    find_expr, prim_ty, resolve_class,
};
use crate::method_reference_attribution::{
    applied_args, applied_base, bind_error_receiver, bind_type_qualifier, bind_value_receiver,
    expect_fn_sig, expect_resolved, invoke_combine, unsolved_var,
};

#[test]
fn infer_method_ref_combine_type_param_qualifier_and_reference_site_cache_invalidation() {
    let (mut db, sf) = TestDb::single_java(
        "class Holder<T extends CharSequence> {\n\
             void m(Object x) {\n\
                 Object a = T::toString;\n\
                 Object b = x::toString;\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 0);

    let refs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    assert_eq!(refs.len(), 2);

    let holder_id = resolve_class(ctx.db, "", "Holder");
    let str_id = resolve_class(ctx.db, "java.lang", "String");
    let obj_id = resolve_class(ctx.db, "java.lang", "Object");
    let str_ty = applied_ty(ctx.db, str_id, &[], Nullability::Unknown);
    let obj_ty = applied_ty(ctx.db, obj_id, &[], Nullability::Unknown);

    // 1. `T::toString` recovers `TypeParam(Holder, 0)`, records it on receiver expr, and types `(T) -> String`.
    bind_error_receiver(&mut ctx, refs[0]);
    let res_t = invoke_combine(&mut ctx, refs[0]);
    let (_, t_params, t_ret, _) = expect_fn_sig(ctx.db, expect_resolved(&res_t));
    assert_eq!(t_params.len(), 1);
    assert!(matches!(
        t_params[0].kind(ctx.db),
        TypeKind::TypeParam { owner, index: 0 } if *owner == holder_id
    ));
    assert_eq!(applied_base(ctx.db, t_ret), Some(str_id));
    let Expr::MethodRef {
        receiver: Some(recv_t),
        ..
    } = ctx.bwsm.body.exprs[refs[0]]
    else {
        panic!("expected receiver on T::toString");
    };
    assert!(matches!(
        ctx.in_progress.expr_tys.get(recv_t),
        Some(InferTy::Resolved(ty))
            if matches!(ty.kind(ctx.db), TypeKind::TypeParam { owner, index: 0 } if *owner == holder_id)
    ));

    // 2. ReferenceSite cache reuse and invalidation when receiver type changes from Object to String.
    bind_value_receiver(&mut ctx, refs[1], obj_ty);
    let _ = invoke_combine(&mut ctx, refs[1]);
    assert_eq!(
        ctx.reference_sites
            .get(&refs[1])
            .expect("site cached")
            .self_ty,
        obj_ty
    );

    // Changing receiver type to String must invalidate and recompute the cached ReferenceSite.
    bind_value_receiver(&mut ctx, refs[1], str_ty);
    let _ = invoke_combine(&mut ctx, refs[1]);
    assert_eq!(
        ctx.reference_sites
            .get(&refs[1])
            .expect("site recomputed")
            .self_ty,
        str_ty
    );
}

#[test]
fn infer_method_ref_combine_kotlin_file_facade_top_level_function() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    db.add_java("public class Tag {}\n");
    db.add_file_at(
        "src/Utils.kt",
        "fun greet(t: Tag): Tag { return t }\n\
         fun <T> wrap(x: T): T { return x }\n",
        Language::Kotlin,
    );
    let (sf_java, _) = db.add_java(
        "class Caller {\n\
             void m() {\n\
                 Object a = UtilsKt::greet;\n\
                 Object b = UtilsKt::wrap;\n\
             }\n\
         }",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf_java, 0, 0);

    let refs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    assert_eq!(refs.len(), 2);

    let facade_id = resolve_class(ctx.db, "", "UtilsKt");
    let tag_id = resolve_class(ctx.db, "", "Tag");
    let func_id = resolve_class(ctx.db, "java.util.function", "Function");
    let facade_ty = applied_ty(ctx.db, facade_id, &[], Nullability::Unknown);
    let tag_ty = applied_ty(ctx.db, tag_id, &[], Nullability::Unknown);

    bind_type_qualifier(&mut ctx, refs[0], facade_id, facade_ty);
    bind_type_qualifier(&mut ctx, refs[1], facade_id, facade_ty);

    let unsolved_fn = applied_ty(
        ctx.db,
        func_id,
        &[
            TypeArg::Invariant(tag_ty),
            TypeArg::Invariant(unsolved_var(ctx.db, 0)),
        ],
        Nullability::Unknown,
    );

    // Non-generic Kotlin facade function `UtilsKt::greet` returns its declared signature `(Tag) -> Tag`.
    ctx.push_expected(Expected::Type(InferTy::Resolved(unsolved_fn)));
    let res_greet = invoke_combine(&mut ctx, refs[0]);
    ctx.pop_expected();
    let (_, g_params, g_ret, _) = expect_fn_sig(ctx.db, expect_resolved(&res_greet));
    assert_eq!(g_params.len(), 1);
    assert_eq!(applied_base(ctx.db, g_params[0]), Some(tag_id));
    assert_eq!(applied_base(ctx.db, g_ret), Some(tag_id));

    // Generic Kotlin facade function `UtilsKt::wrap` is read through Java's JVM projection and instantiates `T = Tag`.
    ctx.push_expected(Expected::Type(InferTy::Resolved(unsolved_fn)));
    let res_wrap = invoke_combine(&mut ctx, refs[1]);
    ctx.pop_expected();
    let (_, w_params, w_ret, _) = expect_fn_sig(ctx.db, expect_resolved(&res_wrap));
    assert_eq!(w_params.len(), 1);
    assert_eq!(applied_base(ctx.db, w_params[0]), Some(tag_id));
    assert_eq!(applied_base(ctx.db, w_ret), Some(tag_id));
}

#[test]
fn infer_method_ref_combine_vararg_method_against_unsolved_sam_expands_parameters() {
    let (mut db, sf) = TestDb::single_java(
        "class Joiner {\n\
             static String join(String... parts) { return null; }\n\
         }\n\
         class Use {\n\
             void m() {\n\
                 Object a = Joiner::join;\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 1, 0);

    let mref = find_expr(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    let joiner_id = resolve_class(ctx.db, "", "Joiner");
    let str_id = resolve_class(ctx.db, "java.lang", "String");
    let bifunc_id = resolve_class(ctx.db, "java.util.function", "BiFunction");
    let joiner_ty = applied_ty(ctx.db, joiner_id, &[], Nullability::Unknown);
    let str_ty = applied_ty(ctx.db, str_id, &[], Nullability::Unknown);
    bind_type_qualifier(&mut ctx, mref, joiner_id, joiner_ty);

    let unsolved_bi = applied_ty(
        ctx.db,
        bifunc_id,
        &[
            TypeArg::Invariant(str_ty),
            TypeArg::Invariant(str_ty),
            TypeArg::Invariant(unsolved_var(ctx.db, 0)),
        ],
        Nullability::Unknown,
    );
    ctx.push_expected(Expected::Type(InferTy::Resolved(unsolved_bi)));
    let res = invoke_combine(&mut ctx, mref);
    ctx.pop_expected();

    let (_, params, ret, _) = expect_fn_sig(ctx.db, expect_resolved(&res));
    assert_eq!(params.len(), 2);
    assert_eq!(applied_base(ctx.db, params[0]), Some(str_id));
    assert_eq!(applied_base(ctx.db, params[1]), Some(str_id));
    assert_eq!(applied_base(ctx.db, ret), Some(str_id));
}

#[test]
fn infer_method_ref_combine_without_sam_types_exact_refs_and_errors_on_inexact_refs() {
    let (mut db, sf) = TestDb::single_java(
        "class Base<T> {\n\
             T value() { return null; }\n\
         }\n\
         class GenericChild<U> extends Base<U> {}\n\
         class PlainBase {\n\
             String label() { return null; }\n\
         }\n\
         class PlainChild extends PlainBase {}\n\
         class MathOps {\n\
             static int triple(int n) { return n; }\n\
             static <T> T id(T x) { return x; }\n\
             static void variadic(String... xs) {}\n\
         }\n\
         class Empty {}\n\
         class Use {\n\
             void m(String s, Base<String> base) {\n\
                 Object a = String::length;\n\
                 Object b = s::length;\n\
                 Object c = base::value;\n\
                 Object d = Base<String>::value;\n\
                 Object e = GenericChild<String>::value;\n\
                 Object f = PlainChild::label;\n\
                 Object g = MathOps::triple;\n\
                 Object h = Empty::new;\n\
                 Object i = String::valueOf;\n\
                 Object j = MathOps::id;\n\
                 Object k = Base::value;\n\
                 Object l = MathOps::variadic;\n\
                 Object n = String::doesNotExist;\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 6, 0);

    let refs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    assert_eq!(refs.len(), 13);

    let str_id = resolve_class(ctx.db, "java.lang", "String");
    let obj_id = resolve_class(ctx.db, "java.lang", "Object");
    let base_id = resolve_class(ctx.db, "", "Base");
    let generic_child_id = resolve_class(ctx.db, "", "GenericChild");
    let plain_child_id = resolve_class(ctx.db, "", "PlainChild");
    let math_id = resolve_class(ctx.db, "", "MathOps");
    let empty_id = resolve_class(ctx.db, "", "Empty");

    let str_ty = applied_ty(ctx.db, str_id, &[], Nullability::Unknown);
    let obj_ty = applied_ty(ctx.db, obj_id, &[], Nullability::Unknown);
    let int_ty = prim_ty(ctx.db, PrimitiveType::Int);
    let raw_base = applied_ty(ctx.db, base_id, &[], Nullability::Unknown);
    let base_str = applied_ty(
        ctx.db,
        base_id,
        &[TypeArg::Invariant(str_ty)],
        Nullability::Unknown,
    );
    let plain_child_ty = applied_ty(ctx.db, plain_child_id, &[], Nullability::Unknown);
    let math_ty = applied_ty(ctx.db, math_id, &[], Nullability::Unknown);
    let empty_ty = applied_ty(ctx.db, empty_id, &[], Nullability::Unknown);

    bind_type_qualifier(&mut ctx, refs[0], str_id, str_ty);
    bind_value_receiver(&mut ctx, refs[1], str_ty);
    bind_value_receiver(&mut ctx, refs[2], base_str);
    bind_type_qualifier(&mut ctx, refs[5], plain_child_id, plain_child_ty);
    bind_type_qualifier(&mut ctx, refs[6], math_id, math_ty);
    bind_type_qualifier(&mut ctx, refs[7], empty_id, empty_ty);
    bind_type_qualifier(&mut ctx, refs[8], str_id, str_ty);
    bind_type_qualifier(&mut ctx, refs[9], math_id, math_ty);
    bind_type_qualifier(&mut ctx, refs[10], base_id, raw_base);
    bind_type_qualifier(&mut ctx, refs[11], math_id, math_ty);
    bind_type_qualifier(&mut ctx, refs[12], str_id, str_ty);

    // 1. Exact unbound instance `String::length` -> `(String) -> int` (receiver prepended).
    //    Also works when expected type is non-SAM `Object`.
    ctx.push_expected(Expected::Type(InferTy::Resolved(obj_ty)));
    let (_, a_params, a_ret, _) =
        expect_fn_sig(ctx.db, expect_resolved(&invoke_combine(&mut ctx, refs[0])));
    ctx.pop_expected();
    assert_eq!(a_params.len(), 1);
    assert_eq!(applied_base(ctx.db, a_params[0]), Some(str_id));
    assert_eq!(a_ret, int_ty);
    assert!(
        ctx.in_progress
            .method_ref_resolutions
            .get(refs[0])
            .is_some()
    );

    // 2. Exact bound instance `s::length` -> `() -> int` (no receiver prepended).
    let (_, b_params, b_ret, _) =
        expect_fn_sig(ctx.db, expect_resolved(&invoke_combine(&mut ctx, refs[1])));
    assert!(b_params.is_empty());
    assert_eq!(b_ret, int_ty);

    // 3. Exact bound generic `base::value` (`Base<String>`) -> `() -> String` (class args substituted).
    let (_, c_params, c_ret, _) =
        expect_fn_sig(ctx.db, expect_resolved(&invoke_combine(&mut ctx, refs[2])));
    assert!(c_params.is_empty());
    assert_eq!(applied_base(ctx.db, c_ret), Some(str_id));

    // 4. Exact parameterized unbound `Base<String>::value` -> `(Base<String>) -> String`.
    let (_, d_params, d_ret, _) =
        expect_fn_sig(ctx.db, expect_resolved(&invoke_combine(&mut ctx, refs[3])));
    assert_eq!(d_params.len(), 1);
    assert_eq!(applied_base(ctx.db, d_params[0]), Some(base_id));
    assert_eq!(applied_base(ctx.db, d_ret), Some(str_id));

    // 5. Exact parameterized inherited `GenericChild<String>::value` -> `(GenericChild<String>) -> String`.
    let (_, e_params, e_ret, _) =
        expect_fn_sig(ctx.db, expect_resolved(&invoke_combine(&mut ctx, refs[4])));
    assert_eq!(e_params.len(), 1);
    assert_eq!(applied_base(ctx.db, e_params[0]), Some(generic_child_id));
    assert_eq!(applied_base(ctx.db, e_ret), Some(str_id));

    // 6. Exact non-generic inherited `PlainChild::label` -> `(PlainChild) -> String`.
    let (_, f_params, f_ret, _) =
        expect_fn_sig(ctx.db, expect_resolved(&invoke_combine(&mut ctx, refs[5])));
    assert_eq!(f_params.len(), 1);
    assert_eq!(applied_base(ctx.db, f_params[0]), Some(plain_child_id));
    assert_eq!(applied_base(ctx.db, f_ret), Some(str_id));

    // 7. Exact static `MathOps::triple` -> `(int) -> int` (no receiver prepended).
    let (_, g_params, g_ret, _) =
        expect_fn_sig(ctx.db, expect_resolved(&invoke_combine(&mut ctx, refs[6])));
    assert_eq!(g_params, vec![int_ty]);
    assert_eq!(g_ret, int_ty);

    // 8. Exact default constructor `Empty::new` -> `() -> Empty` (no member_index recorded).
    let (_, h_params, h_ret, _) =
        expect_fn_sig(ctx.db, expect_resolved(&invoke_combine(&mut ctx, refs[7])));
    assert!(h_params.is_empty());
    assert_eq!(applied_base(ctx.db, h_ret), Some(empty_id));
    assert!(
        ctx.in_progress
            .method_ref_resolutions
            .get(refs[7])
            .is_none()
    );

    // 9-13. Inexact (overloaded, generic without type args, raw, varargs, missing) -> Error.
    for &inexact in &refs[8..13] {
        let res = invoke_combine(&mut ctx, inexact);
        assert!(matches!(
            expect_resolved(&res).kind(ctx.db),
            TypeKind::Error
        ));
    }
}

#[test]
fn infer_method_ref_combine_adjusts_object_get_class_return_type() {
    let mut db = TestDb::new();
    db.add_java(
        "package java.lang;\n\
         public final class Class<T> {}\n\
         public class Object {\n\
             public final native Class<?> getClass();\n\
         }\n\
         public final class String extends Object {}\n",
    );
    db.add_java(
        "package java.util.function;\n\
         @FunctionalInterface public interface Function<T, R> { R apply(T t); }\n",
    );
    let (sf, _) = db.add_java(
        "class Use {\n\
             void m() {\n\
                 Object a = String::getClass;\n\
             }\n\
         }",
    );
    db.seal_workspace();
    let mut ctx = context_for(db.db(), sf, 0, 0);

    let mref = find_expr(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    let str_id = resolve_class(ctx.db, "java.lang", "String");
    let class_id = resolve_class(ctx.db, "java.lang", "Class");
    let func_id = resolve_class(ctx.db, "java.util.function", "Function");
    let str_ty = applied_ty(ctx.db, str_id, &[], Nullability::Unknown);
    bind_type_qualifier(&mut ctx, mref, str_id, str_ty);

    let unsolved_fn = applied_ty(
        ctx.db,
        func_id,
        &[
            TypeArg::Invariant(str_ty),
            TypeArg::Invariant(unsolved_var(ctx.db, 0)),
        ],
        Nullability::Unknown,
    );
    ctx.push_expected(Expected::Type(InferTy::Resolved(unsolved_fn)));
    let res = invoke_combine(&mut ctx, mref);
    ctx.pop_expected();

    let (_, params, ret, _) = expect_fn_sig(ctx.db, expect_resolved(&res));
    assert_eq!(params.len(), 1);
    assert_eq!(applied_base(ctx.db, params[0]), Some(str_id));
    assert_eq!(applied_base(ctx.db, ret), Some(class_id));
    let class_args = applied_args(ctx.db, ret).expect("Class<? extends String> args");
    assert_eq!(class_args.len(), 1);
    assert!(matches!(
        class_args[0],
        TypeArg::Covariant(bound) if applied_base(ctx.db, bound) == Some(str_id)
    ));
}
