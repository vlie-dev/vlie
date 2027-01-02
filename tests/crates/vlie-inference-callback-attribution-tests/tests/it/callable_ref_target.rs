// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for [`vlie_inference_callback_attribution::callable_ref_target`].

use std::sync::Arc;

use vlie_inference_callback_attribution::callable_ref_target::{
    BaseReflectionKind, ExpectedCallable, TargetKind, current_expected_callable,
    expected_callable_of, function_parameters,
};
use vlie_inference_context::context::{CallbackInputs, Expected, InferenceContext};
use vlie_salsa::{Db, DeclOrigin, FqName, SourceFile, TestDb, TypeId};
use vlie_type_model::{
    InferTy, InferVarFlavour, InferVarId, Nullability, PrimitiveType, Type, TypeArg, TypeKind,
};

use crate::common;

fn kotlin_setup(extra_kt: &str) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    common::add_kotlin_stdlib_stubs(&mut db);
    let src = format!("package test\nfun anchor() {{}}\n{extra_kt}");
    let (sf, _) = db.add_kotlin(&src);
    db.seal_workspace();
    (db, sf)
}

fn kotlin_and_java_setup(extra_java: &str, extra_kt: &str) -> (TestDb, SourceFile, SourceFile) {
    let mut db = TestDb::new();
    common::add_java_lang_stubs(&mut db);
    common::add_kotlin_stdlib_stubs(&mut db);
    let java_src =
        format!("package jtest;\npublic class JavaHost {{ void anchor() {{}} }}\n{extra_java}");
    let kt_src = format!("package ktest\nfun anchor() {{}}\n{extra_kt}");
    let (java_sf, _) = db.add_java(&java_src);
    let (kt_sf, _) = db.add_kotlin(&kt_src);
    db.seal_workspace();
    (db, java_sf, kt_sf)
}

fn ctx_of<'db>(db: &'db TestDb, sf: SourceFile) -> InferenceContext<'db> {
    common::context_for(db.db(), sf, 0, 0)
}

fn class_ty<'db>(db: &'db dyn Db, pkg: &str, name: &str, args: &[TypeArg<'db>]) -> Type<'db> {
    let tid = common::resolve_class(db, pkg, name);
    common::applied_ty(db, tid, args, Nullability::NotNull)
}

fn java_ty<'db>(db: &'db dyn Db, pkg: &str, name: &str, args: &[TypeArg<'db>]) -> Type<'db> {
    let tid = common::resolve_class(db, pkg, name);
    common::applied_ty(db, tid, args, Nullability::Unknown)
}

fn synthetic_ty<'db>(
    db: &'db dyn Db,
    pkg: &str,
    segments: &[&str],
    args: &[TypeArg<'db>],
) -> Type<'db> {
    let tid = TypeId::new(db, DeclOrigin::Error, FqName::from_segments(pkg, segments));
    common::applied_ty(db, tid, args, Nullability::NotNull)
}

fn assert_expected<'db>(
    ec: &ExpectedCallable<'db>,
    params: Option<&[Type<'db>]>,
    ret: Option<Type<'db>>,
    takes_receiver: bool,
    suspend: bool,
    target_ty: Option<Type<'db>>,
) {
    assert_eq!(ec.params.as_deref(), params);
    assert_eq!(ec.ret, ret);
    assert_eq!(ec.takes_receiver, takes_receiver);
    assert_eq!(ec.suspend, suspend);
    assert_eq!(ec.target_ty, target_ty);
}

#[test]
fn target_kind_is_reflection_classifies_every_variant() {
    let (db, sf) = kotlin_setup("fun interface Pred { fun test(x: Int): Boolean }\n");
    let ctx = ctx_of(&db, sf);
    let pred_ty = class_ty(ctx.db, "test", "Pred", &[]);

    assert!(!TargetKind::Function.is_reflection());
    assert!(TargetKind::ReflectionFunction.is_reflection());
    assert!(TargetKind::ReflectionProperty { mutable: false }.is_reflection());
    assert!(TargetKind::ReflectionProperty { mutable: true }.is_reflection());
    assert!(TargetKind::BaseReflection(BaseReflectionKind::KCallable).is_reflection());
    assert!(TargetKind::BaseReflection(BaseReflectionKind::KFunction).is_reflection());
    assert!(TargetKind::BaseReflection(BaseReflectionKind::KProperty).is_reflection());
    assert!(TargetKind::BaseReflection(BaseReflectionKind::KMutableProperty).is_reflection());
    assert!(TargetKind::BaseReflection(BaseReflectionKind::KotlinFunction).is_reflection());
    assert!(!TargetKind::Sam(pred_ty).is_reflection());
    assert!(!TargetKind::CallbackInputs.is_reflection());
}

#[test]
fn function_type_zero_one_and_multi_params_non_suspend() {
    let (db, sf) = kotlin_setup("");
    let ctx = ctx_of(&db, sf);
    let int_ty = class_ty(ctx.db, "kotlin", "Int", &[]);
    let str_ty = class_ty(ctx.db, "kotlin", "String", &[]);
    let bool_ty = class_ty(ctx.db, "kotlin", "Boolean", &[]);
    let dbl_ty = class_ty(ctx.db, "kotlin", "Double", &[]);
    let unit_ty = class_ty(ctx.db, "kotlin", "Unit", &[]);

    let fn0 = common::fn_ty(ctx.db, None, &[], unit_ty, false);
    let ec0 = expected_callable_of(&ctx, fn0).expect("() -> Unit");
    assert_expected(&ec0, Some(&[]), Some(unit_ty), false, false, Some(fn0));
    assert!(matches!(ec0.kind, TargetKind::Function));
    assert!(!ec0.kind.is_reflection());
    assert_eq!(function_parameters(&ctx, fn0), Some(vec![]));

    let fn1 = common::fn_ty(ctx.db, None, &[int_ty], str_ty, false);
    let ec1 = expected_callable_of(&ctx, fn1).expect("(Int) -> String");
    assert_expected(&ec1, Some(&[int_ty]), Some(str_ty), false, false, Some(fn1));
    assert!(matches!(ec1.kind, TargetKind::Function));
    assert_eq!(function_parameters(&ctx, fn1), Some(vec![int_ty]));

    let fn3 = common::fn_ty(ctx.db, None, &[int_ty, str_ty, bool_ty], dbl_ty, false);
    let ec3 = expected_callable_of(&ctx, fn3).expect("(Int, String, Boolean) -> Double");
    assert_expected(
        &ec3,
        Some(&[int_ty, str_ty, bool_ty]),
        Some(dbl_ty),
        false,
        false,
        Some(fn3),
    );
    assert!(matches!(ec3.kind, TargetKind::Function));
    assert_eq!(
        function_parameters(&ctx, fn3),
        Some(vec![int_ty, str_ty, bool_ty])
    );
}

#[test]
fn function_type_with_extension_receiver_suspend_and_nullable() {
    let (db, sf) = kotlin_setup("");
    let ctx = ctx_of(&db, sf);
    let int_ty = class_ty(ctx.db, "kotlin", "Int", &[]);
    let str_ty = class_ty(ctx.db, "kotlin", "String", &[]);
    let bool_ty = class_ty(ctx.db, "kotlin", "Boolean", &[]);
    let dbl_ty = class_ty(ctx.db, "kotlin", "Double", &[]);

    let ext0 = common::fn_ty(ctx.db, Some(str_ty), &[], int_ty, false);
    let ec_ext0 = expected_callable_of(&ctx, ext0).expect("String.() -> Int");
    assert_expected(
        &ec_ext0,
        Some(&[str_ty]),
        Some(int_ty),
        true,
        false,
        Some(ext0),
    );
    assert!(matches!(ec_ext0.kind, TargetKind::Function));
    assert_eq!(function_parameters(&ctx, ext0), Some(vec![str_ty]));

    let ext2 = common::fn_ty(ctx.db, Some(str_ty), &[int_ty, bool_ty], dbl_ty, false);
    let ec_ext2 = expected_callable_of(&ctx, ext2).expect("String.(Int, Boolean) -> Double");
    assert_expected(
        &ec_ext2,
        Some(&[str_ty, int_ty, bool_ty]),
        Some(dbl_ty),
        true,
        false,
        Some(ext2),
    );
    assert_eq!(
        function_parameters(&ctx, ext2),
        Some(vec![str_ty, int_ty, bool_ty])
    );

    let susp = common::fn_ty(ctx.db, None, &[int_ty], str_ty, true);
    let ec_susp = expected_callable_of(&ctx, susp).expect("suspend (Int) -> String");
    assert_expected(
        &ec_susp,
        Some(&[int_ty]),
        Some(str_ty),
        false,
        true,
        Some(susp),
    );
    assert!(matches!(ec_susp.kind, TargetKind::Function));

    let susp_ext = common::fn_ty(ctx.db, Some(str_ty), &[int_ty], bool_ty, true);
    let ec_susp_ext =
        expected_callable_of(&ctx, susp_ext).expect("suspend String.(Int) -> Boolean");
    assert_expected(
        &ec_susp_ext,
        Some(&[str_ty, int_ty]),
        Some(bool_ty),
        true,
        true,
        Some(susp_ext),
    );
    assert!(matches!(ec_susp_ext.kind, TargetKind::Function));

    let nullable_fn = Type::new(
        ctx.db,
        TypeKind::Function {
            receiver: Some(str_ty),
            params: Box::new([int_ty]),
            ret: bool_ty,
            suspend: false,
        },
        Nullability::Nullable,
    );
    let ec_null = expected_callable_of(&ctx, nullable_fn).expect("nullable function type");
    assert_expected(
        &ec_null,
        Some(&[str_ty, int_ty]),
        Some(bool_ty),
        true,
        false,
        Some(nullable_fn),
    );
}

#[test]
fn kotlin_function_n_and_jvm_functions_classes() {
    let (db, sf) = kotlin_setup("");
    let ctx = ctx_of(&db, sf);
    let int_ty = class_ty(ctx.db, "kotlin", "Int", &[]);
    let long_ty = class_ty(ctx.db, "kotlin", "Long", &[]);
    let str_ty = class_ty(ctx.db, "kotlin", "String", &[]);
    let bool_ty = class_ty(ctx.db, "kotlin", "Boolean", &[]);

    let f0 = class_ty(ctx.db, "kotlin", "Function0", &[TypeArg::Covariant(str_ty)]);
    let ec0 = expected_callable_of(&ctx, f0).expect("kotlin.Function0");
    assert_expected(&ec0, Some(&[]), Some(str_ty), false, false, Some(f0));
    assert!(matches!(ec0.kind, TargetKind::Function));

    let f1 = class_ty(
        ctx.db,
        "kotlin",
        "Function1",
        &[TypeArg::Contravariant(int_ty), TypeArg::Covariant(str_ty)],
    );
    let ec1 = expected_callable_of(&ctx, f1).expect("kotlin.Function1");
    assert_expected(&ec1, Some(&[int_ty]), Some(str_ty), false, false, Some(f1));
    assert!(matches!(ec1.kind, TargetKind::Function));
    assert_eq!(function_parameters(&ctx, f1), Some(vec![int_ty]));

    let f2 = class_ty(
        ctx.db,
        "kotlin",
        "Function2",
        &[
            TypeArg::Invariant(int_ty),
            TypeArg::Invariant(long_ty),
            TypeArg::Invariant(bool_ty),
        ],
    );
    let ec2 = expected_callable_of(&ctx, f2).expect("kotlin.Function2");
    assert_expected(
        &ec2,
        Some(&[int_ty, long_ty]),
        Some(bool_ty),
        false,
        false,
        Some(f2),
    );
    assert!(matches!(ec2.kind, TargetKind::Function));

    let jvm_f0 = class_ty(
        ctx.db,
        "kotlin.jvm.functions",
        "Function0",
        &[TypeArg::Covariant(str_ty)],
    );
    let ec_j0 = expected_callable_of(&ctx, jvm_f0).expect("jvm Function0");
    assert_expected(&ec_j0, Some(&[]), Some(str_ty), false, false, Some(jvm_f0));
    assert!(matches!(ec_j0.kind, TargetKind::Function));

    let jvm_f2 = class_ty(
        ctx.db,
        "kotlin.jvm.functions",
        "Function2",
        &[
            TypeArg::Contravariant(int_ty),
            TypeArg::Contravariant(str_ty),
            TypeArg::Covariant(bool_ty),
        ],
    );
    let ec_j2 = expected_callable_of(&ctx, jvm_f2).expect("jvm Function2");
    assert_expected(
        &ec_j2,
        Some(&[int_ty, str_ty]),
        Some(bool_ty),
        false,
        false,
        Some(jvm_f2),
    );
    assert!(matches!(ec_j2.kind, TargetKind::Function));

    let mut args22: Vec<TypeArg<'_>> = (0..22).map(|_| TypeArg::Invariant(int_ty)).collect();
    args22.push(TypeArg::Invariant(str_ty));
    let f22 = synthetic_ty(ctx.db, "kotlin", &["Function22"], &args22);
    let ec22 = expected_callable_of(&ctx, f22).expect("kotlin.Function22");
    let expected_params = vec![int_ty; 22];
    assert_expected(
        &ec22,
        Some(&expected_params),
        Some(str_ty),
        false,
        false,
        Some(f22),
    );
    assert!(matches!(ec22.kind, TargetKind::Function));
}

#[test]
fn kotlin_base_function_interface_and_star_projections() {
    let (db, sf) = kotlin_setup("");
    let ctx = ctx_of(&db, sf);
    let str_ty = class_ty(ctx.db, "kotlin", "String", &[]);
    let int_ty = class_ty(ctx.db, "kotlin", "Int", &[]);
    let err_ty = Type::new_error(ctx.db);

    let base_fn = class_ty(ctx.db, "kotlin", "Function", &[TypeArg::Covariant(str_ty)]);
    let ec = expected_callable_of(&ctx, base_fn).expect("kotlin.Function<out String>");
    assert_expected(&ec, None, Some(str_ty), false, false, Some(base_fn));
    assert!(matches!(
        ec.kind,
        TargetKind::BaseReflection(BaseReflectionKind::KotlinFunction)
    ));
    assert!(ec.kind.is_reflection());
    assert_eq!(function_parameters(&ctx, base_fn), None);

    let raw_base = class_ty(ctx.db, "kotlin", "Function", &[]);
    let ec_raw = expected_callable_of(&ctx, raw_base).expect("raw kotlin.Function");
    assert_expected(&ec_raw, None, None, false, false, Some(raw_base));
    assert!(matches!(
        ec_raw.kind,
        TargetKind::BaseReflection(BaseReflectionKind::KotlinFunction)
    ));
    assert_eq!(function_parameters(&ctx, raw_base), None);

    let star_base = class_ty(ctx.db, "kotlin", "Function", &[TypeArg::Star]);
    let ec_star = expected_callable_of(&ctx, star_base).expect("kotlin.Function<*>");
    assert_expected(&ec_star, None, Some(err_ty), false, false, Some(star_base));
    assert!(matches!(
        ec_star.kind,
        TargetKind::BaseReflection(BaseReflectionKind::KotlinFunction)
    ));

    let jvm_base = synthetic_ty(
        ctx.db,
        "kotlin.jvm.functions",
        &["Function"],
        &[TypeArg::Invariant(int_ty)],
    );
    let ec_jvm_base = expected_callable_of(&ctx, jvm_base).expect("jvm.functions.Function<Int>");
    assert_expected(
        &ec_jvm_base,
        None,
        Some(int_ty),
        false,
        false,
        Some(jvm_base),
    );
    assert!(matches!(
        ec_jvm_base.kind,
        TargetKind::BaseReflection(BaseReflectionKind::KotlinFunction)
    ));

    let star_fn1 = class_ty(
        ctx.db,
        "kotlin",
        "Function1",
        &[TypeArg::Star, TypeArg::Star],
    );
    let ec_star1 = expected_callable_of(&ctx, star_fn1).expect("kotlin.Function1<*, *>");
    assert_expected(
        &ec_star1,
        Some(&[err_ty]),
        Some(err_ty),
        false,
        false,
        Some(star_fn1),
    );
    assert!(matches!(ec_star1.kind, TargetKind::Function));
}

#[test]
fn kotlin_coroutines_suspend_function_classes() {
    let (db, sf) = kotlin_setup("");
    let ctx = ctx_of(&db, sf);
    let int_ty = class_ty(ctx.db, "kotlin", "Int", &[]);
    let str_ty = class_ty(ctx.db, "kotlin", "String", &[]);
    let bool_ty = class_ty(ctx.db, "kotlin", "Boolean", &[]);
    let dbl_ty = class_ty(ctx.db, "kotlin", "Double", &[]);

    let sf0 = class_ty(
        ctx.db,
        "kotlin.coroutines",
        "SuspendFunction0",
        &[TypeArg::Covariant(str_ty)],
    );
    let ec0 = expected_callable_of(&ctx, sf0).expect("SuspendFunction0");
    assert_expected(&ec0, Some(&[]), Some(str_ty), false, true, Some(sf0));
    assert!(matches!(ec0.kind, TargetKind::Function));
    assert!(!ec0.kind.is_reflection());

    let sf1 = class_ty(
        ctx.db,
        "kotlin.coroutines",
        "SuspendFunction1",
        &[TypeArg::Contravariant(int_ty), TypeArg::Covariant(str_ty)],
    );
    let ec1 = expected_callable_of(&ctx, sf1).expect("SuspendFunction1");
    assert_expected(&ec1, Some(&[int_ty]), Some(str_ty), false, true, Some(sf1));
    assert!(matches!(ec1.kind, TargetKind::Function));
    assert_eq!(function_parameters(&ctx, sf1), Some(vec![int_ty]));

    let sf2 = class_ty(
        ctx.db,
        "kotlin.coroutines",
        "SuspendFunction2",
        &[
            TypeArg::Invariant(int_ty),
            TypeArg::Invariant(bool_ty),
            TypeArg::Invariant(dbl_ty),
        ],
    );
    let ec2 = expected_callable_of(&ctx, sf2).expect("SuspendFunction2");
    assert_expected(
        &ec2,
        Some(&[int_ty, bool_ty]),
        Some(dbl_ty),
        false,
        true,
        Some(sf2),
    );
    assert!(matches!(ec2.kind, TargetKind::Function));

    let bad_targets = [
        class_ty(
            ctx.db,
            "kotlin.coroutines",
            "SuspendFunction1",
            &[TypeArg::Invariant(int_ty)],
        ),
        class_ty(ctx.db, "kotlin.coroutines", "SuspendFunction0", &[]),
        class_ty(
            ctx.db,
            "kotlin.coroutines",
            "SuspendFunction0",
            &[TypeArg::Invariant(int_ty), TypeArg::Invariant(str_ty)],
        ),
        synthetic_ty(
            ctx.db,
            "kotlin.coroutines",
            &["SuspendFunctionFoo"],
            &[TypeArg::Invariant(int_ty)],
        ),
        synthetic_ty(
            ctx.db,
            "kotlin.coroutines",
            &["Continuation"],
            &[TypeArg::Invariant(int_ty)],
        ),
    ];
    for ty in bad_targets {
        assert!(expected_callable_of(&ctx, ty).is_none());
    }
}

#[test]
fn kotlin_reflect_base_interfaces_return_none_params() {
    let (db, sf) = kotlin_setup("");
    let ctx = ctx_of(&db, sf);
    let int_ty = class_ty(ctx.db, "kotlin", "Int", &[]);
    let str_ty = class_ty(ctx.db, "kotlin", "String", &[]);
    let bool_ty = class_ty(ctx.db, "kotlin", "Boolean", &[]);
    let dbl_ty = class_ty(ctx.db, "kotlin", "Double", &[]);
    let err_ty = Type::new_error(ctx.db);

    let cases = [
        ("KCallable", str_ty, BaseReflectionKind::KCallable),
        ("KFunction", int_ty, BaseReflectionKind::KFunction),
        ("KProperty", bool_ty, BaseReflectionKind::KProperty),
        (
            "KMutableProperty",
            dbl_ty,
            BaseReflectionKind::KMutableProperty,
        ),
    ];

    for (name, ret_ty, expected_kind) in cases {
        let applied = class_ty(
            ctx.db,
            "kotlin.reflect",
            name,
            &[TypeArg::Covariant(ret_ty)],
        );
        let ec = expected_callable_of(&ctx, applied).expect(name);
        assert_expected(&ec, None, Some(ret_ty), false, false, Some(applied));
        assert!(matches!(ec.kind, TargetKind::BaseReflection(k) if k == expected_kind));
        assert!(ec.kind.is_reflection());
        assert_eq!(function_parameters(&ctx, applied), None);

        let raw = class_ty(ctx.db, "kotlin.reflect", name, &[]);
        let ec_raw = expected_callable_of(&ctx, raw).expect("raw base reflection");
        assert_expected(&ec_raw, None, None, false, false, Some(raw));
        assert!(matches!(ec_raw.kind, TargetKind::BaseReflection(k) if k == expected_kind));

        let star = class_ty(ctx.db, "kotlin.reflect", name, &[TypeArg::Star]);
        let ec_star = expected_callable_of(&ctx, star).expect("star base reflection");
        assert_expected(&ec_star, None, Some(err_ty), false, false, Some(star));
        assert!(matches!(ec_star.kind, TargetKind::BaseReflection(k) if k == expected_kind));
    }
}

#[test]
fn kotlin_reflect_kfunction_and_ksuspend_function() {
    let (db, sf) = kotlin_setup("");
    let ctx = ctx_of(&db, sf);
    let int_ty = class_ty(ctx.db, "kotlin", "Int", &[]);
    let long_ty = class_ty(ctx.db, "kotlin", "Long", &[]);
    let str_ty = class_ty(ctx.db, "kotlin", "String", &[]);
    let bool_ty = class_ty(ctx.db, "kotlin", "Boolean", &[]);
    let dbl_ty = class_ty(ctx.db, "kotlin", "Double", &[]);
    let err_ty = Type::new_error(ctx.db);

    let kf0 = class_ty(
        ctx.db,
        "kotlin.reflect",
        "KFunction0",
        &[TypeArg::Covariant(str_ty)],
    );
    let ec0 = expected_callable_of(&ctx, kf0).expect("KFunction0");
    assert_expected(&ec0, Some(&[]), Some(str_ty), false, false, Some(kf0));
    assert!(matches!(ec0.kind, TargetKind::ReflectionFunction));
    assert!(ec0.kind.is_reflection());

    let kf1 = class_ty(
        ctx.db,
        "kotlin.reflect",
        "KFunction1",
        &[TypeArg::Contravariant(int_ty), TypeArg::Covariant(str_ty)],
    );
    let ec1 = expected_callable_of(&ctx, kf1).expect("KFunction1");
    assert_expected(&ec1, Some(&[int_ty]), Some(str_ty), false, false, Some(kf1));
    assert!(matches!(ec1.kind, TargetKind::ReflectionFunction));
    assert_eq!(function_parameters(&ctx, kf1), Some(vec![int_ty]));

    let kf2 = class_ty(
        ctx.db,
        "kotlin.reflect",
        "KFunction2",
        &[
            TypeArg::Invariant(int_ty),
            TypeArg::Invariant(long_ty),
            TypeArg::Invariant(dbl_ty),
        ],
    );
    let ec2 = expected_callable_of(&ctx, kf2).expect("KFunction2");
    assert_expected(
        &ec2,
        Some(&[int_ty, long_ty]),
        Some(dbl_ty),
        false,
        false,
        Some(kf2),
    );
    assert!(matches!(ec2.kind, TargetKind::ReflectionFunction));

    let ksf0 = class_ty(
        ctx.db,
        "kotlin.reflect",
        "KSuspendFunction0",
        &[TypeArg::Covariant(str_ty)],
    );
    let ec_s0 = expected_callable_of(&ctx, ksf0).expect("KSuspendFunction0");
    assert_expected(&ec_s0, Some(&[]), Some(str_ty), false, true, Some(ksf0));
    assert!(matches!(ec_s0.kind, TargetKind::ReflectionFunction));

    let ksf1 = class_ty(
        ctx.db,
        "kotlin.reflect",
        "KSuspendFunction1",
        &[TypeArg::Contravariant(int_ty), TypeArg::Covariant(bool_ty)],
    );
    let ec_s1 = expected_callable_of(&ctx, ksf1).expect("KSuspendFunction1");
    assert_expected(
        &ec_s1,
        Some(&[int_ty]),
        Some(bool_ty),
        false,
        true,
        Some(ksf1),
    );
    assert!(matches!(ec_s1.kind, TargetKind::ReflectionFunction));

    let kf1_star = class_ty(
        ctx.db,
        "kotlin.reflect",
        "KFunction1",
        &[TypeArg::Star, TypeArg::Invariant(str_ty)],
    );
    let ec_star = expected_callable_of(&ctx, kf1_star).expect("KFunction1<*, String>");
    assert_expected(
        &ec_star,
        Some(&[err_ty]),
        Some(str_ty),
        false,
        false,
        Some(kf1_star),
    );

    assert!(
        expected_callable_of(
            &ctx,
            class_ty(
                ctx.db,
                "kotlin.reflect",
                "KFunction1",
                &[TypeArg::Invariant(int_ty)]
            )
        )
        .is_none()
    );
    assert!(
        expected_callable_of(
            &ctx,
            class_ty(ctx.db, "kotlin.reflect", "KSuspendFunction1", &[])
        )
        .is_none()
    );
}

#[test]
fn kotlin_reflect_kproperty_and_kmutable_property() {
    let (db, sf) = kotlin_setup("");
    let ctx = ctx_of(&db, sf);
    let int_ty = class_ty(ctx.db, "kotlin", "Int", &[]);
    let str_ty = class_ty(ctx.db, "kotlin", "String", &[]);
    let bool_ty = class_ty(ctx.db, "kotlin", "Boolean", &[]);

    let kp0 = class_ty(
        ctx.db,
        "kotlin.reflect",
        "KProperty0",
        &[TypeArg::Covariant(str_ty)],
    );
    let ec_p0 = expected_callable_of(&ctx, kp0).expect("KProperty0");
    assert_expected(&ec_p0, Some(&[]), Some(str_ty), false, false, Some(kp0));
    assert!(matches!(
        ec_p0.kind,
        TargetKind::ReflectionProperty { mutable: false }
    ));
    assert!(ec_p0.kind.is_reflection());

    let kp1 = class_ty(
        ctx.db,
        "kotlin.reflect",
        "KProperty1",
        &[TypeArg::Invariant(int_ty), TypeArg::Covariant(str_ty)],
    );
    let ec_p1 = expected_callable_of(&ctx, kp1).expect("KProperty1");
    assert_expected(
        &ec_p1,
        Some(&[int_ty]),
        Some(str_ty),
        false,
        false,
        Some(kp1),
    );
    assert!(matches!(
        ec_p1.kind,
        TargetKind::ReflectionProperty { mutable: false }
    ));
    assert_eq!(function_parameters(&ctx, kp1), Some(vec![int_ty]));

    let kmp0 = class_ty(
        ctx.db,
        "kotlin.reflect",
        "KMutableProperty0",
        &[TypeArg::Invariant(int_ty)],
    );
    let ec_mp0 = expected_callable_of(&ctx, kmp0).expect("KMutableProperty0");
    assert_expected(&ec_mp0, Some(&[]), Some(int_ty), false, false, Some(kmp0));
    assert!(matches!(
        ec_mp0.kind,
        TargetKind::ReflectionProperty { mutable: true }
    ));

    let kmp1 = class_ty(
        ctx.db,
        "kotlin.reflect",
        "KMutableProperty1",
        &[TypeArg::Invariant(str_ty), TypeArg::Invariant(int_ty)],
    );
    let ec_mp1 = expected_callable_of(&ctx, kmp1).expect("KMutableProperty1");
    assert_expected(
        &ec_mp1,
        Some(&[str_ty]),
        Some(int_ty),
        false,
        false,
        Some(kmp1),
    );
    assert!(matches!(
        ec_mp1.kind,
        TargetKind::ReflectionProperty { mutable: true }
    ));

    let invalid = [
        class_ty(ctx.db, "kotlin.reflect", "KProperty0", &[]),
        class_ty(
            ctx.db,
            "kotlin.reflect",
            "KProperty0",
            &[TypeArg::Invariant(int_ty), TypeArg::Invariant(str_ty)],
        ),
        class_ty(
            ctx.db,
            "kotlin.reflect",
            "KProperty1",
            &[TypeArg::Invariant(int_ty)],
        ),
        class_ty(
            ctx.db,
            "kotlin.reflect",
            "KMutableProperty1",
            &[TypeArg::Invariant(int_ty)],
        ),
        synthetic_ty(
            ctx.db,
            "kotlin.reflect",
            &["KProperty2"],
            &[
                TypeArg::Invariant(int_ty),
                TypeArg::Invariant(str_ty),
                TypeArg::Invariant(bool_ty),
            ],
        ),
        synthetic_ty(ctx.db, "kotlin.reflect", &["KType"], &[]),
        synthetic_ty(
            ctx.db,
            "kotlin.reflect",
            &["KFunctionFoo"],
            &[TypeArg::Invariant(int_ty)],
        ),
    ];
    for ty in invalid {
        assert!(expected_callable_of(&ctx, ty).is_none());
    }
}

#[test]
fn malformed_function_class_arity_and_nested_class_path() {
    let (db, sf) = kotlin_setup("");
    let ctx = ctx_of(&db, sf);
    let int_ty = class_ty(ctx.db, "kotlin", "Int", &[]);
    let str_ty = class_ty(ctx.db, "kotlin", "String", &[]);
    let bool_ty = class_ty(ctx.db, "kotlin", "Boolean", &[]);

    let invalid = [
        class_ty(ctx.db, "kotlin.jvm.functions", "Function0", &[]),
        class_ty(
            ctx.db,
            "kotlin.jvm.functions",
            "Function1",
            &[TypeArg::Invariant(int_ty)],
        ),
        class_ty(
            ctx.db,
            "kotlin.jvm.functions",
            "Function1",
            &[
                TypeArg::Invariant(int_ty),
                TypeArg::Invariant(str_ty),
                TypeArg::Invariant(bool_ty),
            ],
        ),
        synthetic_ty(
            ctx.db,
            "kotlin",
            &["FunctionFoo"],
            &[TypeArg::Invariant(int_ty)],
        ),
        synthetic_ty(
            ctx.db,
            "kotlin",
            &["Function-1"],
            &[TypeArg::Invariant(int_ty)],
        ),
        synthetic_ty(
            ctx.db,
            "kotlin.reflect",
            &["Outer", "KFunction0"],
            &[TypeArg::Invariant(str_ty)],
        ),
        synthetic_ty(
            ctx.db,
            "kotlin",
            &["Outer", "Function1"],
            &[TypeArg::Invariant(int_ty), TypeArg::Invariant(str_ty)],
        ),
    ];
    for ty in invalid {
        assert!(expected_callable_of(&ctx, ty).is_none());
    }
}

#[test]
fn kotlin_fun_interface_sam_targets_plain_generic_suspend_and_extension() {
    let (db, sf) = kotlin_setup(
        "fun interface IntPred { fun test(x: Int): Boolean }\n\
         fun interface Mapper<T, R> { fun map(t: T): R }\n\
         fun interface SuspendOp { suspend fun run(s: String): Int }\n\
         fun interface ExtOp { fun String.format(n: Int): Boolean }\n\
         interface PlainNotFun { fun test(x: Int): Boolean }\n\
         interface EmptyMarker\n\
         interface TwoAbstracts { fun a(): Int; fun b(): String }\n\
         class ConcreteClass\n",
    );
    let ctx = ctx_of(&db, sf);
    let int_ty = class_ty(ctx.db, "kotlin", "Int", &[]);
    let str_ty = class_ty(ctx.db, "kotlin", "String", &[]);
    let bool_ty = class_ty(ctx.db, "kotlin", "Boolean", &[]);

    let pred = class_ty(ctx.db, "test", "IntPred", &[]);
    let ec_pred = expected_callable_of(&ctx, pred).expect("IntPred");
    assert_expected(
        &ec_pred,
        Some(&[int_ty]),
        Some(bool_ty),
        false,
        false,
        Some(pred),
    );
    assert!(matches!(ec_pred.kind, TargetKind::Sam(t) if t == pred));
    assert!(!ec_pred.kind.is_reflection());
    assert_eq!(function_parameters(&ctx, pred), Some(vec![int_ty]));

    let mapper = class_ty(
        ctx.db,
        "test",
        "Mapper",
        &[TypeArg::Invariant(str_ty), TypeArg::Invariant(int_ty)],
    );
    let ec_map = expected_callable_of(&ctx, mapper).expect("Mapper<String, Int>");
    assert_expected(
        &ec_map,
        Some(&[str_ty]),
        Some(int_ty),
        false,
        false,
        Some(mapper),
    );
    assert!(matches!(ec_map.kind, TargetKind::Sam(t) if t == mapper));

    let susp = class_ty(ctx.db, "test", "SuspendOp", &[]);
    let ec_susp = expected_callable_of(&ctx, susp).expect("SuspendOp");
    assert_expected(
        &ec_susp,
        Some(&[str_ty]),
        Some(int_ty),
        false,
        true,
        Some(susp),
    );
    assert!(matches!(ec_susp.kind, TargetKind::Sam(t) if t == susp));

    let ext = class_ty(ctx.db, "test", "ExtOp", &[]);
    let ec_ext = expected_callable_of(&ctx, ext).expect("ExtOp");
    assert_expected(
        &ec_ext,
        Some(&[str_ty, int_ty]),
        Some(bool_ty),
        true,
        false,
        Some(ext),
    );
    assert!(matches!(ec_ext.kind, TargetKind::Sam(t) if t == ext));
    assert_eq!(function_parameters(&ctx, ext), Some(vec![str_ty, int_ty]));

    for non_sam in [
        "PlainNotFun",
        "EmptyMarker",
        "TwoAbstracts",
        "ConcreteClass",
    ] {
        let ty = class_ty(ctx.db, "test", non_sam, &[]);
        assert!(expected_callable_of(&ctx, ty).is_none(), "{non_sam}");
        assert!(function_parameters(&ctx, ty).is_none(), "{non_sam}");
    }
}

#[test]
fn java_sam_interfaces_from_kotlin_and_java_contexts() {
    let (db, java_sf, kt_sf) =
        kotlin_and_java_setup("", "interface KtPlainSingle { fun go(x: Int): String }\n");
    let kctx = ctx_of(&db, kt_sf);
    let jctx = ctx_of(&db, java_sf);

    let j_str = java_ty(jctx.db, "java.lang", "String", &[]);
    let j_int = java_ty(jctx.db, "java.lang", "Integer", &[]);
    let j_bool = java_ty(jctx.db, "java.lang", "Boolean", &[]);

    let runnable = class_ty(kctx.db, "java.lang", "Runnable", &[]);
    let ec_run_kt = expected_callable_of(&kctx, runnable).expect("Runnable in Kotlin");
    assert_eq!(ec_run_kt.params.as_deref(), Some(&[][..]));
    assert!(!ec_run_kt.takes_receiver);
    assert!(!ec_run_kt.suspend);
    assert!(matches!(ec_run_kt.kind, TargetKind::Sam(t) if t == runnable));

    let ec_run_java = expected_callable_of(&jctx, runnable).expect("Runnable in Java");
    assert_eq!(ec_run_java.params.as_deref(), Some(&[][..]));
    assert_eq!(ec_run_java.ret, Some(Type::new_unit(jctx.db)));
    assert!(matches!(ec_run_java.kind, TargetKind::Sam(t) if t == runnable));

    let j_bifn = java_ty(
        jctx.db,
        "java.util.function",
        "BiFunction",
        &[
            TypeArg::Invariant(j_str),
            TypeArg::Invariant(j_int),
            TypeArg::Invariant(j_bool),
        ],
    );
    let ec_bi = expected_callable_of(&jctx, j_bifn).expect("BiFunction in Java");
    assert_expected(
        &ec_bi,
        Some(&[j_str, j_int]),
        Some(j_bool),
        false,
        false,
        Some(j_bifn),
    );
    assert!(matches!(ec_bi.kind, TargetKind::Sam(t) if t == j_bifn));

    let ec_bi_kt = expected_callable_of(&kctx, j_bifn).expect("BiFunction in Kotlin");
    assert_eq!(ec_bi_kt.params.as_ref().map(Vec::len), Some(2));
    assert!(ec_bi_kt.ret.is_some());
    assert!(matches!(ec_bi_kt.kind, TargetKind::Sam(t) if t == j_bifn));

    let kt_plain = class_ty(kctx.db, "ktest", "KtPlainSingle", &[]);
    assert!(expected_callable_of(&kctx, kt_plain).is_none());
    let ec_kt_plain_in_java =
        expected_callable_of(&jctx, kt_plain).expect("KtPlainSingle is SAM under Java rule");
    assert!(matches!(ec_kt_plain_in_java.kind, TargetKind::Sam(t) if t == kt_plain));
    assert_eq!(ec_kt_plain_in_java.params.as_ref().map(Vec::len), Some(1));
}

#[test]
fn non_callable_type_kinds_return_none() {
    let (db, sf) = kotlin_setup("class Box<T>\n");
    let ctx = ctx_of(&db, sf);
    let box_tid = common::resolve_class(ctx.db, "test", "Box");
    let str_ty = class_ty(ctx.db, "kotlin", "String", &[]);
    let fn_ty = common::fn_ty(ctx.db, None, &[str_ty], str_ty, false);

    let non_callables = [
        common::prim_ty(ctx.db, PrimitiveType::Int),
        Type::new_unit(ctx.db),
        Type::new_error(ctx.db),
        Type::new_never(ctx.db, Nullability::NotNull),
        Type::null_type(ctx.db),
        common::array_ty(ctx.db, str_ty),
        Type::new(
            ctx.db,
            TypeKind::TypeParam {
                owner: box_tid,
                index: 0,
            },
            Nullability::NotNull,
        ),
        Type::new(
            ctx.db,
            TypeKind::Flexible {
                lower: fn_ty,
                upper: fn_ty,
            },
            Nullability::NotNull,
        ),
        Type::new(
            ctx.db,
            TypeKind::Intersection(Box::new([fn_ty, str_ty])),
            Nullability::NotNull,
        ),
        Type::new(
            ctx.db,
            TypeKind::InferVar {
                id: InferVarId::new(1),
                flavour: InferVarFlavour::Invocation,
            },
            Nullability::NotNull,
        ),
    ];

    for ty in non_callables {
        assert!(expected_callable_of(&ctx, ty).is_none());
        assert!(function_parameters(&ctx, ty).is_none());
    }
}

#[test]
fn current_expected_callable_all_expected_variants_and_stack() {
    let (db, sf) = kotlin_setup("fun interface Consumer { fun accept(s: String) }\n");
    let mut ctx = ctx_of(&db, sf);
    let int_ty = class_ty(ctx.db, "kotlin", "Int", &[]);
    let str_ty = class_ty(ctx.db, "kotlin", "String", &[]);
    let bool_ty = class_ty(ctx.db, "kotlin", "Boolean", &[]);
    let fn_ty = common::fn_ty(ctx.db, None, &[int_ty], str_ty, false);
    let kfn1 = class_ty(
        ctx.db,
        "kotlin.reflect",
        "KFunction1",
        &[TypeArg::Invariant(int_ty), TypeArg::Invariant(bool_ty)],
    );
    let consumer = class_ty(ctx.db, "test", "Consumer", &[]);

    assert!(current_expected_callable(&ctx).is_none());

    ctx.push_expected(Expected::Nothing);
    assert!(current_expected_callable(&ctx).is_none());

    ctx.push_expected(Expected::Unknown);
    assert!(current_expected_callable(&ctx).is_none());

    ctx.push_expected(Expected::Inferred(InferTy::Resolved(fn_ty)));
    assert!(current_expected_callable(&ctx).is_none());

    let var = ctx.table.fresh_var();
    ctx.push_expected(Expected::Type(var));
    assert!(current_expected_callable(&ctx).is_none());

    ctx.push_expected(Expected::Type(InferTy::IntLiteral));
    assert!(current_expected_callable(&ctx).is_none());

    ctx.push_expected(Expected::Type(InferTy::Resolved(str_ty)));
    assert!(current_expected_callable(&ctx).is_none());

    ctx.push_expected(Expected::Type(InferTy::Resolved(fn_ty)));
    let ec_fn = current_expected_callable(&ctx).expect("Expected::Type(fn_ty)");
    assert_expected(
        &ec_fn,
        Some(&[int_ty]),
        Some(str_ty),
        false,
        false,
        Some(fn_ty),
    );
    assert!(matches!(ec_fn.kind, TargetKind::Function));

    ctx.push_expected(Expected::Type(InferTy::Resolved(kfn1)));
    let ec_kf = current_expected_callable(&ctx).expect("Expected::Type(kfn1)");
    assert_expected(
        &ec_kf,
        Some(&[int_ty]),
        Some(bool_ty),
        false,
        false,
        Some(kfn1),
    );
    assert!(matches!(ec_kf.kind, TargetKind::ReflectionFunction));

    ctx.push_expected(Expected::Type(InferTy::Resolved(consumer)));
    let ec_sam = current_expected_callable(&ctx).expect("Expected::Type(consumer)");
    assert!(matches!(ec_sam.kind, TargetKind::Sam(t) if t == consumer));
    assert_eq!(ec_sam.params.as_deref(), Some(&[str_ty][..]));

    ctx.push_expected(Expected::CallbackInputs(Arc::new(CallbackInputs {
        receiver: None,
        params: Box::new([int_ty, str_ty]),
        suspend: false,
    })));
    let ec_cb_plain = current_expected_callable(&ctx).expect("CallbackInputs plain");
    assert_expected(
        &ec_cb_plain,
        Some(&[int_ty, str_ty]),
        None,
        false,
        false,
        None,
    );
    assert!(matches!(ec_cb_plain.kind, TargetKind::CallbackInputs));
    assert!(!ec_cb_plain.kind.is_reflection());

    ctx.push_expected(Expected::CallbackInputs(Arc::new(CallbackInputs {
        receiver: Some(str_ty),
        params: Box::new([int_ty]),
        suspend: true,
    })));
    let ec_cb_ext = current_expected_callable(&ctx).expect("CallbackInputs ext suspend");
    assert_expected(&ec_cb_ext, Some(&[str_ty, int_ty]), None, true, true, None);
    assert!(matches!(ec_cb_ext.kind, TargetKind::CallbackInputs));

    ctx.push_expected(Expected::CallbackInputs(Arc::new(CallbackInputs {
        receiver: None,
        params: Box::new([]),
        suspend: false,
    })));
    let ec_cb_empty = current_expected_callable(&ctx).expect("CallbackInputs empty");
    assert_expected(&ec_cb_empty, Some(&[]), None, false, false, None);

    ctx.pop_expected();
    assert!(
        current_expected_callable(&ctx)
            .expect("restored ext")
            .takes_receiver
    );
    ctx.pop_expected();
    assert!(
        !current_expected_callable(&ctx)
            .expect("restored plain")
            .takes_receiver
    );
    ctx.pop_expected();
    assert!(matches!(
        current_expected_callable(&ctx).expect("restored sam").kind,
        TargetKind::Sam(_)
    ));
}
