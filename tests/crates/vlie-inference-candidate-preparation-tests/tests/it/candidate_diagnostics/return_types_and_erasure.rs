// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `erased_member_return` and `resolve_call_return_type` across concrete,
//! primitive, void, generic class/method, raw, inherited, extension, local, captured,
//! top-level Kotlin function, and error/non-callable resolutions.

use vlie_hir_queries::{FunctionLoc, ItemLoc};
use vlie_inference_candidate_preparation::candidate_diagnostics::{
    erased_member_return, resolve_call_return_type,
};
use vlie_item_tree::{Name, PackageName};
use vlie_name_resolution::ResolvedName;
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type, TypeArg, TypeKind};

use super::{java_class_ty, java_db, java_generic_ty, kotlin_db, member_name};
use crate::common;

#[test]
fn erased_member_return_preserves_concrete_primitive_and_void_returns() {
    let (db, sf) = java_db(
        "package p;\n\
         class Sample {\n\
             String text() { return \"\"; }\n\
             int count() { return 0; }\n\
             boolean flag() { return false; }\n\
             void nothing() {}\n\
             void caller() {}\n\
         }\n",
    );
    let sample = common::resolve_class(db.db(), "p", "Sample");
    let caller_idx = common::member_index_named(db.db(), sample, "caller");
    let ctx = common::context_for(db.db(), sf, 0, caller_idx);

    let text_idx = common::member_index_named(db.db(), sample, "text");
    let count_idx = common::member_index_named(db.db(), sample, "count");
    let flag_idx = common::member_index_named(db.db(), sample, "flag");
    let void_idx = common::member_index_named(db.db(), sample, "nothing");

    assert_eq!(
        erased_member_return(&ctx, sample, text_idx),
        Some(java_class_ty(db.db(), "java.lang", "String"))
    );
    assert_eq!(
        erased_member_return(&ctx, sample, count_idx),
        Some(common::prim_ty(db.db(), PrimitiveType::Int))
    );
    assert_eq!(
        erased_member_return(&ctx, sample, flag_idx),
        Some(common::prim_ty(db.db(), PrimitiveType::Boolean))
    );
    let void_ret = erased_member_return(&ctx, sample, void_idx).expect("expected void return");
    assert!(matches!(void_ret.kind(db.db()), TypeKind::Unit));
}

#[test]
fn erased_member_return_erases_class_and_method_type_parameters_and_arrays() {
    let (db, sf) = java_db(
        "package p;\n\
         import java.util.List;\n\
         import java.util.Map;\n\
         class Box<T, C extends CharSequence, M extends CharSequence & Comparable<String>> {\n\
             T unbounded() { return null; }\n\
             C bounded() { return null; }\n\
             M multiBounded() { return null; }\n\
             T[] arrayUnbounded() { return null; }\n\
             C[] arrayBounded() { return null; }\n\
             List<T> genericList() { return null; }\n\
             Map<String, List<C>> nestedMap() { return null; }\n\
             <U extends Number> U methodBounded() { return null; }\n\
             <U> U methodUnbounded() { return null; }\n\
             void caller() {}\n\
         }\n",
    );
    let box_tid = common::resolve_class(db.db(), "p", "Box");
    let caller_idx = common::member_index_named(db.db(), box_tid, "caller");
    let ctx = common::context_for(db.db(), sf, 0, caller_idx);

    let obj = java_class_ty(db.db(), "java.lang", "Object");
    let cs = java_class_ty(db.db(), "java.lang", "CharSequence");
    let num = java_class_ty(db.db(), "java.lang", "Number");
    let raw_list = java_class_ty(db.db(), "java.util", "List");
    let raw_map = java_class_ty(db.db(), "java.util", "Map");

    let check = |name: &str, expected: Type<'_>| {
        let idx = common::member_index_named(db.db(), box_tid, name);
        let got = erased_member_return(&ctx, box_tid, idx).expect("expected return type");
        assert_eq!(
            got.with_nullability_stripped(db.db()),
            expected.with_nullability_stripped(db.db()),
            "mismatch for `{name}`"
        );
    };

    check("unbounded", obj);
    check("bounded", cs);
    check("multiBounded", cs);
    check("arrayUnbounded", common::array_ty(db.db(), obj));
    check("arrayBounded", common::array_ty(db.db(), cs));
    check("genericList", raw_list);
    check("nestedMap", raw_map);
    check("methodBounded", num);
    check("methodUnbounded", obj);
}

#[test]
fn erased_member_return_returns_none_for_field_out_of_bounds_and_unresolved_return() {
    let (db, sf) = java_db(
        "package p;\n\
         class Sample {\n\
             String field;\n\
             UnknownType broken() { return null; }\n\
             void caller() {}\n\
         }\n",
    );
    let sample = common::resolve_class(db.db(), "p", "Sample");
    let caller_idx = common::member_index_named(db.db(), sample, "caller");
    let ctx = common::context_for(db.db(), sf, 0, caller_idx);

    let field_idx = common::member_index_named(db.db(), sample, "field");
    let broken_idx = common::member_index_named(db.db(), sample, "broken");

    assert!(erased_member_return(&ctx, sample, field_idx).is_none());
    assert!(erased_member_return(&ctx, sample, broken_idx).is_none());
    assert!(erased_member_return(&ctx, sample, 999).is_none());
}

#[test]
fn resolve_call_return_type_handles_member_without_and_with_generic_receiver() {
    let (db, sf) = java_db(
        "package p;\n\
         class Box<T> {\n\
             T value() { return null; }\n\
             int size() { return 0; }\n\
             void caller() {}\n\
         }\n\
         class StringBox extends Box<String> {}\n",
    );
    let box_tid = common::resolve_class(db.db(), "p", "Box");
    let str_box = common::resolve_class(db.db(), "p", "StringBox");
    let caller_idx = common::member_index_named(db.db(), box_tid, "caller");
    let ctx = common::context_for(db.db(), sf, 0, caller_idx);

    let value_idx = common::member_index_named(db.db(), box_tid, "value");
    let size_idx = common::member_index_named(db.db(), box_tid, "size");
    let value_member = member_name(box_tid, value_idx);
    let size_member = member_name(box_tid, size_idx);

    // Without receiver: declared return type (TypeParam for value, int for size).
    let raw_val = resolve_call_return_type(&ctx, &value_member, None);
    assert!(matches!(
        raw_val,
        InferTy::Resolved(t) if matches!(t.kind(db.db()), TypeKind::TypeParam { owner, index: 0 } if *owner == box_tid)
    ));
    assert_eq!(
        resolve_call_return_type(&ctx, &size_member, None),
        InferTy::Resolved(common::prim_ty(db.db(), PrimitiveType::Int))
    );

    // Direct-owner non-wildcard receivers (`Box<String>`, `Box<Integer>`) preserve `Box`'s
    // `TypeParam` placeholder for later receiver substitution; wildcard `Box<?>` captures.
    let str_ty = java_class_ty(db.db(), "java.lang", "String");
    let box_str = java_generic_ty(db.db(), "p", "Box", &[TypeArg::Invariant(str_ty)]);
    assert!(matches!(
        resolve_call_return_type(&ctx, &value_member, Some(box_str)),
        InferTy::Resolved(t) if matches!(t.kind(db.db()), TypeKind::TypeParam { owner, index: 0 } if *owner == box_tid)
    ));

    let box_star = java_generic_ty(db.db(), "p", "Box", &[TypeArg::Star]);
    assert!(matches!(
        resolve_call_return_type(&ctx, &value_member, Some(box_star)),
        InferTy::Resolved(t) if !matches!(t.kind(db.db()), TypeKind::TypeParam { owner, .. } if *owner == box_tid)
    ));

    // With subtype receiver StringBox (extends Box<String>) -> substitutes `T` to `String`.
    let str_box_ty = common::applied_ty(db.db(), str_box, &[], Nullability::Unknown);
    match resolve_call_return_type(&ctx, &value_member, Some(str_box_ty)) {
        InferTy::Resolved(t) => assert_eq!(
            t.with_nullability_stripped(db.db()),
            str_ty.with_nullability_stripped(db.db())
        ),
        other => panic!("expected resolved String for StringBox, got {other:?}"),
    }

    // With raw receiver Box (direct owner, no wildcards): keeps `Box`'s `TypeParam` placeholder.
    let raw_box = common::applied_ty(db.db(), box_tid, &[], Nullability::Unknown);
    assert!(matches!(
        resolve_call_return_type(&ctx, &value_member, Some(raw_box)),
        InferTy::Resolved(t) if matches!(t.kind(db.db()), TypeKind::TypeParam { owner, index: 0 } if *owner == box_tid)
    ));
}

#[test]
fn resolve_call_return_type_handles_local_bindings_and_missing_local_fallback() {
    let (db, sf) = java_db(
        "package p;\n\
         class Host {\n\
             void caller(int a, String b) {}\n\
         }\n",
    );
    let host = common::resolve_class(db.db(), "p", "Host");
    let caller_idx = common::member_index_named(db.db(), host, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);

    let bindings: Vec<_> = ctx.bwsm.body.bindings.iter().map(|(id, _)| id).collect();
    assert_eq!(bindings.len(), 2);

    let str_ty = java_class_ty(db.db(), "java.lang", "String");
    ctx.binding_types
        .insert(bindings[0], InferTy::Resolved(str_ty));

    assert_eq!(
        resolve_call_return_type(&ctx, &ResolvedName::Local(bindings[0]), None),
        InferTy::Resolved(str_ty)
    );
    // Unbound local falls back to error_ty.
    assert_eq!(
        resolve_call_return_type(&ctx, &ResolvedName::Local(bindings[1]), None),
        ctx.error_ty()
    );

    // Inference variable stored on local is returned intact.
    let var = ctx.table.fresh_var();
    ctx.binding_types.insert(bindings[1], var.clone());
    assert_eq!(
        resolve_call_return_type(&ctx, &ResolvedName::Local(bindings[1]), None),
        var
    );
}

#[test]
fn resolve_call_return_type_handles_captured_and_non_callable_resolutions() {
    let (db, sf) = java_db(
        "package p;\n\
         class Host {\n\
             void outer(String s) {}\n\
             void caller() {}\n\
         }\n",
    );
    let host = common::resolve_class(db.db(), "p", "Host");
    let outer_idx = common::member_index_named(db.db(), host, "outer");
    let caller_idx = common::member_index_named(db.db(), host, "caller");
    let outer_loc = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        ItemLoc::top_level(0),
        outer_idx,
    );
    let outer_ctx = common::context_for(db.db(), sf, 0, outer_idx);
    let outer_binding = outer_ctx
        .bwsm
        .body
        .bindings
        .iter()
        .next()
        .expect("expected parameter binding")
        .0;
    let ctx = common::context_for(db.db(), sf, 0, caller_idx);

    // Captured local without prior inference result safely returns error_ty (or resolved if available).
    let captured_res = resolve_call_return_type(
        &ctx,
        &ResolvedName::Captured {
            owner: outer_loc,
            binding: outer_binding,
        },
        None,
    );
    assert!(matches!(captured_res, InferTy::Resolved(_)));

    // Type, Package, and Error variants always yield error_ty.
    assert_eq!(
        resolve_call_return_type(&ctx, &ResolvedName::Type(host), None),
        ctx.error_ty()
    );
    assert_eq!(
        resolve_call_return_type(
            &ctx,
            &ResolvedName::Package(PackageName(Box::new([Name::new("p")]))),
            None,
        ),
        ctx.error_ty()
    );
    assert_eq!(
        resolve_call_return_type(&ctx, &ResolvedName::Error, None),
        ctx.error_ty()
    );
}

#[test]
fn resolve_call_return_type_handles_kotlin_top_level_fn_and_member_extension() {
    let (db, sf) = kotlin_db(
        "package k\n\
         fun makeText(): String = \"hi\"\n\
         fun makeCount(): Int = 7\n\
         fun doNothing() {}\n\
         class Scope<T> {\n\
             fun String.describe(): T = throw Exception()\n\
             fun caller() {}\n\
         }\n",
    );
    let scope = common::resolve_class(db.db(), "k", "Scope");
    let caller_idx = common::member_index_named(db.db(), scope, "caller");
    let ctx = common::context_for(db.db(), sf, 3, caller_idx);
    let file_id = sf.file_id(db.db());

    let kt_str = common::applied_ty(
        db.db(),
        common::resolve_class(db.db(), "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let kt_int = ctx.value_type(PrimitiveType::Int);
    let kt_unit = ctx.unit_type();

    assert_eq!(
        resolve_call_return_type(
            &ctx,
            &ResolvedName::TopLevelFn {
                file: file_id,
                item_index: 0,
            },
            None,
        ),
        InferTy::Resolved(kt_str)
    );
    assert_eq!(
        resolve_call_return_type(
            &ctx,
            &ResolvedName::TopLevelFn {
                file: file_id,
                item_index: 1,
            },
            None,
        ),
        InferTy::Resolved(kt_int)
    );
    let unit_ret = resolve_call_return_type(
        &ctx,
        &ResolvedName::TopLevelFn {
            file: file_id,
            item_index: 2,
        },
        None,
    );
    assert_eq!(unit_ret, InferTy::Resolved(kt_unit));
    // Out-of-bounds top-level item index falls back to error_ty.
    assert_eq!(
        resolve_call_return_type(
            &ctx,
            &ResolvedName::TopLevelFn {
                file: file_id,
                item_index: 99,
            },
            None,
        ),
        ctx.error_ty()
    );

    // Member extension resolved with and without a parameterized dispatch receiver.
    let desc_idx = common::member_index_named(db.db(), scope, "describe");
    let ext_name = ResolvedName::Extension {
        receiver: scope,
        member_index: desc_idx,
    };
    let scope_int = common::applied_ty(
        db.db(),
        scope,
        &[TypeArg::Invariant(kt_int)],
        Nullability::NotNull,
    );
    // Direct-owner non-wildcard receiver `Scope<Int>` preserves `Scope`'s `TypeParam`.
    assert!(matches!(
        resolve_call_return_type(&ctx, &ext_name, Some(scope_int)),
        InferTy::Resolved(t) if matches!(t.kind(db.db()), TypeKind::TypeParam { owner, index: 0 } if *owner == scope)
    ));
    let declared_ext = resolve_call_return_type(&ctx, &ext_name, None);
    assert!(matches!(
        declared_ext,
        InferTy::Resolved(t) if matches!(t.kind(db.db()), TypeKind::TypeParam { owner, index: 0 } if *owner == scope)
    ));
}
