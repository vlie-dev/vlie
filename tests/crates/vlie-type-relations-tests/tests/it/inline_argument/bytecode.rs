// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Hermetic in-memory bytecode tests for [`vlie_type_relations::inline_argument`],
//! covering plain JVM `.class` stubs and classes carrying decodable
//! `@kotlin.Metadata` (`k = 1` classes and `k = 2` file facades).

use vlie_declaration_index::{
    ClassViewKey, classpath_package_members, classpath_type_id, type_decl_from,
};
use vlie_declaration_types::{InlineParamKind, MemberDeclKind};
use vlie_salsa::{DeclOrigin, TestDb, TypeId};
use vlie_test_mocks::classpath::{
    ACC_ABSTRACT, ACC_INTERFACE, ACC_PUBLIC, ACC_STATIC, AnnSpec, AnnValue, ClassFileBuilder,
    ClassSpec, MethodSpec, install_memory_classpath,
};
use vlie_type_relations::inline_argument::InlineCallee;

use super::{InlineChecker, applied_type, find_call, find_nth_call, lower_top_level_fn};

// ── Minimal `@kotlin.Metadata` protobuf wire helpers ─────────────────────────

const PARAM_CROSSINLINE: u64 = 1 << 2;
const PARAM_NOINLINE: u64 = 1 << 3;

fn pb_varint(mut v: u64, out: &mut Vec<u8>) {
    loop {
        let b = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

fn pb_varint_field(field: u32, v: u64, out: &mut Vec<u8>) {
    pb_varint(u64::from(field) << 3, out);
    pb_varint(v, out);
}

fn pb_msg_field(field: u32, msg: &[u8], out: &mut Vec<u8>) {
    pb_varint((u64::from(field) << 3) | 2, out);
    pb_varint(msg.len() as u64, out);
    out.extend_from_slice(msg);
}

struct MetadataStrings {
    entries: Vec<String>,
}

impl MetadataStrings {
    fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    fn intern(&mut self, s: &str) -> u64 {
        if let Some(idx) = self.entries.iter().position(|e| e == s) {
            return idx as u64;
        }
        let idx = self.entries.len() as u64;
        self.entries.push(s.to_owned());
        idx
    }

    fn refs(&self) -> Vec<&str> {
        self.entries.iter().map(String::as_str).collect()
    }
}

fn pb_class_type(pool: &mut MetadataStrings, class_id: &str, args: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    for arg in args {
        let mut arg_msg = Vec::new();
        pb_msg_field(2, arg, &mut arg_msg);
        pb_msg_field(2, &arg_msg, &mut out);
    }
    pb_varint_field(6, pool.intern(class_id), &mut out);
    out
}

fn pb_value_param(pool: &mut MetadataStrings, name: &str, ty: &[u8], flags: u64) -> Vec<u8> {
    let mut out = Vec::new();
    if flags != 0 {
        pb_varint_field(1, flags, &mut out);
    }
    pb_varint_field(2, pool.intern(name), &mut out);
    pb_msg_field(3, ty, &mut out);
    out
}

fn pb_jvm_method_sig(pool: &mut MetadataStrings, name: &str, desc: &str) -> Vec<u8> {
    let mut out = Vec::new();
    pb_varint_field(1, pool.intern(name), &mut out);
    pb_varint_field(2, pool.intern(desc), &mut out);
    out
}

fn pb_function(
    pool: &mut MetadataStrings,
    is_inline: bool,
    name: &str,
    receiver: Option<&[u8]>,
    params: &[Vec<u8>],
    ret: &[u8],
    jvm_desc: &str,
) -> Vec<u8> {
    // Public (3 << 1) | Final (0) | Declaration (0), plus bit 10 for `inline`.
    let flags: u64 = 6 | if is_inline { 1 << 10 } else { 0 };
    let mut out = Vec::new();
    pb_varint_field(9, flags, &mut out);
    pb_varint_field(2, pool.intern(name), &mut out);
    pb_msg_field(3, ret, &mut out);
    if let Some(recv) = receiver {
        pb_msg_field(5, recv, &mut out);
    }
    for param in params {
        pb_msg_field(6, param, &mut out);
    }
    let sig = pb_jvm_method_sig(pool, name, jvm_desc);
    pb_msg_field(100, &sig, &mut out);
    out
}

fn pb_constructor(pool: &mut MetadataStrings, params: &[Vec<u8>], jvm_desc: &str) -> Vec<u8> {
    let mut out = Vec::new();
    pb_varint_field(1, 6, &mut out);
    for param in params {
        pb_msg_field(2, param, &mut out);
    }
    let sig = pb_jvm_method_sig(pool, "<init>", jvm_desc);
    pb_msg_field(100, &sig, &mut out);
    out
}

fn pb_package(functions: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    for func in functions {
        pb_msg_field(3, func, &mut out);
    }
    out
}

fn pb_class(pool: &mut MetadataStrings, fq_name: &str, ctors: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    pb_varint_field(1, 6, &mut out);
    pb_varint_field(3, pool.intern(fq_name), &mut out);
    for ctor in ctors {
        pb_msg_field(8, ctor, &mut out);
    }
    out
}

/// Encode empty `JvmProtoBuf.StringTableTypes` + `payload` as UTF-8 mode `d1`
/// (`'\u{0000}'` marker followed by one code unit per raw byte).
fn encode_d1_utf8(payload: &[u8]) -> String {
    let mut d1 = String::with_capacity(2 + payload.len());
    d1.push('\u{0000}');
    d1.push('\u{0000}'); // length = 0 for empty StringTableTypes
    for &b in payload {
        d1.push(char::from(b));
    }
    d1
}

fn build_kotlin_metadata_class(
    internal_name: &str,
    kind: i32,
    payload: &[u8],
    pool: &MetadataStrings,
    methods: &[MethodSpec<'_>],
) -> Vec<u8> {
    let d1 = encode_d1_utf8(payload);
    let d1_arr = [d1.as_str()];
    let d2_refs = pool.refs();
    let values = [
        ("k", AnnValue::Int(kind)),
        ("mv", AnnValue::IntArray(&[2, 0, 0])),
        ("d1", AnnValue::StrArray(&d1_arr)),
        ("d2", AnnValue::StrArray(&d2_refs)),
    ];
    let anns = [AnnSpec::vis_values("Lkotlin/Metadata;", &values)];
    ClassFileBuilder::build(&ClassSpec::new(internal_name).anns(&anns).methods(methods))
}

fn build_array_class_with_metadata(internal_name: &str, elem_kotlin_id: &str) -> Vec<u8> {
    let mut pool = MetadataStrings::new();
    let int_ty = pb_class_type(&mut pool, "kotlin/Int", &[]);
    let elem_ty = pb_class_type(&mut pool, elem_kotlin_id, &[]);
    let init_fn_ty = pb_class_type(&mut pool, "kotlin/Function1", &[int_ty.clone(), elem_ty]);

    let size_p1 = pb_value_param(&mut pool, "size", &int_ty, 0);
    let ctor_1 = pb_constructor(&mut pool, &[size_p1], "(I)V");
    let size_p2 = pb_value_param(&mut pool, "size", &int_ty, 0);
    let init_p2 = pb_value_param(&mut pool, "init", &init_fn_ty, 0);
    let ctor_2 = pb_constructor(
        &mut pool,
        &[size_p2, init_p2],
        "(ILkotlin/jvm/functions/Function1;)V",
    );
    let payload = pb_class(&mut pool, internal_name, &[ctor_1, ctor_2]);
    let methods = [
        MethodSpec::new("<init>", "(I)V"),
        MethodSpec::new("<init>", "(ILkotlin/jvm/functions/Function1;)V"),
    ];
    build_kotlin_metadata_class(internal_name, 1, &payload, &pool, &methods)
}

fn build_standard_facade_with_metadata() -> Vec<u8> {
    let mut pool = MetadataStrings::new();
    let int_ty = pb_class_type(&mut pool, "kotlin/Int", &[]);
    let unit_ty = pb_class_type(&mut pool, "kotlin/Unit", &[]);
    let any_ty = pb_class_type(&mut pool, "kotlin/Any", &[]);
    let str_ty = pb_class_type(&mut pool, "kotlin/String", &[]);
    let fn0_unit = pb_class_type(
        &mut pool,
        "kotlin/Function0",
        std::slice::from_ref(&unit_ty),
    );
    let fn1_int_unit = pb_class_type(
        &mut pool,
        "kotlin/Function1",
        &[int_ty.clone(), unit_ty.clone()],
    );

    let repeat_params = [
        pb_value_param(&mut pool, "times", &int_ty, 0),
        pb_value_param(&mut pool, "action", &fn1_int_unit, 0),
    ];
    let repeat_fn = pb_function(
        &mut pool,
        true,
        "repeat",
        None,
        &repeat_params,
        &unit_ty,
        "(ILkotlin/jvm/functions/Function1;)V",
    );
    let run_kinds_params = [
        pb_value_param(&mut pool, "a", &fn0_unit, 0),
        pb_value_param(&mut pool, "b", &fn0_unit, PARAM_NOINLINE),
        pb_value_param(&mut pool, "c", &fn0_unit, PARAM_CROSSINLINE),
        pb_value_param(&mut pool, "d", &int_ty, 0),
    ];
    let run_kinds_fn = pb_function(
        &mut pool,
        true,
        "runKinds",
        None,
        &run_kinds_params,
        &unit_ty,
        "(Lkotlin/jvm/functions/Function0;Lkotlin/jvm/functions/Function0;Lkotlin/jvm/functions/Function0;I)V",
    );
    let apply_params = [pb_value_param(&mut pool, "block", &fn0_unit, 0)];
    let apply_fn = pb_function(
        &mut pool,
        true,
        "apply",
        Some(&str_ty),
        &apply_params,
        &unit_ty,
        "(Ljava/lang/String;Lkotlin/jvm/functions/Function0;)V",
    );
    let error_params = [pb_value_param(&mut pool, "message", &any_ty, 0)];
    let error_fn = pb_function(
        &mut pool,
        true,
        "error",
        None,
        &error_params,
        &unit_ty,
        "(Ljava/lang/Object;)V",
    );
    let list_of_params = [pb_value_param(&mut pool, "element", &any_ty, 0)];
    let list_of_fn = pb_function(
        &mut pool,
        false,
        "listOf",
        None,
        &list_of_params,
        &unit_ty,
        "(Ljava/lang/Object;)V",
    );

    let payload = pb_package(&[repeat_fn, run_kinds_fn, apply_fn, error_fn, list_of_fn]);
    let pub_static = ACC_PUBLIC | ACC_STATIC;
    let methods = [
        MethodSpec::new("repeat", "(ILkotlin/jvm/functions/Function1;)V").access(pub_static),
        MethodSpec::new(
            "runKinds",
            "(Lkotlin/jvm/functions/Function0;Lkotlin/jvm/functions/Function0;Lkotlin/jvm/functions/Function0;I)V",
        )
        .access(pub_static),
        MethodSpec::new("apply", "(Ljava/lang/String;Lkotlin/jvm/functions/Function0;)V")
            .access(pub_static),
        MethodSpec::new("error", "(Ljava/lang/Object;)V").access(pub_static),
        MethodSpec::new("listOf", "(Ljava/lang/Object;)V").access(pub_static),
    ];
    build_kotlin_metadata_class("kotlin/StandardKt", 2, &payload, &pool, &methods)
}

// ── Hermetic synthetic bytecode `.class` tests ───────────────────────────────

#[test]
fn synthetic_bytecode_array_constructors_and_plain_methods_classify_hermetically() {
    let mut db = TestDb::new();
    let (sf, file) = db.add_kotlin(
        "fun caller() {\n\
             Array(4) { it }\n\
             IntArray(4)\n\
             IntArray(4) { it }\n\
         }\n",
    );
    let _reader = install_memory_classpath(
        db.db_mut(),
        &[
            (
                "kotlin/Array",
                ClassFileBuilder::build(&ClassSpec::new("kotlin/Array").methods(&[
                    MethodSpec::new("<init>", "(ILkotlin/jvm/functions/Function1;)V"),
                    MethodSpec::new("<init>", "(I)V"),
                ])),
            ),
            (
                "kotlin/IntArray",
                ClassFileBuilder::build(&ClassSpec::new("kotlin/IntArray").methods(&[
                    MethodSpec::new("<init>", "(I)V"),
                    MethodSpec::new("<init>", "(ILkotlin/jvm/functions/Function1;)V"),
                ])),
            ),
            (
                "demo/PlainLib",
                ClassFileBuilder::build(&ClassSpec::new("demo/PlainLib").methods(&[
                    MethodSpec::new("<init>", "(ILkotlin/jvm/functions/Function1;)V"),
                    MethodSpec::new("run", "(Lkotlin/jvm/functions/Function0;)V"),
                ])),
            ),
        ],
    );
    db.seal_workspace();

    let db = db.db();
    let bwsm = lower_top_level_fn(db, sf, "caller");
    let checker = InlineChecker {
        db,
        file,
        bwsm: &bwsm,
    };
    let array_call = find_call(&bwsm, "Array");
    let int_array_1 = find_nth_call(&bwsm, "IntArray", 0);
    let int_array_2 = find_nth_call(&bwsm, "IntArray", 1);

    let array_tid = classpath_type_id(db, "kotlin", "Array").expect("bytecode kotlin.Array");
    assert_eq!(array_tid.origin(db), DeclOrigin::Bytecode);
    checker.check_args(
        array_call,
        Some(InlineCallee::Constructor(array_tid, 0)),
        None,
        &[InlineParamKind::NonInline, InlineParamKind::Inline],
        "bytecode kotlin.Array 2-param ctor",
    );
    checker.check(
        int_array_1,
        0,
        Some(InlineCallee::Constructor(array_tid, 1)),
        None,
        Some(InlineParamKind::NonInline),
        "bytecode kotlin.Array 1-param ctor",
    );

    let int_array_tid =
        classpath_type_id(db, "kotlin", "IntArray").expect("bytecode kotlin.IntArray");
    checker.check(
        int_array_1,
        0,
        Some(InlineCallee::Constructor(int_array_tid, 0)),
        None,
        Some(InlineParamKind::NonInline),
        "bytecode kotlin.IntArray 1-param ctor",
    );
    checker.check_args(
        int_array_2,
        Some(InlineCallee::Constructor(int_array_tid, 1)),
        None,
        &[InlineParamKind::NonInline, InlineParamKind::Inline],
        "bytecode kotlin.IntArray 2-param ctor",
    );

    let plain_lib = classpath_type_id(db, "demo", "PlainLib").expect("bytecode demo.PlainLib");
    checker.check(
        array_call,
        1,
        Some(InlineCallee::Constructor(plain_lib, 0)),
        None,
        Some(InlineParamKind::NonInline),
        "bytecode non-array constructor",
    );
    checker.check(
        array_call,
        0,
        Some(InlineCallee::Function(plain_lib, 1)),
        Some(applied_type(db, plain_lib)),
        None,
        "bytecode method without Kotlin inline metadata",
    );
}

// ── Hermetic `@kotlin.Metadata` bytecode tests (file facade + array ctors) ───

#[test]
fn kotlin_metadata_bytecode_inline_functions_and_named_array_constructors() {
    let mut db = TestDb::new();
    let (sf, file) = db.add_kotlin(
        "fun caller(s: String) {\n\
             repeat(3) { }\n\
             repeat(action = { }, times = 3)\n\
             runKinds({ }, { }, { }, 1)\n\
             runKinds(c = { }, b = { }, d = 1, a = { })\n\
             s.apply { }\n\
             error(\"boom\")\n\
             listOf(1)\n\
             Array(3) { it }\n\
             Array(init = { it }, size = 3)\n\
             IntArray(size = 4, init = { it })\n\
             IntArray(init = { it }, size = 4)\n\
             IntArray(4)\n\
         }\n",
    );
    let iface = ACC_PUBLIC | ACC_INTERFACE | ACC_ABSTRACT;
    let _reader = install_memory_classpath(
        db.db_mut(),
        &[
            (
                "java/lang/Object",
                ClassFileBuilder::build(&ClassSpec::new("java/lang/Object").no_super()),
            ),
            (
                "java/lang/String",
                ClassFileBuilder::build(&ClassSpec::new("java/lang/String")),
            ),
            (
                "kotlin/jvm/functions/Function0",
                ClassFileBuilder::build(
                    &ClassSpec::new("kotlin/jvm/functions/Function0").access(iface),
                ),
            ),
            (
                "kotlin/jvm/functions/Function1",
                ClassFileBuilder::build(
                    &ClassSpec::new("kotlin/jvm/functions/Function1").access(iface),
                ),
            ),
            ("kotlin/StandardKt", build_standard_facade_with_metadata()),
            (
                "kotlin/Array",
                build_array_class_with_metadata("kotlin/Array", "kotlin/Any"),
            ),
            (
                "kotlin/IntArray",
                build_array_class_with_metadata("kotlin/IntArray", "kotlin/Int"),
            ),
        ],
    );
    db.seal_workspace();

    let db = db.db();
    let view = ClassViewKey::of_file(db, file);
    let bwsm = lower_top_level_fn(db, sf, "caller");
    let checker = InlineChecker {
        db,
        file,
        bwsm: &bwsm,
    };

    let find_facade_fn = |pkg: &str, name: &str, expected_params: &[&str]| -> (TypeId<'_>, u32) {
        classpath_package_members(db, view, pkg, name)
            .find(|&(owner, idx)| {
                type_decl_from(db, file, owner)
                    .member_kotlin_value_params(db, idx)
                    .is_some_and(|params| {
                        params.len() == expected_params.len()
                            && params
                                .iter()
                                .zip(expected_params)
                                .all(|(p, want)| p.name.as_str() == *want)
                    })
            })
            .unwrap_or_else(|| {
                panic!("expected bytecode facade `{pkg}.{name}` with params {expected_params:?}")
            })
    };

    // `kotlin.repeat(times: Int, action: (Int) -> Unit)` — positional & named args.
    let (repeat_owner, repeat_idx) = find_facade_fn("kotlin", "repeat", &["times", "action"]);
    assert_eq!(repeat_owner.origin(db), DeclOrigin::Bytecode);
    let facade_decl = type_decl_from(db, file, repeat_owner);
    assert_eq!(
        facade_decl.member_inline_param_kind(db, repeat_idx, 0),
        Some(InlineParamKind::NonInline)
    );
    assert_eq!(
        facade_decl.member_inline_param_kind(db, repeat_idx, 1),
        Some(InlineParamKind::Inline)
    );
    checker.check_args(
        find_nth_call(&bwsm, "repeat", 0),
        Some(InlineCallee::Function(repeat_owner, repeat_idx)),
        None,
        &[InlineParamKind::NonInline, InlineParamKind::Inline],
        "bytecode repeat(3) {}",
    );
    checker.check_args(
        find_nth_call(&bwsm, "repeat", 1),
        Some(InlineCallee::Function(repeat_owner, repeat_idx)),
        None,
        &[InlineParamKind::Inline, InlineParamKind::NonInline],
        "bytecode repeat(action = {}, times = 3)",
    );

    // `kotlin.runKinds(a, noinline b, crossinline c, d)` — all four InlineParamKind values
    // verified directly on bytecode metadata and via positional + reordered named arguments.
    let (kinds_owner, kinds_idx) = find_facade_fn("kotlin", "runKinds", &["a", "b", "c", "d"]);
    let kinds_decl = type_decl_from(db, file, kinds_owner);
    assert_eq!(
        kinds_decl.member_inline_param_kind(db, kinds_idx, 0),
        Some(InlineParamKind::Inline)
    );
    assert_eq!(
        kinds_decl.member_inline_param_kind(db, kinds_idx, 1),
        Some(InlineParamKind::Noinline)
    );
    assert_eq!(
        kinds_decl.member_inline_param_kind(db, kinds_idx, 2),
        Some(InlineParamKind::Crossinline)
    );
    assert_eq!(
        kinds_decl.member_inline_param_kind(db, kinds_idx, 3),
        Some(InlineParamKind::NonInline)
    );
    checker.check_args(
        find_nth_call(&bwsm, "runKinds", 0),
        Some(InlineCallee::Function(kinds_owner, kinds_idx)),
        None,
        &[
            InlineParamKind::Inline,
            InlineParamKind::Noinline,
            InlineParamKind::Crossinline,
            InlineParamKind::NonInline,
        ],
        "bytecode runKinds positional",
    );
    checker.check_args(
        find_nth_call(&bwsm, "runKinds", 1),
        Some(InlineCallee::Function(kinds_owner, kinds_idx)),
        None,
        &[
            InlineParamKind::Crossinline,
            InlineParamKind::Noinline,
            InlineParamKind::NonInline,
            InlineParamKind::Inline,
        ],
        "bytecode runKinds(c = {}, b = {}, d = 1, a = {})",
    );

    // Extension inline (`apply`), non-functional inline (`error`), and non-inline (`listOf`).
    for &(name, params, expected) in &[
        ("apply", &["block"][..], InlineParamKind::Inline),
        ("error", &["message"], InlineParamKind::NonInline),
        ("listOf", &["element"], InlineParamKind::NonInline),
    ] {
        let (owner, idx) = find_facade_fn("kotlin", name, params);
        checker.check(
            find_call(&bwsm, name),
            0,
            Some(InlineCallee::Function(owner, idx)),
            None,
            Some(expected),
            &format!("bytecode kotlin.{name}"),
        );
    }

    // Bytecode `kotlin.Array` and `kotlin.IntArray` constructors with named parameter metadata.
    let find_ctor_by_arity = |name: &str, expected_params: &[&str]| -> (TypeId<'_>, u32) {
        let tid = classpath_type_id(db, "kotlin", name)
            .unwrap_or_else(|| panic!("expected bytecode kotlin.{name}"));
        let decl = type_decl_from(db, file, tid);
        let idx = decl
            .members(db)
            .iter()
            .find(|m| {
                matches!(m.kind, MemberDeclKind::Constructor { .. })
                    && decl
                        .member_kotlin_value_params(db, m.member_index)
                        .is_some_and(|params| {
                            params.len() == expected_params.len()
                                && params
                                    .iter()
                                    .zip(expected_params)
                                    .all(|(p, want)| p.name.as_str() == *want)
                        })
            })
            .unwrap_or_else(|| {
                panic!("expected bytecode kotlin.{name} ctor with params {expected_params:?}")
            })
            .member_index;
        (tid, idx)
    };

    let (array_tid, array_ctor_2) = find_ctor_by_arity("Array", &["size", "init"]);
    checker.check_args(
        find_nth_call(&bwsm, "Array", 0),
        Some(InlineCallee::Constructor(array_tid, array_ctor_2)),
        None,
        &[InlineParamKind::NonInline, InlineParamKind::Inline],
        "bytecode Array(3) { it }",
    );
    checker.check_args(
        find_nth_call(&bwsm, "Array", 1),
        Some(InlineCallee::Constructor(array_tid, array_ctor_2)),
        None,
        &[InlineParamKind::Inline, InlineParamKind::NonInline],
        "bytecode Array(init = { it }, size = 3)",
    );

    let (int_array_tid, int_ctor_2) = find_ctor_by_arity("IntArray", &["size", "init"]);
    let (_, int_ctor_1) = find_ctor_by_arity("IntArray", &["size"]);
    checker.check_args(
        find_nth_call(&bwsm, "IntArray", 0),
        Some(InlineCallee::Constructor(int_array_tid, int_ctor_2)),
        None,
        &[InlineParamKind::NonInline, InlineParamKind::Inline],
        "bytecode IntArray(size = 4, init = { it })",
    );
    checker.check_args(
        find_nth_call(&bwsm, "IntArray", 1),
        Some(InlineCallee::Constructor(int_array_tid, int_ctor_2)),
        None,
        &[InlineParamKind::Inline, InlineParamKind::NonInline],
        "bytecode IntArray(init = { it }, size = 4)",
    );
    checker.check(
        find_nth_call(&bwsm, "IntArray", 2),
        0,
        Some(InlineCallee::Constructor(int_array_tid, int_ctor_1)),
        None,
        Some(InlineParamKind::NonInline),
        "bytecode IntArray(4) 1-param ctor",
    );
}
