// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for [`has_static_property`], [`receiver_function_value_type`],
//! and [`record_value_callee`].

use std::sync::Arc;

use rustc_hash::FxHashMap;
use vlie_hir_queries::{Expr, InnerClass};
use vlie_inference_candidate_mapping::receiver_call_candidates::{
    has_static_property, receiver_function_value_type, record_value_callee,
};
use vlie_inference_context::context::LivePclaFrame;
use vlie_inference_flow_facts::{NarrowTarget, Narrowing};
use vlie_item_tree::{Name, PackageName};
use vlie_name_resolution::ResolvedName;
use vlie_type_model::{InferTy, InferenceVarId, Nullability, PrimitiveType, Type};

use super::{find_binding, java_db_multi, kotlin_db, kt_ty, top_level_fn_context};
use crate::common::{
    applied_ty, array_ty, context_for, find_all_exprs_sorted, find_expr, fn_ty, member_index_named,
    prim_ty, resolve_class,
};

#[test]
fn has_static_property_recognizes_java_enums_static_fields_inherited_constants_and_rejects_instance()
 {
    let (db, files) = java_db_multi(&["package p;\n\
         enum Color { RED, GREEN }\n\
         interface Constants { int LIMIT = 42; }\n\
         class Base { public static final String BASE_CONST = \"b\"; }\n\
         class Holder extends Base implements Constants {\n\
             public static int STATIC_VAL = 1;\n\
             public int instanceVal = 2;\n\
             void m() {}\n\
         }"]);
    let holder_tid = resolve_class(db.db(), "p", "Holder");
    let m_idx = member_index_named(db.db(), holder_tid, "m");
    let ctx = context_for(db.db(), files[0], 3, m_idx);
    let color_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "p", "Color"),
        &[],
        Nullability::NotNull,
    );
    let holder_ty = applied_ty(db.db(), holder_tid, &[], Nullability::NotNull);

    // Enum constants.
    assert!(has_static_property(&ctx, color_ty, "RED"));
    assert!(has_static_property(&ctx, color_ty, "GREEN"));
    assert!(!has_static_property(&ctx, color_ty, "BLUE"));

    // Own static field vs instance field.
    assert!(has_static_property(&ctx, holder_ty, "STATIC_VAL"));
    assert!(!has_static_property(&ctx, holder_ty, "instanceVal"));

    // Inherited static field from superclass and constant from interface.
    assert!(has_static_property(&ctx, holder_ty, "BASE_CONST"));
    assert!(has_static_property(&ctx, holder_ty, "LIMIT"));
    assert!(!has_static_property(&ctx, holder_ty, "NON_EXISTENT"));

    // Non-class types always return false.
    assert!(!has_static_property(
        &ctx,
        prim_ty(db.db(), PrimitiveType::Int),
        "MAX_VALUE"
    ));
    assert!(!has_static_property(
        &ctx,
        array_ty(db.db(), holder_ty),
        "length"
    ));
    assert!(!has_static_property(
        &ctx,
        Type::new_error(db.db()),
        "anything"
    ));
}

#[test]
fn has_static_property_recognizes_kotlin_enum_entries_and_rejects_instance_properties() {
    let (db, sf) = kotlin_db(
        "package p\n\
         enum class Dir { NORTH, SOUTH }\n\
         class Box { val item: Int = 1 }\n\
         fun caller() {}\n",
    );
    let ctx = top_level_fn_context(db.db(), sf, 2);
    let dir_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "p", "Dir"),
        &[],
        Nullability::NotNull,
    );
    let box_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "p", "Box"),
        &[],
        Nullability::NotNull,
    );

    assert!(has_static_property(&ctx, dir_ty, "NORTH"));
    assert!(has_static_property(&ctx, dir_ty, "SOUTH"));
    assert!(!has_static_property(&ctx, dir_ty, "WEST"));
    assert!(!has_static_property(&ctx, box_ty, "item"));
}

#[test]
fn receiver_function_value_type_checks_locals_narrowing_members_captured_and_non_values() {
    let (db, sf) = kotlin_db(
        "package p\n\
         class Host {\n\
             val memberRecvFn: String.(Int) -> Boolean = { true }\n\
             val memberPlainFn: (String) -> Boolean = { true }\n\
             fun test(\n\
                 localRecv: String.(Int) -> Boolean,\n\
                 localPlain: (String) -> Boolean,\n\
                 localStr: String,\n\
                 localAny: Any,\n\
                 localUnbound: Any\n\
             ) {\n\
                 localRecv(\"a\", 1)\n\
             }\n\
         }\n\
         fun helper() {}\n",
    );
    let host_tid = resolve_class(db.db(), "p", "Host");
    let test_idx = member_index_named(db.db(), host_tid, "test");
    let mut ctx = context_for(db.db(), sf, 0, test_idx);
    let str_ty = kt_ty(db.db(), "String", Nullability::NotNull);
    let int_ty = kt_ty(db.db(), "Int", Nullability::NotNull);
    let bool_ty = kt_ty(db.db(), "Boolean", Nullability::NotNull);
    let any_ty = kt_ty(db.db(), "Any", Nullability::NotNull);

    let recv_fn = fn_ty(db.db(), Some(str_ty), &[int_ty], bool_ty, false);
    let plain_fn = fn_ty(db.db(), None, &[str_ty], bool_ty, false);
    let call_expr = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));

    let b_recv = find_binding(&ctx, "localRecv");
    let b_plain = find_binding(&ctx, "localPlain");
    let b_str = find_binding(&ctx, "localStr");
    let b_any = find_binding(&ctx, "localAny");
    let b_unbound = find_binding(&ctx, "localUnbound");

    ctx.binding_types.insert(b_recv, InferTy::Resolved(recv_fn));
    ctx.binding_types
        .insert(b_plain, InferTy::Resolved(plain_fn));
    ctx.binding_types.insert(b_str, InferTy::Resolved(str_ty));
    ctx.binding_types.insert(b_any, InferTy::Resolved(any_ty));

    // 1. Local bindings: receiver function -> Some, plain function / non-function / unbound -> None.
    assert_eq!(
        receiver_function_value_type(&ctx, call_expr, &ResolvedName::Local(b_recv)),
        Some(recv_fn)
    );
    assert_eq!(
        receiver_function_value_type(&ctx, call_expr, &ResolvedName::Local(b_plain)),
        None
    );
    assert_eq!(
        receiver_function_value_type(&ctx, call_expr, &ResolvedName::Local(b_str)),
        None
    );
    assert_eq!(
        receiver_function_value_type(&ctx, call_expr, &ResolvedName::Local(b_unbound)),
        None
    );

    // Non-resolved InferTy variants (`Var`, `IntLiteral`) return None.
    ctx.binding_types
        .insert(b_unbound, InferTy::Var(InferenceVarId::new(0)));
    assert_eq!(
        receiver_function_value_type(&ctx, call_expr, &ResolvedName::Local(b_unbound)),
        None
    );
    ctx.binding_types.insert(b_unbound, InferTy::IntLiteral);
    assert_eq!(
        receiver_function_value_type(&ctx, call_expr, &ResolvedName::Local(b_unbound)),
        None
    );

    // 2. Smart-cast narrowing of `localAny` from `Any` to `String.(Int) -> Boolean`.
    assert_eq!(
        receiver_function_value_type(&ctx, call_expr, &ResolvedName::Local(b_any)),
        None
    );
    ctx.refinements
        .narrow_target(&NarrowTarget::Local(b_any), Narrowing::IsType(recv_fn));
    assert_eq!(
        receiver_function_value_type(&ctx, call_expr, &ResolvedName::Local(b_any)),
        Some(recv_fn)
    );

    // 3. Member properties: receiver function property -> Some, plain function property -> None.
    let recv_prop_idx = member_index_named(db.db(), host_tid, "memberRecvFn");
    let plain_prop_idx = member_index_named(db.db(), host_tid, "memberPlainFn");
    assert_eq!(
        receiver_function_value_type(
            &ctx,
            call_expr,
            &ResolvedName::Member {
                owner: host_tid,
                member_index: recv_prop_idx,
            }
        ),
        Some(recv_fn)
    );
    assert_eq!(
        receiver_function_value_type(
            &ctx,
            call_expr,
            &ResolvedName::Member {
                owner: host_tid,
                member_index: plain_prop_idx,
            }
        ),
        None
    );

    // 4. Captured locals via `live_pcla_ancestors`: receiver fn -> Some, narrowed Any -> Some, plain -> None.
    let mut cap_bindings = FxHashMap::default();
    cap_bindings.insert(b_recv, recv_fn);
    cap_bindings.insert(b_plain, plain_fn);
    cap_bindings.insert(b_any, any_ty);
    ctx.live_pcla_ancestors.insert(
        ctx.func,
        Arc::new(LivePclaFrame {
            bindings: cap_bindings,
            receivers: FxHashMap::default(),
            class: InnerClass::Local(0),
            facts: Box::new([]),
            aliases: Box::new([]),
            implicit_params: None,
        }),
    );
    assert_eq!(
        receiver_function_value_type(
            &ctx,
            call_expr,
            &ResolvedName::Captured {
                owner: ctx.func,
                binding: b_recv,
            }
        ),
        Some(recv_fn)
    );
    assert_eq!(
        receiver_function_value_type(
            &ctx,
            call_expr,
            &ResolvedName::Captured {
                owner: ctx.func,
                binding: b_plain,
            }
        ),
        None
    );
    ctx.refinements.narrow_target(
        &NarrowTarget::Captured {
            owner: ctx.func,
            binding: b_any,
        },
        Narrowing::IsType(recv_fn),
    );
    assert_eq!(
        receiver_function_value_type(
            &ctx,
            call_expr,
            &ResolvedName::Captured {
                owner: ctx.func,
                binding: b_any,
            }
        ),
        Some(recv_fn)
    );

    // 5. Non-value ResolvedName variants return None.
    for non_value in [
        ResolvedName::Error,
        ResolvedName::TopLevelFn {
            file: sf.file_id(db.db()),
            item_index: 1,
        },
        ResolvedName::Type(host_tid),
        ResolvedName::Package(PackageName(Box::new([Name::new("p")]))),
        ResolvedName::ScriptProperty {
            file: sf.file_id(db.db()),
            item_index: 0,
        },
    ] {
        assert_eq!(
            receiver_function_value_type(&ctx, call_expr, &non_value),
            None
        );
    }
}

#[test]
fn record_value_callee_handles_java_non_local_local_captured_smart_cast_and_overwrite() {
    // Part A: In Java context, `record_value_callee` removes any existing entry and never inserts.
    {
        let (db, files) =
            java_db_multi(&["package p; class C { void m(Runnable r) { r.run(); } }"]);
        let mut ctx = context_for(db.db(), files[0], 0, 0);
        let call = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));
        let binding = find_binding(&ctx, "r");
        ctx.value_callees.insert(call, (ctx.func, binding));
        record_value_callee(&mut ctx, call, &ResolvedName::Local(binding));
        assert!(!ctx.value_callees.contains_key(&call));
    }

    // Part B: Kotlin context covering Local, Captured, smart-cast noting, lowering facts, and clearing.
    let (db, sf) = kotlin_db(
        "package p\n\
         fun test(fnVal: () -> Unit, anyVal: Any, varVal: Any) {\n\
             fnVal()\n\
             anyVal()\n\
             varVal()\n\
         }\n",
    );
    let mut ctx = top_level_fn_context(db.db(), sf, 0);
    ctx.record_lowering_facts = true;

    let any_ty = kt_ty(db.db(), "Any", Nullability::NotNull);
    let unit_ty = kt_ty(db.db(), "Unit", Nullability::NotNull);
    let fn0 = fn_ty(db.db(), None, &[], unit_ty, false);

    let b_fn = find_binding(&ctx, "fnVal");
    let b_any = find_binding(&ctx, "anyVal");
    let b_var = find_binding(&ctx, "varVal");
    ctx.binding_types.insert(b_fn, InferTy::Resolved(fn0));
    ctx.binding_types.insert(b_any, InferTy::Resolved(any_ty));
    ctx.binding_types
        .insert(b_var, InferTy::Var(InferenceVarId::new(0)));

    let calls = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Call { .. }));
    assert_eq!(calls.len(), 3);

    // 1. Un-narrowed local function value: recorded in `value_callees`, NOT in `smart_casts`.
    record_value_callee(&mut ctx, calls[0], &ResolvedName::Local(b_fn));
    assert_eq!(ctx.value_callees.get(&calls[0]), Some(&(ctx.func, b_fn)));
    assert!(!ctx.smart_casts.contains(&calls[0]));
    assert!(!ctx.smart_cast_declared_types.contains_key(&calls[0]));

    // 2. Smart-cast local `anyVal` narrowed from `Any` to `() -> Unit`:
    // recorded in `value_callees`, `smart_casts`, and `smart_cast_declared_types`.
    ctx.refinements
        .narrow_target(&NarrowTarget::Local(b_any), Narrowing::IsType(fn0));
    record_value_callee(&mut ctx, calls[1], &ResolvedName::Local(b_any));
    assert_eq!(ctx.value_callees.get(&calls[1]), Some(&(ctx.func, b_any)));
    assert!(ctx.smart_casts.contains(&calls[1]));
    assert_eq!(
        ctx.smart_cast_declared_types.get(&calls[1]),
        Some(&(any_ty, fn0))
    );

    // 3. Re-recording `calls[1]` with un-narrowed `b_fn` updates `value_callees` and clears `smart_casts`.
    record_value_callee(&mut ctx, calls[1], &ResolvedName::Local(b_fn));
    assert_eq!(ctx.value_callees.get(&calls[1]), Some(&(ctx.func, b_fn)));
    assert!(!ctx.smart_casts.contains(&calls[1]));
    assert!(!ctx.smart_cast_declared_types.contains_key(&calls[1]));

    // 4. Local with unresolved `InferTy::Var`: still recorded in `value_callees`, no smart cast.
    record_value_callee(&mut ctx, calls[2], &ResolvedName::Local(b_var));
    assert_eq!(ctx.value_callees.get(&calls[2]), Some(&(ctx.func, b_var)));
    assert!(!ctx.smart_casts.contains(&calls[2]));

    // 5. Re-recording with non-local/non-captured callee removes prior `value_callees` entry.
    record_value_callee(
        &mut ctx,
        calls[2],
        &ResolvedName::TopLevelFn {
            file: sf.file_id(db.db()),
            item_index: 0,
        },
    );
    assert!(!ctx.value_callees.contains_key(&calls[2]));

    // 6. Captured local with smart cast records `(owner, binding)` and notes smart cast.
    let mut cap_bindings = FxHashMap::default();
    cap_bindings.insert(b_any, any_ty);
    ctx.live_pcla_ancestors.insert(
        ctx.func,
        Arc::new(LivePclaFrame {
            bindings: cap_bindings,
            receivers: FxHashMap::default(),
            class: InnerClass::Local(0),
            facts: Box::new([]),
            aliases: Box::new([]),
            implicit_params: None,
        }),
    );
    ctx.refinements.narrow_target(
        &NarrowTarget::Captured {
            owner: ctx.func,
            binding: b_any,
        },
        Narrowing::IsType(fn0),
    );
    let func = ctx.func;
    record_value_callee(
        &mut ctx,
        calls[2],
        &ResolvedName::Captured {
            owner: func,
            binding: b_any,
        },
    );
    assert_eq!(ctx.value_callees.get(&calls[2]), Some(&(ctx.func, b_any)));
    assert!(ctx.smart_casts.contains(&calls[2]));
    assert_eq!(
        ctx.smart_cast_declared_types.get(&calls[2]),
        Some(&(any_ty, fn0))
    );
}
