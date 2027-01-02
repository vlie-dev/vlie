// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Extension functions, argument mapping (named, defaults, trailing lambdas,
//! varargs), source array constructors, and receiver-fallback edge cases.

use vlie_declaration_index::{
    ClassViewKey, declared_nested_type_id_in, resolve_type_id_in_view, source_facade,
};
use vlie_declaration_types::InlineParamKind;
use vlie_hir_queries::Expr;
use vlie_name_resolution::ConventionName;
use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeKind};
use vlie_type_relations::inline_argument::InlineCallee;

use super::{
    InlineChecker, applied_type, class_ctor_index, class_method_index, find_call, find_nth_call,
    lower_top_level_fn, top_level_fn_index,
};

// ── Extension inline functions (receiver_type offset) ────────────────────────

#[test]
fn extension_inline_functions_account_for_receiver_type_offset() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Foo\n\
         inline fun Foo.ext(block: () -> Unit) { block() }\n\
         inline fun Foo.extTwo(x: Int, block: () -> Unit) { block() }\n\
         inline fun Foo.extKinds(\n\
             noinline a: () -> Unit,\n\
             crossinline b: () -> Unit,\n\
             c: () -> Unit,\n\
         ) {}\n\
         inline fun <T> T.extGeneric(x: T, block: (T) -> Unit) { block(x) }\n\
         class Host {\n\
             inline fun Foo.memberExt(x: Int, block: () -> Unit) { block() }\n\
         }\n\
         fun caller(foo: Foo, host: Host) {\n\
             foo.ext { }\n\
             foo.extTwo(1) { }\n\
             foo.extKinds({ }, { }, { })\n\
             foo.extGeneric(foo) { _ -> }\n\
             with(host) { foo.memberExt(1) { } }\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let file = sf.file_id(db);
    let view = ClassViewKey::of_file(db, file);
    let facade = source_facade(db, sf).expect("file facade");
    let host = resolve_type_id_in_view(db, view, "", "Host").expect("Host");
    let bwsm = lower_top_level_fn(db, sf, "caller");
    let checker = InlineChecker {
        db,
        file,
        bwsm: &bwsm,
    };

    for &(fn_name, expected) in &[
        ("ext", &[InlineParamKind::Inline][..]),
        (
            "extTwo",
            &[InlineParamKind::NonInline, InlineParamKind::Inline],
        ),
        (
            "extKinds",
            &[
                InlineParamKind::Noinline,
                InlineParamKind::Crossinline,
                InlineParamKind::Inline,
            ],
        ),
        (
            "extGeneric",
            &[InlineParamKind::NonInline, InlineParamKind::Inline],
        ),
    ] {
        let idx = top_level_fn_index(db, sf, fn_name);
        checker.check_args(
            find_call(&bwsm, fn_name),
            Some(InlineCallee::Function(facade, idx)),
            None,
            expected,
            fn_name,
        );
    }

    let member_ext_idx = class_method_index(db, sf, "Host", "memberExt");
    checker.check_args(
        find_call(&bwsm, "memberExt"),
        Some(InlineCallee::Function(host, member_ext_idx)),
        None,
        &[InlineParamKind::NonInline, InlineParamKind::Inline],
        "Host.memberExt",
    );
}

// ── Named arguments, default parameters, trailing lambdas, varargs ───────────

#[test]
fn named_arguments_defaults_trailing_lambdas_and_varargs_map_to_declared_params() {
    let (mut db, sf) = TestDb::single_kotlin(
        "inline fun two(a: Int, b: () -> Unit) { b() }\n\
         inline fun withDefaults(\n\
             a: Int = 0,\n\
             noinline b: () -> Unit = {},\n\
             crossinline c: () -> Unit = {},\n\
             d: () -> Unit = {},\n\
         ) {}\n\
         inline fun trailTarget(a: Int = 0, b: String = \"\", block: () -> Unit) { block() }\n\
         inline fun trailCross(a: Int = 0, crossinline block: () -> Unit) { block() }\n\
         inline fun trailNo(a: Int = 0, noinline block: () -> Unit) { block() }\n\
         inline fun withVararg(vararg xs: Int, block: () -> Unit) { block() }\n\
         fun caller() {\n\
             two(b = { }, a = 1)\n\
             withDefaults(d = { })\n\
             withDefaults(c = { }, b = { })\n\
             trailTarget { }\n\
             trailTarget(1) { }\n\
             trailCross { }\n\
             trailNo { }\n\
             withVararg(1, 2, 3) { }\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let file = sf.file_id(db);
    let facade = source_facade(db, sf).expect("file facade");
    let bwsm = lower_top_level_fn(db, sf, "caller");
    let checker = InlineChecker {
        db,
        file,
        bwsm: &bwsm,
    };

    let cases: &[(&str, usize, &[InlineParamKind], &str)] = &[
        (
            "two",
            0,
            &[InlineParamKind::Inline, InlineParamKind::NonInline],
            "two(b = {}, a = 1)",
        ),
        (
            "withDefaults",
            0,
            &[InlineParamKind::Inline],
            "withDefaults(d = {})",
        ),
        (
            "withDefaults",
            1,
            &[InlineParamKind::Crossinline, InlineParamKind::Noinline],
            "withDefaults(c = {}, b = {})",
        ),
        (
            "trailTarget",
            0,
            &[InlineParamKind::Inline],
            "trailTarget { }",
        ),
        (
            "trailTarget",
            1,
            &[InlineParamKind::NonInline, InlineParamKind::Inline],
            "trailTarget(1) { }",
        ),
        (
            "trailCross",
            0,
            &[InlineParamKind::Crossinline],
            "trailCross { }",
        ),
        ("trailNo", 0, &[InlineParamKind::Noinline], "trailNo { }"),
        (
            "withVararg",
            0,
            &[
                InlineParamKind::NonInline,
                InlineParamKind::NonInline,
                InlineParamKind::NonInline,
                InlineParamKind::Inline,
            ],
            "withVararg(1, 2, 3) { }",
        ),
    ];

    for &(fn_name, nth, expected, label) in cases {
        let idx = top_level_fn_index(db, sf, fn_name);
        checker.check_args(
            find_nth_call(&bwsm, fn_name, nth),
            Some(InlineCallee::Function(facade, idx)),
            None,
            expected,
            label,
        );
    }
}

// ── InlineCallee::Constructor (Kotlin array constructors vs ordinary classes) ─

#[test]
fn array_constructors_inline_second_parameter_across_all_kotlin_array_classes() {
    let mut db = TestDb::new();
    let (kt_arrays, _) = db.add_kotlin(
        "package kotlin\n\
         class Array<T> { constructor(size: Int, init: (Int) -> T) }\n\
         class ByteArray { constructor(size: Int); constructor(size: Int, init: (Int) -> Byte) }\n\
         class ShortArray { constructor(size: Int); constructor(size: Int, init: (Int) -> Short) }\n\
         class IntArray {\n\
             constructor(size: Int)\n\
             constructor(size: Int, init: (Int) -> Int)\n\
             constructor(size: Int, fill: Int, extra: Int)\n\
         }\n\
         class LongArray { constructor(size: Int); constructor(size: Int, init: (Int) -> Long) }\n\
         class FloatArray { constructor(size: Int); constructor(size: Int, init: (Int) -> Float) }\n\
         class DoubleArray { constructor(size: Int); constructor(size: Int, init: (Int) -> Double) }\n\
         class CharArray { constructor(size: Int); constructor(size: Int, init: (Int) -> Char) }\n\
         class BooleanArray { constructor(size: Int); constructor(size: Int, init: (Int) -> Boolean) }\n\
         class NotAnArray { constructor(size: Int, init: (Int) -> Int) }\n\
         class Outer { class Array<T> { constructor(size: Int, init: (Int) -> T) } }\n",
    );
    let (other_pkg, _) = db.add_kotlin(
        "package other\n\
         class Array<T> { constructor(size: Int, init: (Int) -> T) }\n",
    );
    let (caller_sf, caller_file) = db.add_kotlin(
        "fun caller() {\n\
             Array(3) { it }\n\
             IntArray(3)\n\
             IntArray(3, 0, 1)\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, caller_file);
    let bwsm = lower_top_level_fn(db, caller_sf, "caller");
    let checker = InlineChecker {
        db,
        file: caller_file,
        bwsm: &bwsm,
    };
    let array_call = find_call(&bwsm, "Array");
    let int_array_1 = find_nth_call(&bwsm, "IntArray", 0);
    let int_array_3 = find_nth_call(&bwsm, "IntArray", 1);

    for class_name in [
        "Array",
        "ByteArray",
        "ShortArray",
        "IntArray",
        "LongArray",
        "FloatArray",
        "DoubleArray",
        "CharArray",
        "BooleanArray",
    ] {
        let tid = resolve_type_id_in_view(db, view, "kotlin", class_name)
            .unwrap_or_else(|| panic!("expected kotlin.{class_name}"));
        let ctor_2 = class_ctor_index(db, kt_arrays, class_name, 2);
        checker.check_args(
            array_call,
            Some(InlineCallee::Constructor(tid, ctor_2)),
            None,
            &[InlineParamKind::NonInline, InlineParamKind::Inline],
            &format!("kotlin.{class_name} 2-param ctor"),
        );
    }

    // 1-param and 3-param constructors on `kotlin.IntArray` are NonInline.
    let int_array_tid = resolve_type_id_in_view(db, view, "kotlin", "IntArray").expect("IntArray");
    checker.check(
        int_array_1,
        0,
        Some(InlineCallee::Constructor(
            int_array_tid,
            class_ctor_index(db, kt_arrays, "IntArray", 1),
        )),
        None,
        Some(InlineParamKind::NonInline),
        "IntArray 1-param ctor",
    );
    checker.check(
        int_array_3,
        1,
        Some(InlineCallee::Constructor(
            int_array_tid,
            class_ctor_index(db, kt_arrays, "IntArray", 3),
        )),
        None,
        Some(InlineParamKind::NonInline),
        "IntArray 3-param ctor",
    );

    // Non-array class in `kotlin`, nested `kotlin.Outer.Array`, and `other.Array` are NonInline.
    let not_an_array =
        resolve_type_id_in_view(db, view, "kotlin", "NotAnArray").expect("NotAnArray");
    let outer = resolve_type_id_in_view(db, view, "kotlin", "Outer").expect("kotlin.Outer");
    let nested_array =
        declared_nested_type_id_in(db, view, outer, "Array").expect("kotlin.Outer.Array");
    let other_array = resolve_type_id_in_view(db, view, "other", "Array").expect("other.Array");

    for (tid, ctor_idx, label) in [
        (
            not_an_array,
            class_ctor_index(db, kt_arrays, "NotAnArray", 2),
            "kotlin.NotAnArray",
        ),
        (nested_array, 0, "kotlin.Outer.Array"),
        (
            other_array,
            class_ctor_index(db, other_pkg, "Array", 2),
            "other.Array",
        ),
    ] {
        checker.check(
            array_call,
            1,
            Some(InlineCallee::Constructor(tid, ctor_idx)),
            None,
            Some(InlineParamKind::NonInline),
            label,
        );
    }
}

// ── Fallback edge cases returning None and non-Call expressions ──────────────

#[test]
fn receiver_fallback_and_invalid_callee_edge_cases_return_none_or_direct_index() {
    let (mut db, sf) = TestDb::single_kotlin(
        "val topProp: Int = 0\n\
         inline fun topInline(block: () -> Unit) { block() }\n\
         class Host {\n\
             val prop: Int = 0\n\
             inline fun present(block: () -> Unit) { block() }\n\
         }\n\
         fun caller(h: Host) {\n\
             val x = 42\n\
             topInline { }\n\
             h.missing { }\n\
             h.prop { }\n\
             h.invoke({ })\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let file = sf.file_id(db);
    let view = ClassViewKey::of_file(db, file);
    let facade = source_facade(db, sf).expect("file facade");
    let host = resolve_type_id_in_view(db, view, "", "Host").expect("Host");
    let host_ty = applied_type(db, host);
    let bwsm = lower_top_level_fn(db, sf, "caller");
    let checker = InlineChecker {
        db,
        file,
        bwsm: &bwsm,
    };

    let literal_expr = bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, Expr::Literal(_)).then_some(id))
        .expect("literal expression");

    // Non-Call expression: None on fallback, direct `arg_index` on selected Function.
    checker.check(
        literal_expr,
        0,
        None,
        Some(host_ty),
        None,
        "non-Call with selected = None",
    );
    let top_inline_idx = top_level_fn_index(db, sf, "topInline");
    checker.check(
        literal_expr,
        0,
        Some(InlineCallee::Function(facade, top_inline_idx)),
        None,
        Some(InlineParamKind::Inline),
        "non-Call with selected Function uses arg_index directly",
    );

    let unqual_call = find_call(&bwsm, "topInline");
    let missing_call = find_call(&bwsm, "missing");
    let prop_call = find_call(&bwsm, "prop");

    // Direct `h.invoke({ })` lowers with `method_name == "invoke"` and a non-FieldAccess receiver.
    let invoke_call = bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            Expr::Call {
                receiver: Some(recv),
                method_name,
                ..
            } if method_name.as_str() == ConventionName::Invoke.as_str()
                && !matches!(&bwsm.body.exprs[*recv], Expr::FieldAccess { .. }) =>
            {
                Some(id)
            }
            _ => None,
        })
        .expect("direct invoke call with non-FieldAccess receiver");

    let prim_ty = Type::new(
        db,
        TypeKind::Primitive(PrimitiveType::Int),
        Nullability::NotNull,
    );
    let err_tid = TypeId::new(
        db,
        DeclOrigin::Error,
        FqName::from_segments("missing", &["Ghost"]),
    );
    let err_ty = applied_type(db, err_tid);

    for (call, recv_ty, label) in [
        (unqual_call, Some(host_ty), "unqualified call (no receiver)"),
        (missing_call, Some(host_ty), "missing method on receiver"),
        (prop_call, Some(host_ty), "property name instead of method"),
        (
            invoke_call,
            Some(host_ty),
            "invoke call with non-FieldAccess receiver",
        ),
        (missing_call, None, "type_of returns None"),
        (missing_call, Some(prim_ty), "type_of returns Primitive"),
        (missing_call, Some(err_ty), "receiver has non-Source origin"),
    ] {
        checker.check(call, 0, None, recv_ty, None, label);
    }

    // Invalid member indices on facade/class and Error-origin selected callee yield None.
    for (owner, bad_idx, label) in [
        (facade, 0u32, "facade property index"),
        (facade, 99u32, "facade out-of-bounds index"),
        (host, 0u32, "class property index"),
        (host, 99u32, "class out-of-bounds index"),
        (err_tid, 0u32, "error origin selected callee"),
    ] {
        checker.check(
            unqual_call,
            0,
            Some(InlineCallee::Function(owner, bad_idx)),
            None,
            None,
            label,
        );
    }
}
