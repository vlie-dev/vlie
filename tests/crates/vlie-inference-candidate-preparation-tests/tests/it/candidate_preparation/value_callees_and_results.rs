// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `declared_value_callee_type`, `value_callee_type`,
//! `value_not_invokable` (exercising private `scope_has_convention_candidate`),
//! `finish_unsettled_generic_call`, and `substitute_kotlin_result_type`.

use std::sync::Arc;

use rustc_hash::FxHashMap;
use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::{InnerClass, Narrowing};
use vlie_inference_candidate_preparation::candidate_preparation::{
    declared_value_callee_type, finish_unsettled_generic_call, substitute_kotlin_result_type,
    value_callee_type, value_not_invokable,
};
use vlie_inference_context::context::LivePclaFrame;
use vlie_inference_flow_facts::NarrowTarget;
use vlie_item_tree::PackageName;
use vlie_name_resolution::ResolvedName;
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type, TypeArg, TypeKind};

use super::{
    applied_ty, ctx_for_member_named, error_type_id, find_binding_named, find_call_named, java_db,
    kotlin_db, make_solution, raw_ty, transient_capture_ty, type_param_ty,
};
use crate::common::{array_ty, context_for, fn_ty, member_index_named, prim_ty, resolve_class};

#[test]
fn declared_value_callee_type_covers_local_captured_member_extension_and_non_values() {
    let (db, sf) = kotlin_db(
        "package p\n\
         open class Base<T>(val cb: (T) -> Unit)\n\
         class Host : Base<String>({}) {\n\
             val ownProp: () -> Int = { 1 }\n\
             fun ownMethod() {}\n\
             val String.extProp: () -> Unit get() = {}\n\
             fun String.extFn() {}\n\
             fun run(param: () -> String) {\n\
                 param()\n\
             }\n\
         }\n\
         fun topFn() {}\n",
    );
    let file_id = sf.file_id(db.db());
    let base = resolve_class(db.db(), "p", "Base");
    let host = resolve_class(db.db(), "p", "Host");
    let str_tid = resolve_class(db.db(), "kotlin", "String");
    let int_tid = resolve_class(db.db(), "kotlin", "Int");
    let str_ty = raw_ty(db.db(), str_tid);
    let int_ty = raw_ty(db.db(), int_tid);
    let param_fn_ty = fn_ty(db.db(), None, &[], str_ty, false);

    let mut ctx = ctx_for_member_named(db.db(), sf, 1, host, "run");
    let param_binding = find_binding_named(&ctx, "param");

    // 1. Local binding absent -> None; present -> Some(ty).
    assert!(declared_value_callee_type(&ctx, &ResolvedName::Local(param_binding)).is_none());
    ctx.binding_types
        .insert(param_binding, InferTy::Resolved(param_fn_ty));
    assert_eq!(
        declared_value_callee_type(&ctx, &ResolvedName::Local(param_binding)),
        Some(InferTy::Resolved(param_fn_ty))
    );

    // 2. Captured binding read via `live_pcla_ancestors`.
    let outer_func = ctx.func;
    let mut cap_bindings = FxHashMap::default();
    cap_bindings.insert(param_binding, int_ty);
    ctx.live_pcla_ancestors.insert(
        outer_func,
        Arc::new(LivePclaFrame {
            bindings: cap_bindings,
            receivers: FxHashMap::default(),
            class: InnerClass::Anonymous(0),
            facts: Box::new([]),
            aliases: Box::new([]),
            implicit_params: None,
        }),
    );
    assert_eq!(
        declared_value_callee_type(
            &ctx,
            &ResolvedName::Captured {
                owner: outer_func,
                binding: param_binding,
            },
        ),
        Some(InferTy::Resolved(int_ty))
    );

    // 3. Member property on own class -> Some(fn_ty); inherited generic property -> substituted!
    let own_prop_idx = member_index_named(db.db(), host, "ownProp");
    let own_prop_ty = declared_value_callee_type(
        &ctx,
        &ResolvedName::Member {
            owner: host,
            member_index: own_prop_idx,
        },
    )
    .expect("ownProp callee type");
    assert!(matches!(
        own_prop_ty,
        InferTy::Resolved(t) if matches!(t.kind(db.db()), TypeKind::Function { .. })
    ));

    let base_cb_idx = member_index_named(db.db(), base, "cb");
    let base_cb_ty = declared_value_callee_type(
        &ctx,
        &ResolvedName::Member {
            owner: base,
            member_index: base_cb_idx,
        },
    )
    .expect("inherited generic property");
    match base_cb_ty {
        InferTy::Resolved(t) => match t.kind(db.db()) {
            TypeKind::Function { params, .. } => {
                assert_eq!(params.len(), 1);
                assert!(matches!(
                    params[0].kind(db.db()),
                    TypeKind::Applied { base, .. } if *base == str_tid
                ));
            }
            other => panic!("expected Function type, got {other:?}"),
        },
        other => panic!("expected Resolved, got {other:?}"),
    }

    // 4. Member method is NOT a value -> None.
    let method_idx = member_index_named(db.db(), host, "ownMethod");
    assert!(
        declared_value_callee_type(
            &ctx,
            &ResolvedName::Member {
                owner: host,
                member_index: method_idx,
            },
        )
        .is_none()
    );

    // 5. Extension property IS a value; extension function is NOT.
    let ext_prop_idx = member_index_named(db.db(), host, "extProp");
    let ext_fn_idx = member_index_named(db.db(), host, "extFn");
    assert!(
        declared_value_callee_type(
            &ctx,
            &ResolvedName::Extension {
                receiver: host,
                member_index: ext_prop_idx,
            },
        )
        .is_some()
    );
    assert!(
        declared_value_callee_type(
            &ctx,
            &ResolvedName::Extension {
                receiver: host,
                member_index: ext_fn_idx,
            },
        )
        .is_none()
    );

    // 6. Type, Package, TopLevelFn, Error -> all None.
    assert!(declared_value_callee_type(&ctx, &ResolvedName::Type(host)).is_none());
    assert!(
        declared_value_callee_type(&ctx, &ResolvedName::Package(PackageName(Box::default())))
            .is_none()
    );
    assert!(
        declared_value_callee_type(
            &ctx,
            &ResolvedName::TopLevelFn {
                file: file_id,
                item_index: 2,
            },
        )
        .is_none()
    );
    assert!(declared_value_callee_type(&ctx, &ResolvedName::Error).is_none());
}

#[test]
fn value_callee_type_applies_smart_cast_narrowing_and_respects_callee_facts_snapshot() {
    let (db, sf) = kotlin_db(
        "package p\n\
         class Host {\n\
             val prop: () -> Unit = {}\n\
             fun run(f: Any?) {\n\
                 f()\n\
             }\n\
         }\n",
    );
    let host = resolve_class(db.db(), "p", "Host");
    let any_tid = resolve_class(db.db(), "kotlin", "Any");
    let str_ty = raw_ty(db.db(), resolve_class(db.db(), "kotlin", "String"));
    let any_nullable = applied_ty(db.db(), any_tid, &[], Nullability::Nullable);
    let callable_ty = fn_ty(db.db(), None, &[], str_ty, false);
    let nullable_callable = callable_ty.with_top_nullability(db.db(), Nullability::Nullable);

    let mut ctx = ctx_for_member_named(db.db(), sf, 0, host, "run");
    let binding = find_binding_named(&ctx, "f");
    let call_id = find_call_named(&ctx, "f");
    let local_name = ResolvedName::Local(binding);

    // Unnarrowed local returns declared type.
    ctx.binding_types
        .insert(binding, InferTy::Resolved(any_nullable));
    assert_eq!(
        value_callee_type(&ctx, call_id, &local_name),
        Some(InferTy::Resolved(any_nullable))
    );

    // Freeze flow point BEFORE narrowing, then narrow `f` to `() -> String`.
    let before_narrow = ctx.refinements.freeze_point();
    ctx.refinements.narrow_target(
        &NarrowTarget::Local(binding),
        Narrowing::IsType(callable_ty),
    );

    // Reading at current flow (`callee_facts` empty -> `top()`) sees narrowed `() -> String`!
    assert_eq!(
        value_callee_type(&ctx, call_id, &local_name),
        Some(InferTy::Resolved(callable_ty))
    );

    // Pinning `callee_facts[call_id]` to `before_narrow` ignores the later narrowing!
    ctx.callee_facts.insert(call_id, before_narrow);
    assert_eq!(
        value_callee_type(&ctx, call_id, &local_name),
        Some(InferTy::Resolved(any_nullable))
    );
    ctx.callee_facts.remove(&call_id);

    // `Narrowing::NotNull` on nullable function type strips nullability.
    ctx.binding_types
        .insert(binding, InferTy::Resolved(nullable_callable));
    ctx.refinements.clear_target(&NarrowTarget::Local(binding));
    ctx.refinements
        .narrow_target(&NarrowTarget::Local(binding), Narrowing::NotNull);
    assert_eq!(
        value_callee_type(&ctx, call_id, &local_name),
        Some(InferTy::Resolved(callable_ty))
    );

    // Non-Resolved `InferTy::Var` passes through unchanged.
    let fresh = ctx.table.fresh_var();
    ctx.binding_types.insert(binding, fresh.clone());
    assert_eq!(value_callee_type(&ctx, call_id, &local_name), Some(fresh));

    // Member property returns declared type directly.
    let prop_idx = member_index_named(db.db(), host, "prop");
    assert!(
        value_callee_type(
            &ctx,
            call_id,
            &ResolvedName::Member {
                owner: host,
                member_index: prop_idx,
            },
        )
        .is_some()
    );
}

#[test]
fn value_not_invokable_classifies_literals_vars_functions_and_non_nominal_types() {
    let (db, sf) = kotlin_db(
        "package p\n\
         class Host<T> {\n\
             fun run() {\n\
                 run()\n\
             }\n\
         }\n",
    );
    let host = resolve_class(db.db(), "p", "Host");
    let str_ty = raw_ty(db.db(), resolve_class(db.db(), "kotlin", "String"));
    let mut ctx = ctx_for_member_named(db.db(), sf, 0, host, "run");
    let call_id = find_call_named(&ctx, "run");

    // Inference var -> false (sound under-reporting).
    let fresh = ctx.table.fresh_var();
    assert!(!value_not_invokable(&ctx, call_id, &fresh));

    // Numeric literals with no `invoke` in scope -> true!
    assert!(value_not_invokable(&ctx, call_id, &InferTy::IntLiteral));
    assert!(value_not_invokable(&ctx, call_id, &InferTy::LongLiteral));
    assert!(value_not_invokable(&ctx, call_id, &InferTy::FloatLiteral));
    assert!(value_not_invokable(&ctx, call_id, &InferTy::DoubleLiteral));

    // Structural function type -> false.
    let f = fn_ty(db.db(), None, &[str_ty], Type::new_unit(db.db()), false);
    assert!(!value_not_invokable(&ctx, call_id, &InferTy::Resolved(f)));

    // TypeParam, Array, Intersection, Never, Error, Unit kind, Primitive -> all false!
    let tp = type_param_ty(db.db(), host, 0);
    let arr = array_ty(db.db(), str_ty);
    let inter = Type::new(
        db.db(),
        TypeKind::Intersection(Box::new([str_ty, raw_ty(db.db(), host)])),
        Nullability::NotNull,
    );
    let never = Type::new_never(db.db(), Nullability::NotNull);
    let err = Type::new_error(db.db());
    let unit = Type::new_unit(db.db());
    let prim = prim_ty(db.db(), PrimitiveType::Int);

    for ty in [tp, arr, inter, never, err, unit, prim] {
        assert!(
            !value_not_invokable(&ctx, call_id, &InferTy::Resolved(ty)),
            "non-applied type {ty:?} must not be reported non-invokable"
        );
    }
}

#[test]
fn value_not_invokable_checks_nominal_closure_inheritance_incomplete_and_erased_args() {
    let (db, sf) = kotlin_db(
        "package p\n\
         class Plain\n\
         open class Callable {\n\
             operator fun invoke() {}\n\
         }\n\
         class SubCallable : Callable()\n\
         class Incomplete : MissingSuper()\n\
         class Box<T>\n\
         fun caller() {\n\
             caller()\n\
         }\n",
    );
    let plain = resolve_class(db.db(), "p", "Plain");
    let callable = resolve_class(db.db(), "p", "Callable");
    let sub_callable = resolve_class(db.db(), "p", "SubCallable");
    let incomplete = resolve_class(db.db(), "p", "Incomplete");
    let box_tid = resolve_class(db.db(), "p", "Box");
    let int_tid = resolve_class(db.db(), "kotlin", "Int");
    let unit_tid = resolve_class(db.db(), "kotlin", "Unit");
    let ctx = context_for(db.db(), sf, 5, 0);
    let call_id = find_call_named(&ctx, "caller");

    // Plain class, Int, and Unit with no `invoke` -> true (not invokable).
    assert!(value_not_invokable(
        &ctx,
        call_id,
        &InferTy::Resolved(raw_ty(db.db(), plain)),
    ));
    assert!(value_not_invokable(
        &ctx,
        call_id,
        &InferTy::Resolved(raw_ty(db.db(), int_tid)),
    ));
    assert!(value_not_invokable(
        &ctx,
        call_id,
        &InferTy::Resolved(raw_ty(db.db(), unit_tid)),
    ));

    // Class declaring `operator fun invoke` and subclass inheriting it -> false (invokable).
    assert!(!value_not_invokable(
        &ctx,
        call_id,
        &InferTy::Resolved(raw_ty(db.db(), callable)),
    ));
    assert!(!value_not_invokable(
        &ctx,
        call_id,
        &InferTy::Resolved(raw_ty(db.db(), sub_callable)),
    ));

    // Class with incomplete supertype closure -> false (sound under-reporting).
    assert!(!value_not_invokable(
        &ctx,
        call_id,
        &InferTy::Resolved(raw_ty(db.db(), incomplete)),
    ));

    // `Box<Error>` erases via `displayable_type_or_erased` to `Box` (complete, no invoke) -> true!
    let box_err = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Invariant(Type::new_error(db.db()))],
        Nullability::NotNull,
    );
    assert!(value_not_invokable(
        &ctx,
        call_id,
        &InferTy::Resolved(box_err)
    ));

    // Unresolved error base -> `displayable_type_or_erased` returns None -> false!
    let bad_base = error_type_id(db.db(), "p", "Ghost");
    assert!(!value_not_invokable(
        &ctx,
        call_id,
        &InferTy::Resolved(raw_ty(db.db(), bad_base)),
    ));
}

#[test]
fn value_not_invokable_filters_scope_invoke_extensions_by_receiver() {
    let (db, sf) = kotlin_db(
        "package p\n\
         class Foo\n\
         class Bar\n\
         operator fun Foo.invoke() {}\n\
         fun caller() {\n\
             caller()\n\
         }\n",
    );
    let foo = resolve_class(db.db(), "p", "Foo");
    let bar = resolve_class(db.db(), "p", "Bar");
    let int_tid = resolve_class(db.db(), "kotlin", "Int");
    let ctx = context_for(db.db(), sf, 3, 0);
    let call_id = find_call_named(&ctx, "caller");

    // `operator fun Foo.invoke()` makes `Foo` invokable (false), but NOT `Bar` or `Int` (true)!
    assert!(!value_not_invokable(
        &ctx,
        call_id,
        &InferTy::Resolved(raw_ty(db.db(), foo)),
    ));
    assert!(value_not_invokable(
        &ctx,
        call_id,
        &InferTy::Resolved(raw_ty(db.db(), bar)),
    ));
    assert!(value_not_invokable(
        &ctx,
        call_id,
        &InferTy::Resolved(raw_ty(db.db(), int_tid)),
    ));

    // Note: numeric literal passes `target_t = None` to `scope_has_convention_candidate`,
    // so any in-scope `invoke` conservatively yields `false`.
    assert!(!value_not_invokable(&ctx, call_id, &InferTy::IntLiteral));
}

#[test]
fn value_not_invokable_returns_false_when_non_extension_invoke_is_in_scope() {
    let (db, sf) = kotlin_db(
        "package p\n\
         class Plain\n\
         fun invoke() {}\n\
         fun caller() {\n\
             caller()\n\
         }\n",
    );
    let plain = resolve_class(db.db(), "p", "Plain");
    let ctx = context_for(db.db(), sf, 2, 0);
    let call_id = find_call_named(&ctx, "caller");

    // Plain non-extension `invoke` hits `_ => true` in `scope_has_convention_candidate`.
    assert!(!value_not_invokable(
        &ctx,
        call_id,
        &InferTy::Resolved(raw_ty(db.db(), plain)),
    ));
}

#[test]
fn finish_unsettled_generic_call_handles_settled_java_dedup_and_kotlin_capture_approx() {
    let (db_j, sf_j) = java_db(
        "package p;\n\
         public class Box<T> {}\n\
         public class Host {\n\
             <A, B> Box<A> make() { return null; }\n\
             void use() { make(); }\n\
         }\n",
    );
    let box_j = resolve_class(db_j.db(), "p", "Box");
    let host_j = resolve_class(db_j.db(), "p", "Host");
    let str_j = raw_ty(db_j.db(), resolve_class(db_j.db(), "java.lang", "String"));
    let mut ctx_j = ctx_for_member_named(db_j.db(), sf_j, 1, host_j, "use");
    let call_j = find_call_named(&ctx_j, "make");

    let tp_a = type_param_ty(db_j.db(), host_j, 0);
    let ret_box_a = applied_ty(
        db_j.db(),
        box_j,
        &[TypeArg::Invariant(tp_a)],
        Nullability::NotNull,
    );

    // 1. Settled (`unsettled == false`) -> returns None, no diagnostic.
    let settled = make_solution(vec![Some(str_j)], vec![None], false, false);
    assert!(
        finish_unsettled_generic_call(&mut ctx_j, call_j, host_j, ret_box_a, &settled).is_none()
    );
    assert!(ctx_j.in_progress.diagnostics.is_empty());

    // 2. Unsettled in Java -> emits JInternalError once, substitutes `None -> Error`, no `method_type_args`.
    let unsettled_j = make_solution(vec![None], vec![None], true, false);
    let res1 = finish_unsettled_generic_call(&mut ctx_j, call_j, host_j, ret_box_a, &unsettled_j)
        .expect("unsettled Java returns Some");
    assert_eq!(ctx_j.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx_j.in_progress.diagnostics[0].kind,
        DiagnosticKind::JInternalError
    );
    assert!(!ctx_j.in_progress.method_type_args.contains_key(&call_j));
    match res1 {
        InferTy::Resolved(t) => assert!(t.has_error(db_j.db())),
        other => panic!("expected Resolved, got {other:?}"),
    }

    // Calling again on the same expr deduplicates the diagnostic.
    let _ = finish_unsettled_generic_call(&mut ctx_j, call_j, host_j, ret_box_a, &unsettled_j);
    assert_eq!(ctx_j.in_progress.diagnostics.len(), 1);

    // 3. Unsettled in Kotlin: approximates exit captures iff `!completed_partially`.
    let (db_k, sf_k) = kotlin_db(
        "package p\n\
         class Box<T>\n\
         fun <T> make(): T = TODO()\n\
         fun caller() { make<String>() }\n",
    );
    let box_k = resolve_class(db_k.db(), "p", "Box");
    let str_k = raw_ty(db_k.db(), resolve_class(db_k.db(), "kotlin", "String"));
    let mut ctx_k = context_for(db_k.db(), sf_k, 2, 0);
    let call_k = find_call_named(&ctx_k, "make");
    let cap_k = transient_capture_ty(db_k.db(), box_k, 0, str_k, None);
    let tp_k = type_param_ty(db_k.db(), box_k, 0);

    let unsettled_full = make_solution(vec![Some(cap_k)], vec![Some(cap_k)], true, false);
    let res_full = finish_unsettled_generic_call(&mut ctx_k, call_k, box_k, tp_k, &unsettled_full)
        .expect("unsettled Kotlin full");
    assert_eq!(ctx_k.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx_k.in_progress.diagnostics[0].kind,
        DiagnosticKind::KInternalError
    );
    match res_full {
        InferTy::Resolved(t) => {
            assert!(!t.has_transient_capture(db_k.db()));
            assert_eq!(t, str_k);
        }
        other => panic!("expected Resolved, got {other:?}"),
    }

    let unsettled_partial = make_solution(vec![Some(cap_k)], vec![Some(cap_k)], true, true);
    let res_partial =
        finish_unsettled_generic_call(&mut ctx_k, call_k, box_k, tp_k, &unsettled_partial)
            .expect("unsettled Kotlin partial");
    match res_partial {
        InferTy::Resolved(t) => assert!(t.has_transient_capture(db_k.db())),
        other => panic!("expected Resolved, got {other:?}"),
    }
}

#[test]
fn substitute_kotlin_result_type_handles_captures_partial_java_error_and_stale_cleanup() {
    // 1. Java context always performs plain substitution without touching `captured_results`.
    let (db_j, sf_j) = java_db(
        "package p;\n\
         public class Box<T> {\n\
             void use() { use(); }\n\
         }\n",
    );
    let box_j = resolve_class(db_j.db(), "p", "Box");
    let str_j = raw_ty(db_j.db(), resolve_class(db_j.db(), "java.lang", "String"));
    let mut ctx_j = ctx_for_member_named(db_j.db(), sf_j, 0, box_j, "use");
    let call_j = find_call_named(&ctx_j, "use");
    let cap_j = transient_capture_ty(db_j.db(), box_j, 0, str_j, None);
    let tp_j = type_param_ty(db_j.db(), box_j, 0);
    let sol_j = make_solution(vec![Some(str_j)], vec![Some(cap_j)], false, false);
    let out_j = substitute_kotlin_result_type(&mut ctx_j, call_j, box_j, tp_j, &[str_j], &sol_j);
    assert_eq!(out_j, str_j);
    assert!(!ctx_j.captured_results.contains_key(&call_j));

    // 2. Kotlin context tests.
    let (db_k, sf_k) = kotlin_db(
        "package p\n\
         class Box<T>\n\
         fun caller() { caller() }\n",
    );
    let box_k = resolve_class(db_k.db(), "p", "Box");
    let mlist_k = resolve_class(db_k.db(), "kotlin.collections", "MutableList");
    let str_k = raw_ty(db_k.db(), resolve_class(db_k.db(), "kotlin", "String"));
    let mut ctx_k = context_for(db_k.db(), sf_k, 1, 0);
    let call_k = find_call_named(&ctx_k, "caller");
    let tp_k = type_param_ty(db_k.db(), box_k, 0);
    let ret_mlist_t = applied_ty(
        db_k.db(),
        mlist_k,
        &[TypeArg::Invariant(tp_k)],
        Nullability::NotNull,
    );
    let cap_k = transient_capture_ty(db_k.db(), box_k, 0, str_k, None);

    // 2a. `completed_partially == true` skips capture substitution and `captured_results`.
    let sol_partial = make_solution(vec![Some(str_k)], vec![Some(cap_k)], false, true);
    let out_partial = substitute_kotlin_result_type(
        &mut ctx_k,
        call_k,
        box_k,
        ret_mlist_t,
        &[str_k],
        &sol_partial,
    );
    assert_eq!(
        out_partial,
        applied_ty(
            db_k.db(),
            mlist_k,
            &[TypeArg::Invariant(str_k)],
            Nullability::NotNull,
        )
    );
    assert!(!ctx_k.captured_results.contains_key(&call_k));

    // 2b. Full completion with concrete `solved[0]` and transient capture in `sol.inputs[0]`:
    //     records raw `MutableList<CAP>` in `captured_results` and returns approximated `MutableList<out String>`!
    let sol_cap = make_solution(vec![Some(str_k)], vec![Some(cap_k)], false, false);
    let out_cap =
        substitute_kotlin_result_type(&mut ctx_k, call_k, box_k, ret_mlist_t, &[str_k], &sol_cap);
    let raw_recorded = ctx_k
        .captured_results
        .get(&call_k)
        .copied()
        .expect("captured result recorded");
    assert!(raw_recorded.has_transient_capture(db_k.db()));
    assert!(!out_cap.has_transient_capture(db_k.db()));
    match out_cap.kind(db_k.db()) {
        TypeKind::Applied { base, args, .. } => {
            assert_eq!(*base, mlist_k);
            assert_eq!(args.as_ref(), &[TypeArg::Covariant(str_k)]);
        }
        other => panic!("expected approximated MutableList<out String>, got {other:?}"),
    }

    // 2c. Subsequent call without captures removes the stale `captured_results` entry!
    let sol_clean = make_solution(vec![Some(str_k)], vec![Some(str_k)], false, false);
    let out_clean =
        substitute_kotlin_result_type(&mut ctx_k, call_k, box_k, ret_mlist_t, &[str_k], &sol_clean);
    assert!(!ctx_k.captured_results.contains_key(&call_k));
    assert_eq!(
        out_clean,
        applied_ty(
            db_k.db(),
            mlist_k,
            &[TypeArg::Invariant(str_k)],
            Nullability::NotNull,
        )
    );

    // 2d. When `solved[0]` is `Error`, does NOT replace `Error` with `sol.inputs[0]`'s capture!
    let err_ty = Type::new_error(db_k.db());
    let out_err =
        substitute_kotlin_result_type(&mut ctx_k, call_k, box_k, tp_k, &[err_ty], &sol_cap);
    assert_eq!(out_err, err_ty);
    assert!(!ctx_k.captured_results.contains_key(&call_k));

    // 2e. When `ret_ty` itself already holds a transient capture (even with empty `sol.inputs`),
    //     records raw captured type and approximates exit captures!
    let ret_with_cap = applied_ty(
        db_k.db(),
        mlist_k,
        &[TypeArg::Invariant(cap_k)],
        Nullability::NotNull,
    );
    let sol_empty_inputs = make_solution(vec![Some(str_k)], Vec::new(), false, false);
    let out_direct_cap = substitute_kotlin_result_type(
        &mut ctx_k,
        call_k,
        box_k,
        ret_with_cap,
        &[str_k],
        &sol_empty_inputs,
    );
    assert_eq!(
        ctx_k.captured_results.get(&call_k).copied(),
        Some(ret_with_cap)
    );
    assert!(!out_direct_cap.has_transient_capture(db_k.db()));
}
