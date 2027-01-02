// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for [`ReceiverMiss::diagnostic`] and [`ReceiverMiss::recovered_result`].

use std::sync::Arc;

use rustc_hash::FxHashMap;
use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::{Expr, InnerClass};
use vlie_inference_candidate_mapping::receiver_call_candidates::ReceiverMiss;
use vlie_inference_candidate_preparation::candidate_preparation::ReceiverRecovery;
use vlie_inference_context::context::LivePclaFrame;
use vlie_inference_overload_applicability::receiver_reachability::Reached;
use vlie_name_resolution::ResolvedName;
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type, TypeArg};

use super::{
    applied1, find_binding, kotlin_db, kt_ty, make_receiver_call, simple_type_ref,
    top_level_fn_context,
};
use crate::common::{
    applied_ty, array_ty, find_expr, fn_ty, member_index_named, prim_ty, resolve_class,
};

#[test]
fn receiver_miss_diagnostic_maps_every_variant() {
    let (db, sf) = kotlin_db("package p\nfun caller() {}\n");
    let int_ty = kt_ty(db.db(), "Int", Nullability::NotNull);

    assert_eq!(
        ReceiverMiss::Unresolved.diagnostic(),
        DiagnosticKind::KUnresolvedReference
    );
    assert_eq!(
        ReceiverMiss::WrongReceiver(None).diagnostic(),
        DiagnosticKind::KUnresolvedReferenceWrongReceiver
    );
    assert_eq!(
        ReceiverMiss::WrongReceiver(Some(ReceiverRecovery::FunctionValue(int_ty))).diagnostic(),
        DiagnosticKind::KUnresolvedReferenceWrongReceiver
    );
    assert_eq!(
        ReceiverMiss::WrongReceiver(Some(ReceiverRecovery::Extension(Reached::declared(
            ResolvedName::Error,
        ))))
        .diagnostic(),
        DiagnosticKind::KUnresolvedReferenceWrongReceiver
    );
    assert_eq!(
        ReceiverMiss::NoneApplicable.diagnostic(),
        DiagnosticKind::KInapplicableCandidate
    );
    let _ = sf;
}

#[test]
fn receiver_miss_recovered_result_handles_non_recovery_and_function_value_variants() {
    let (db, sf) = kotlin_db("package p\nfun caller(x: Int) { x.missing() }\n");
    let ctx = top_level_fn_context(db.db(), sf, 0);
    let call_expr = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));
    let call = make_receiver_call(call_expr, "missing", &[]);

    let int_ty = kt_ty(db.db(), "Int", Nullability::NotNull);
    let str_ty = kt_ty(db.db(), "String", Nullability::NotNull);
    let bool_ty = kt_ty(db.db(), "Boolean", Nullability::NotNull);

    // 1. Unresolved, NoneApplicable, WrongReceiver(None) all return None.
    assert_eq!(ReceiverMiss::Unresolved.recovered_result(&ctx, &call), None);
    assert_eq!(
        ReceiverMiss::NoneApplicable.recovered_result(&ctx, &call),
        None
    );
    assert_eq!(
        ReceiverMiss::WrongReceiver(None).recovered_result(&ctx, &call),
        None
    );

    // 2. FunctionValue with plain, receiver, and suspend function types returns their return type.
    let plain_fn = fn_ty(db.db(), None, &[int_ty], str_ty, false);
    let recv_fn = fn_ty(db.db(), Some(str_ty), &[int_ty], bool_ty, false);
    let suspend_fn = fn_ty(db.db(), Some(int_ty), &[], str_ty, true);

    assert_eq!(
        ReceiverMiss::WrongReceiver(Some(ReceiverRecovery::FunctionValue(plain_fn)))
            .recovered_result(&ctx, &call),
        Some(InferTy::Resolved(str_ty))
    );
    assert_eq!(
        ReceiverMiss::WrongReceiver(Some(ReceiverRecovery::FunctionValue(recv_fn)))
            .recovered_result(&ctx, &call),
        Some(InferTy::Resolved(bool_ty))
    );
    assert_eq!(
        ReceiverMiss::WrongReceiver(Some(ReceiverRecovery::FunctionValue(suspend_fn)))
            .recovered_result(&ctx, &call),
        Some(InferTy::Resolved(str_ty))
    );

    // 3. FunctionValue holding non-function types returns None.
    let prim_int = prim_ty(db.db(), PrimitiveType::Int);
    let arr_str = array_ty(db.db(), str_ty);
    let err_ty = Type::new_error(db.db());
    for non_fn in [int_ty, prim_int, arr_str, err_ty] {
        assert_eq!(
            ReceiverMiss::WrongReceiver(Some(ReceiverRecovery::FunctionValue(non_fn)))
                .recovered_result(&ctx, &call),
            None
        );
    }
}

#[test]
fn receiver_miss_recovered_result_handles_non_generic_generic_and_dispatched_extensions() {
    let (db, sf) = kotlin_db(
        "package p\n\
         import kotlin.collections.List\n\
         import kotlin.collections.Map\n\
         class Box<T>\n\
         class Scope<E> {\n\
             fun String.extract(): E = TODO()\n\
         }\n\
         fun String.plainExt(): Int = 0\n\
         fun <T> Box<T>.unwrap(): T = TODO()\n\
         fun <T> Box<T>.asList(): List<T> = TODO()\n\
         fun <K, V> Box<K>.toMap(): Map<K, V> = TODO()\n\
         fun caller(x: Int) {\n\
             x.plainExt()\n\
         }",
    );
    let ctx = top_level_fn_context(db.db(), sf, 6);
    let file_id = sf.file_id(db.db());
    let call_expr = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));

    let int_ty = kt_ty(db.db(), "Int", Nullability::NotNull);
    let str_ty = kt_ty(db.db(), "String", Nullability::NotNull);
    let err_ty = Type::new_error(db.db());
    let list_tid = resolve_class(db.db(), "kotlin.collections", "List");
    let map_tid = resolve_class(db.db(), "kotlin.collections", "Map");
    let scope_tid = resolve_class(db.db(), "p", "Scope");

    // 1. Invalid `Reached` (`ResolvedName::Error`) -> None.
    let call_none = make_receiver_call(call_expr, "plainExt", &[]);
    assert_eq!(
        ReceiverMiss::WrongReceiver(Some(ReceiverRecovery::Extension(Reached::declared(
            ResolvedName::Error,
        ))))
        .recovered_result(&ctx, &call_none),
        None
    );

    // 2. Non-generic top-level extension `String.plainExt(): Int` -> `Int`.
    let reached_plain = Reached::declared(ResolvedName::TopLevelFn {
        file: file_id,
        item_index: 2,
    });
    assert_eq!(
        ReceiverMiss::WrongReceiver(Some(ReceiverRecovery::Extension(reached_plain)))
            .recovered_result(&ctx, &call_none),
        Some(InferTy::Resolved(int_ty))
    );

    // 3. Generic extension `Box<T>.unwrap(): T`:
    let reached_unwrap = Reached::declared(ResolvedName::TopLevelFn {
        file: file_id,
        item_index: 3,
    });
    // 3a. No explicit type arguments -> uninferred variable becomes `Error`.
    let call_no_ta = make_receiver_call(call_expr, "unwrap", &[]);
    assert_eq!(
        ReceiverMiss::WrongReceiver(Some(ReceiverRecovery::Extension(reached_unwrap.clone())))
            .recovered_result(&ctx, &call_no_ta),
        Some(InferTy::Resolved(err_ty))
    );
    // 3b. Matching explicit type argument `<String>` -> settles `T` to `String`.
    let ta_str = [simple_type_ref("String")];
    let call_one_ta = make_receiver_call(call_expr, "unwrap", &ta_str);
    assert_eq!(
        ReceiverMiss::WrongReceiver(Some(ReceiverRecovery::Extension(reached_unwrap.clone())))
            .recovered_result(&ctx, &call_one_ta),
        Some(InferTy::Resolved(str_ty))
    );
    // 3c. Wrong count of explicit type arguments (`<String, Int>` for 1 param) -> falls back to `Error`.
    let ta_two = [simple_type_ref("String"), simple_type_ref("Int")];
    let call_two_ta = make_receiver_call(call_expr, "unwrap", &ta_two);
    assert_eq!(
        ReceiverMiss::WrongReceiver(Some(ReceiverRecovery::Extension(reached_unwrap)))
            .recovered_result(&ctx, &call_two_ta),
        Some(InferTy::Resolved(err_ty))
    );

    // 4. Generic extension returning `List<T>`:
    let reached_list = Reached::declared(ResolvedName::TopLevelFn {
        file: file_id,
        item_index: 4,
    });
    let expected_list_err = applied1(db.db(), list_tid, TypeArg::Invariant(err_ty));
    let expected_list_str = applied1(db.db(), list_tid, TypeArg::Invariant(str_ty));
    assert_eq!(
        ReceiverMiss::WrongReceiver(Some(ReceiverRecovery::Extension(reached_list.clone())))
            .recovered_result(&ctx, &call_no_ta),
        Some(InferTy::Resolved(expected_list_err))
    );
    assert_eq!(
        ReceiverMiss::WrongReceiver(Some(ReceiverRecovery::Extension(reached_list)))
            .recovered_result(&ctx, &call_one_ta),
        Some(InferTy::Resolved(expected_list_str))
    );

    // 5. Two-type-parameter generic extension `Box<K>.toMap(): Map<K, V>` with `<String, Int>`.
    let reached_map = Reached::declared(ResolvedName::TopLevelFn {
        file: file_id,
        item_index: 5,
    });
    let expected_map = applied_ty(
        db.db(),
        map_tid,
        &[TypeArg::Invariant(str_ty), TypeArg::Invariant(int_ty)],
        Nullability::NotNull,
    );
    assert_eq!(
        ReceiverMiss::WrongReceiver(Some(ReceiverRecovery::Extension(reached_map)))
            .recovered_result(&ctx, &call_two_ta),
        Some(InferTy::Resolved(expected_map))
    );

    // 6. Member extension of generic class `Scope<E>`: `Reached::through` supplies dispatch `Scope<Int>`,
    // so `String.extract(): E` recovers `Int` through the dispatch receiver.
    let extract_idx = member_index_named(db.db(), scope_tid, "extract");
    let dispatch = applied1(db.db(), scope_tid, TypeArg::Invariant(int_ty));
    let reached_dispatched = Reached::through(
        &ctx,
        ResolvedName::Member {
            owner: scope_tid,
            member_index: extract_idx,
        },
        dispatch,
    );
    let call_extract = make_receiver_call(call_expr, "extract", &[]);
    assert_eq!(
        ReceiverMiss::WrongReceiver(Some(ReceiverRecovery::Extension(reached_dispatched)))
            .recovered_result(&ctx, &call_extract),
        Some(InferTy::Resolved(int_ty))
    );
}

#[test]
fn receiver_miss_recovered_result_handles_local_and_captured_extension_values() {
    let (db, sf) = kotlin_db(
        "package p\n\
         fun caller(x: Int, extFn: String.(Int) -> Boolean, plain: String) {\n\
             x.extFn(1)\n\
         }",
    );
    let mut ctx = top_level_fn_context(db.db(), sf, 0);
    let call_expr = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));
    let call = make_receiver_call(call_expr, "extFn", &[]);

    let str_ty = kt_ty(db.db(), "String", Nullability::NotNull);
    let int_ty = kt_ty(db.db(), "Int", Nullability::NotNull);
    let bool_ty = kt_ty(db.db(), "Boolean", Nullability::NotNull);
    let ext_fn_ty = fn_ty(db.db(), Some(str_ty), &[int_ty], bool_ty, false);

    let b_ext = find_binding(&ctx, "extFn");
    let b_plain = find_binding(&ctx, "plain");
    ctx.binding_types
        .insert(b_ext, InferTy::Resolved(ext_fn_ty));
    ctx.binding_types.insert(b_plain, InferTy::Resolved(str_ty));

    // Local receiver function value reached as an extension recovers its return type `Boolean`.
    let reached_local = Reached::declared(ResolvedName::Local(b_ext));
    assert_eq!(
        ReceiverMiss::WrongReceiver(Some(ReceiverRecovery::Extension(reached_local)))
            .recovered_result(&ctx, &call),
        Some(InferTy::Resolved(bool_ty))
    );

    // Local non-function value has no candidate -> recovers None.
    let reached_plain = Reached::declared(ResolvedName::Local(b_plain));
    assert_eq!(
        ReceiverMiss::WrongReceiver(Some(ReceiverRecovery::Extension(reached_plain)))
            .recovered_result(&ctx, &call),
        None
    );

    // Captured receiver function value via `live_pcla_ancestors` recovers its return type `Boolean`.
    let mut cap_bindings = FxHashMap::default();
    cap_bindings.insert(b_ext, ext_fn_ty);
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
    let reached_captured = Reached::declared(ResolvedName::Captured {
        owner: ctx.func,
        binding: b_ext,
    });
    assert_eq!(
        ReceiverMiss::WrongReceiver(Some(ReceiverRecovery::Extension(reached_captured)))
            .recovered_result(&ctx, &call),
        Some(InferTy::Resolved(bool_ty))
    );
}
