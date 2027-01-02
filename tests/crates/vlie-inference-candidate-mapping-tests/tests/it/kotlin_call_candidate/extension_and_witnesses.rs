// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for extension receiver witness substitution, error recovery,
//! `called_on` capture, and standalone [`extension_receiver`] resolution.

use std::sync::Arc;

use rustc_hash::FxHashMap;
use vlie_hir_queries::{Expr, InnerClass};
use vlie_inference_candidate_mapping::kotlin_call_candidate::{
    KotlinCandidate, extension_receiver,
};
use vlie_inference_context::context::LivePclaFrame;
use vlie_inference_flow_facts::{NarrowTarget, Narrowing};
use vlie_name_resolution::ResolvedName;
use vlie_type_model::{InferTy, Nullability, Type, TypeArg, TypeKind};

use super::{
    KtCandidateOpts, applied1, find_binding, kotlin_db, kt_ty, make_kt_candidate,
    top_level_fn_context, tp_ty,
};
use crate::common::{
    applied_ty, context_for, find_all_exprs_sorted, fn_ty, make_own_type_params,
    member_index_named, resolve_class,
};

#[test]
fn new_substitutes_extension_witnesses_recovers_error_receiver_and_captures_called_on() {
    let (db, sf) = kotlin_db(
        "package p\n\
         class Box<T>\n\
         class Pair<A, B>\n\
         fun <T> Box<T>.ext(): Unit {}\n\
         fun <A, B> Pair<A, B>.pairExt(): Unit {}\n\
         fun Box<MissingType>.brokenExt(): Unit {}\n\
         fun MissingClass.fullyBroken(): Unit {}\n\
         fun caller(b: Box<*>, pr: Pair<String, Int>) {\n\
             b.ext<String>()\n\
             pr.pairExt<_, Int>()\n\
             b.ext()\n\
         }",
    );
    let ctx = top_level_fn_context(db.db(), sf, 6);
    let file_id = sf.file_id(db.db());
    let box_tid = resolve_class(db.db(), "p", "Box");
    let pair_tid = resolve_class(db.db(), "p", "Pair");
    let str_ty = kt_ty(db.db(), "String", Nullability::NotNull);
    let int_ty = kt_ty(db.db(), "Int", Nullability::NotNull);
    let unit_ty = kt_ty(db.db(), "Unit", Nullability::NotNull);
    let err_ty = Type::new_error(db.db());
    let calls = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Call { .. }));
    assert_eq!(calls.len(), 3);

    let t0 = tp_ty(db.db(), box_tid, 0);
    let box_of_t = applied1(
        db.db(),
        box_tid,
        TypeArg::Invariant(t0),
        Nullability::NotNull,
    );
    let box_of_str = applied1(
        db.db(),
        box_tid,
        TypeArg::Invariant(str_ty),
        Nullability::NotNull,
    );
    let box_star = applied1(db.db(), box_tid, TypeArg::Star, Nullability::NotNull);

    // 1. Explicit witness `<String>` substitutes `Box<T>` -> `Box<String>` (both with call and without call).
    let sig_witness = make_kt_candidate(
        ResolvedName::TopLevelFn {
            file: file_id,
            item_index: 2,
        },
        "ext",
        Vec::new(),
        unit_ty,
        KtCandidateOpts {
            type_params: Some(make_own_type_params(box_tid, &["T"], vec![vec![]])),
            extended: Some(box_of_t),
            ..KtCandidateOpts::default()
        },
    );
    let cand_witness =
        KotlinCandidate::new(&ctx, sig_witness.clone(), Some(calls[0]), &[], 0, &[str_ty]);
    assert_eq!(cand_witness.extension_receiver, Some(box_of_str));
    assert!(!cand_witness.extension_receiver_has_error);

    let cand_witness_no_call = KotlinCandidate::new(&ctx, sig_witness, None, &[], 0, &[str_ty]);
    assert_eq!(cand_witness_no_call.extension_receiver, Some(box_of_str));

    // 2. Wrong witness count (2 witnesses for 1 type param) does NOT substitute `Box<T>`.
    let sig_wrong_count = make_kt_candidate(
        ResolvedName::TopLevelFn {
            file: file_id,
            item_index: 2,
        },
        "ext",
        Vec::new(),
        unit_ty,
        KtCandidateOpts {
            type_params: Some(make_own_type_params(box_tid, &["T"], vec![vec![]])),
            extended: Some(box_of_t),
            ..KtCandidateOpts::default()
        },
    );
    let cand_wrong = KotlinCandidate::new(&ctx, sig_wrong_count, None, &[], 0, &[str_ty, int_ty]);
    assert_eq!(cand_wrong.extension_receiver, Some(box_of_t));

    // 3. Partial `_` witness `pairExt<_, Int>()`: `A` stays `TypeParam(0)`, `B` becomes `Int`.
    let a0 = tp_ty(db.db(), pair_tid, 0);
    let b1 = tp_ty(db.db(), pair_tid, 1);
    let pair_ab = applied_ty(
        db.db(),
        pair_tid,
        &[TypeArg::Invariant(a0), TypeArg::Invariant(b1)],
        Nullability::NotNull,
    );
    let sig_partial = make_kt_candidate(
        ResolvedName::TopLevelFn {
            file: file_id,
            item_index: 3,
        },
        "pairExt",
        Vec::new(),
        unit_ty,
        KtCandidateOpts {
            type_params: Some(make_own_type_params(
                pair_tid,
                &["A", "B"],
                vec![vec![], vec![]],
            )),
            extended: Some(pair_ab),
            ..KtCandidateOpts::default()
        },
    );
    let cand_partial =
        KotlinCandidate::new(&ctx, sig_partial, Some(calls[1]), &[], 0, &[err_ty, int_ty]);
    let expected_partial = applied_ty(
        db.db(),
        pair_tid,
        &[TypeArg::Invariant(a0), TypeArg::Invariant(int_ty)],
        Nullability::NotNull,
    );
    assert_eq!(cand_partial.extension_receiver, Some(expected_partial));

    // 4. Erroneous extension receiver `Box<Error>` sets `extension_receiver_has_error = true`
    // and falls back to `receiver_class` (`Box` erased).
    let box_of_err = applied1(
        db.db(),
        box_tid,
        TypeArg::Invariant(err_ty),
        Nullability::NotNull,
    );
    let sig_err_recv = make_kt_candidate(
        ResolvedName::TopLevelFn {
            file: file_id,
            item_index: 4,
        },
        "brokenExt",
        Vec::new(),
        unit_ty,
        KtCandidateOpts {
            extended: Some(box_of_err),
            ..KtCandidateOpts::default()
        },
    );
    let cand_err = KotlinCandidate::new(&ctx, sig_err_recv, None, &[], 0, &[]);
    assert!(cand_err.extension_receiver_has_error);
    let fallback_recv = cand_err
        .extension_receiver
        .expect("expected receiver_class fallback");
    assert!(!fallback_recv.has_error(db.db()));
    assert!(matches!(
        fallback_recv.kind(db.db()),
        TypeKind::Applied { base, args, .. } if *base == box_tid && args.is_empty()
    ));

    // 5. Fully unresolved receiver class (`MissingClass`) keeps original error type when `receiver_class` returns None.
    let sig_fully_broken = make_kt_candidate(
        ResolvedName::TopLevelFn {
            file: file_id,
            item_index: 5,
        },
        "fullyBroken",
        Vec::new(),
        unit_ty,
        KtCandidateOpts {
            extended: Some(err_ty),
            ..KtCandidateOpts::default()
        },
    );
    let cand_fully_broken = KotlinCandidate::new(&ctx, sig_fully_broken, None, &[], 0, &[]);
    assert!(cand_fully_broken.extension_receiver_has_error);
    assert_eq!(cand_fully_broken.extension_receiver, Some(err_ty));

    // 6. `called_on` with wildcard `Box<*>` is captured when `extension_receiver` mentions `own.owner`
    // and `call` is `Some`; remains untouched when `call` is `None` or when `formal == actual`.
    let sig_capture = make_kt_candidate(
        ResolvedName::TopLevelFn {
            file: file_id,
            item_index: 2,
        },
        "ext",
        Vec::new(),
        unit_ty,
        KtCandidateOpts {
            type_params: Some(make_own_type_params(box_tid, &["T"], vec![vec![]])),
            extended: Some(box_of_t),
            called_on: Some(box_star),
            ..KtCandidateOpts::default()
        },
    );
    let cand_no_call_cap = KotlinCandidate::new(&ctx, sig_capture.clone(), None, &[], 0, &[]);
    assert_eq!(cand_no_call_cap.signature.called_on, Some(box_star));

    let cand_cap = KotlinCandidate::new(&ctx, sig_capture, Some(calls[2]), &[], 0, &[]);
    let captured_called_on = cand_cap
        .signature
        .called_on
        .expect("expected captured called_on");
    assert_ne!(captured_called_on, box_star);
    match captured_called_on.kind(db.db()) {
        TypeKind::Applied { base, args, .. } => {
            assert_eq!(*base, box_tid);
            assert!(matches!(
                args.first(),
                Some(TypeArg::Invariant(inner)) if matches!(inner.kind(db.db()), TypeKind::Captured { .. })
            ));
        }
        other => panic!("expected captured Applied type, got {other:?}"),
    }

    // When `formal == actual`, `capture_extension_receiver` returns `actual` directly without capturing.
    let sig_same_called_on = make_kt_candidate(
        ResolvedName::TopLevelFn {
            file: file_id,
            item_index: 2,
        },
        "ext",
        Vec::new(),
        unit_ty,
        KtCandidateOpts {
            type_params: Some(make_own_type_params(box_tid, &["T"], vec![vec![]])),
            extended: Some(box_of_t),
            called_on: Some(box_of_t),
            ..KtCandidateOpts::default()
        },
    );
    let cand_same = KotlinCandidate::new(&ctx, sig_same_called_on, Some(calls[2]), &[], 0, &[]);
    assert_eq!(cand_same.signature.called_on, Some(box_of_t));
}

#[test]
fn extension_receiver_reads_declared_local_narrowed_local_and_captured_function_types() {
    let (db, sf) = kotlin_db(
        "package p\n\
         class Host {\n\
             fun outer(fnWithRecv: String.(Int) -> Unit, plainFn: (Int) -> Unit, anyVal: Any) {\n\
                 fnWithRecv(\"a\", 1)\n\
                 plainFn(1)\n\
                 anyVal()\n\
             }\n\
         }",
    );
    let host_tid = resolve_class(db.db(), "p", "Host");
    let outer_idx = member_index_named(db.db(), host_tid, "outer");
    let mut ctx = context_for(db.db(), sf, 0, outer_idx);
    let str_ty = kt_ty(db.db(), "String", Nullability::NotNull);
    let int_ty = kt_ty(db.db(), "Int", Nullability::NotNull);
    let any_ty = kt_ty(db.db(), "Any", Nullability::NotNull);
    let unit_ty = kt_ty(db.db(), "Unit", Nullability::NotNull);

    let recv_fn_ty = fn_ty(db.db(), Some(str_ty), &[int_ty], unit_ty, false);
    let plain_fn_ty = fn_ty(db.db(), None, &[int_ty], unit_ty, false);

    let b_recv = find_binding(&ctx, "fnWithRecv");
    let b_plain = find_binding(&ctx, "plainFn");
    let b_any = find_binding(&ctx, "anyVal");

    ctx.binding_types
        .insert(b_recv, InferTy::Resolved(recv_fn_ty));
    ctx.binding_types
        .insert(b_plain, InferTy::Resolved(plain_fn_ty));
    ctx.binding_types.insert(b_any, InferTy::Resolved(any_ty));

    let calls = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Call { .. }));
    assert_eq!(calls.len(), 3);

    // 1. Non-local with `extended: None` -> None; with `extended: Some(Int)` -> Some(Int).
    let sig_none = make_kt_candidate(
        ResolvedName::Error,
        "f",
        Vec::new(),
        unit_ty,
        KtCandidateOpts::default(),
    );
    assert_eq!(extension_receiver(&ctx, None, &sig_none), None);
    let sig_ext = make_kt_candidate(
        ResolvedName::Error,
        "f",
        Vec::new(),
        unit_ty,
        KtCandidateOpts {
            extended: Some(int_ty),
            ..KtCandidateOpts::default()
        },
    );
    assert_eq!(extension_receiver(&ctx, None, &sig_ext), Some(int_ty));

    // 2. Local with receiver function type -> extracts receiver `String` even when `extended` is `None`.
    let sig_local_recv = make_kt_candidate(
        ResolvedName::Local(b_recv),
        "fnWithRecv",
        vec![int_ty],
        unit_ty,
        KtCandidateOpts::default(),
    );
    assert_eq!(
        extension_receiver(&ctx, None, &sig_local_recv),
        Some(str_ty)
    );
    assert_eq!(
        extension_receiver(&ctx, Some(calls[0]), &sig_local_recv),
        Some(str_ty)
    );

    // 3. Local with plain function type (no receiver) -> returns `None` immediately (does NOT fall back to `extended`).
    let sig_local_plain = make_kt_candidate(
        ResolvedName::Local(b_plain),
        "plainFn",
        vec![int_ty],
        unit_ty,
        KtCandidateOpts {
            extended: Some(int_ty),
            ..KtCandidateOpts::default()
        },
    );
    assert_eq!(extension_receiver(&ctx, None, &sig_local_plain), None);

    // 4. Local declared `Any` without smart cast -> falls back to `signature.extended`.
    let sig_local_any = make_kt_candidate(
        ResolvedName::Local(b_any),
        "anyVal",
        Vec::new(),
        unit_ty,
        KtCandidateOpts {
            extended: Some(int_ty),
            ..KtCandidateOpts::default()
        },
    );
    assert_eq!(extension_receiver(&ctx, None, &sig_local_any), Some(int_ty));

    // Narrow `anyVal` to `String.(Int) -> Unit` -> with `call: Some`, extracts narrowed receiver `String`;
    // with `call: None`, still reads declared `Any` and falls back to `extended`.
    ctx.refinements
        .narrow_target(&NarrowTarget::Local(b_any), Narrowing::IsType(recv_fn_ty));
    assert_eq!(
        extension_receiver(&ctx, Some(calls[2]), &sig_local_any),
        Some(str_ty)
    );
    assert_eq!(extension_receiver(&ctx, None, &sig_local_any), Some(int_ty));

    // 5. Captured local via `live_pcla_ancestors`: extracts receiver from captured function type
    // and supports call-site narrowing of a captured `Any`.
    let mut cap_bindings = FxHashMap::default();
    cap_bindings.insert(b_recv, recv_fn_ty);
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
    let sig_captured = make_kt_candidate(
        ResolvedName::Captured {
            owner: ctx.func,
            binding: b_recv,
        },
        "fnWithRecv",
        vec![int_ty],
        unit_ty,
        KtCandidateOpts::default(),
    );
    assert_eq!(
        extension_receiver(&ctx, Some(calls[0]), &sig_captured),
        Some(str_ty)
    );

    ctx.refinements.narrow_target(
        &NarrowTarget::Captured {
            owner: ctx.func,
            binding: b_any,
        },
        Narrowing::IsType(recv_fn_ty),
    );
    let sig_captured_any = make_kt_candidate(
        ResolvedName::Captured {
            owner: ctx.func,
            binding: b_any,
        },
        "anyVal",
        Vec::new(),
        unit_ty,
        KtCandidateOpts::default(),
    );
    assert_eq!(
        extension_receiver(&ctx, Some(calls[2]), &sig_captured_any),
        Some(str_ty)
    );
    assert_eq!(extension_receiver(&ctx, None, &sig_captured_any), None);
}
