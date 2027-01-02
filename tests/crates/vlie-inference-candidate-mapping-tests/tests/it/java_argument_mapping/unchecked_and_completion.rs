// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for [`applies_unchecked`], [`complete_unchecked_nested_calls`],
//! and [`invocation_type`].

use vlie_hir_queries::Expr;
use vlie_inference_candidate_mapping::java_argument_mapping::{
    Arguments, applies_unchecked, complete_unchecked_nested_calls, invocation_type,
};
use vlie_inference_context::context::Invocation;
use vlie_inference_context::state::{Joined, JoinedKind, JoinedLambda, LambdaResult};
use vlie_inference_receiver_lookup::java_invocation_parts::placeholder;
use vlie_name_resolution::ResolvedName;
use vlie_type_model::{InferTy, Nullability, Type, TypeArg};

use super::{ObjectRetypeWalk, applied1, java_db, make_nested_call, make_receiver_selection};
use crate::common::{
    StubWalk, applied_ty, context_for, find_all_exprs_sorted, find_expr, make_candidate,
    resolve_class,
};

#[test]
fn applies_unchecked_detects_premarked_invocation_flags() {
    let (db, sf) = java_db(
        "package p; class C { void m() { f(); g(); h(); } void f() {} void g() {} void h() {} }",
    );
    let mut ctx = context_for(db.db(), sf, 0, 0);
    let owner = resolve_class(db.db(), "p", "C");
    let str_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "java.lang", "String"),
        &[],
        Nullability::Unknown,
    );
    let calls = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Call { .. }));
    assert_eq!(calls.len(), 3);

    let empty = Arguments {
        formals: Vec::new(),
        pairs: Vec::new(),
        exprs: Vec::new(),
        positions: Vec::new(),
        joined: Vec::new(),
        exact: Vec::new(),
        pending: Vec::new(),
    };

    // Clean call returns false.
    assert!(!applies_unchecked(&ctx, calls[0], owner, &empty, &[], &[]));

    // 1. Flagged via `unchecked_reduction_invocations`.
    ctx.unchecked_reduction_invocations.insert(calls[0]);
    assert!(applies_unchecked(&ctx, calls[0], owner, &empty, &[], &[]));

    // 2. Flagged via `in_progress.invocations` with `unchecked_bound: true`.
    ctx.in_progress.invocations.insert(
        calls[1],
        Invocation {
            polymorphic_signature: false,
            member: (owner, 1),
            vararg_element: None,
            method_type_params: None,
            signature_parameters: None,
            signature_result: None,
            unchecked_args: Vec::new(),
            unchecked_bound: true,
        },
    );
    assert!(applies_unchecked(&ctx, calls[1], owner, &empty, &[], &[]));

    // 3. Flagged via `in_progress.invocations` with non-empty `unchecked_args`.
    ctx.in_progress.invocations.insert(
        calls[2],
        Invocation {
            polymorphic_signature: false,
            member: (owner, 2),
            vararg_element: None,
            method_type_params: None,
            signature_parameters: None,
            signature_result: None,
            unchecked_args: vec![(calls[2], str_ty)],
            unchecked_bound: false,
        },
    );
    assert!(applies_unchecked(&ctx, calls[2], owner, &empty, &[], &[]));
}

#[test]
fn applies_unchecked_checks_raw_argument_conversions_and_reifiable_exemptions() {
    let (db, sf) = java_db(
        "package p;\n\
         import java.util.*;\n\
         class C {\n\
             void m(List raw, List<String> typed) {\n\
                 accept(raw);\n\
                 accept(typed);\n\
             }\n\
             <T> void accept(List<T> xs) {}\n\
         }",
    );
    let ctx = context_for(db.db(), sf, 0, 0);
    let owner = resolve_class(db.db(), "p", "C");
    let list_tid = resolve_class(db.db(), "java.util", "List");
    let str_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "java.lang", "String"),
        &[],
        Nullability::Unknown,
    );
    let raw_list = applied_ty(db.db(), list_tid, &[], Nullability::Unknown);
    let list_of_str = applied1(db.db(), list_tid, TypeArg::Invariant(str_ty));
    let list_of_star = applied1(db.db(), list_tid, TypeArg::Star);
    let t0 = placeholder(db.db(), owner, 0);
    let list_of_t = applied1(db.db(), list_tid, TypeArg::Invariant(t0));
    let err_ty = Type::new_error(db.db());
    let call = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));

    // Raw `List` -> instantiated `List<String>` triggers unchecked conversion.
    let raw_args = Arguments {
        formals: vec![list_of_t],
        pairs: vec![(list_of_t, raw_list)],
        exprs: vec![call],
        positions: vec![0],
        joined: Vec::new(),
        exact: Vec::new(),
        pending: Vec::new(),
    };
    assert!(applies_unchecked(
        &ctx,
        call,
        owner,
        &raw_args,
        &[vec![]],
        &[str_ty],
    ));

    // Parameterized `List<String>` -> `List<String>` is clean.
    let typed_args = Arguments {
        formals: vec![list_of_t],
        pairs: vec![(list_of_t, list_of_str)],
        exprs: vec![call],
        positions: vec![0],
        joined: Vec::new(),
        exact: Vec::new(),
        pending: Vec::new(),
    };
    assert!(!applies_unchecked(
        &ctx,
        call,
        owner,
        &typed_args,
        &[vec![]],
        &[str_ty],
    ));

    // Raw `List` -> reifiable `List<?>` is exempt under JLS 5.1.9.
    let star_args = Arguments {
        formals: vec![list_of_star],
        pairs: vec![(list_of_star, raw_list)],
        exprs: vec![call],
        positions: vec![0],
        joined: Vec::new(),
        exact: Vec::new(),
        pending: Vec::new(),
    };
    assert!(!applies_unchecked(&ctx, call, owner, &star_args, &[], &[],));

    // Error argument is skipped (never triggers unchecked conversion).
    let err_args = Arguments {
        formals: vec![list_of_t],
        pairs: vec![(list_of_t, err_ty)],
        exprs: vec![call],
        positions: vec![0],
        joined: Vec::new(),
        exact: Vec::new(),
        pending: Vec::new(),
    };
    assert!(!applies_unchecked(
        &ctx,
        call,
        owner,
        &err_args,
        &[vec![]],
        &[str_ty],
    ));
}

#[test]
fn applies_unchecked_checks_declared_bound_met_only_unchecked() {
    let (db, sf) = java_db(
        "package p;\n\
         class RawComp implements Comparable {\n\
             public int compareTo(Object o) { return 0; }\n\
         }\n\
         class Holder<X> {}\n\
         class C {\n\
             <T extends Comparable<T>> void sort(Holder<T> h) {}\n\
             void m() { sort(null); }\n\
         }",
    );
    let owner = resolve_class(db.db(), "p", "C");
    let m_idx = crate::common::member_index_named(db.db(), owner, "m");
    let ctx = context_for(db.db(), sf, 2, m_idx);
    let raw_comp = applied_ty(
        db.db(),
        resolve_class(db.db(), "p", "RawComp"),
        &[],
        Nullability::Unknown,
    );
    let str_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "java.lang", "String"),
        &[],
        Nullability::Unknown,
    );
    let comp_tid = resolve_class(db.db(), "java.lang", "Comparable");
    let holder_tid = resolve_class(db.db(), "p", "Holder");
    let raw_comp_iface = applied_ty(db.db(), comp_tid, &[], Nullability::Unknown);
    let t0 = placeholder(db.db(), owner, 0);
    let comp_of_t = applied1(db.db(), comp_tid, TypeArg::Invariant(t0));
    let holder_of_t = applied1(db.db(), holder_tid, TypeArg::Invariant(t0));
    let call = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));

    // Passing `Holder<Comparable>` (raw `Comparable` inside) to `Holder<T>` where `T extends Comparable<T>`:
    // `T` solves to raw `Comparable`, which meets `Comparable<Comparable>` only via unchecked conversion.
    let holder_of_raw = applied1(db.db(), holder_tid, TypeArg::Invariant(raw_comp_iface));
    let raw_bound_args = Arguments {
        formals: vec![holder_of_t],
        pairs: vec![(holder_of_t, holder_of_raw)],
        exprs: vec![call],
        positions: vec![0],
        joined: Vec::new(),
        exact: Vec::new(),
        pending: Vec::new(),
    };
    assert!(applies_unchecked(
        &ctx,
        call,
        owner,
        &raw_bound_args,
        &[vec![comp_of_t]],
        &[raw_comp_iface],
    ));

    // Passing `Holder<String>` meets `Comparable<String>` cleanly -> false.
    let holder_of_str = applied1(db.db(), holder_tid, TypeArg::Invariant(str_ty));
    let clean_args = Arguments {
        formals: vec![holder_of_t],
        pairs: vec![(holder_of_t, holder_of_str)],
        exprs: vec![call],
        positions: vec![0],
        joined: Vec::new(),
        exact: Vec::new(),
        pending: Vec::new(),
    };
    assert!(!applies_unchecked(
        &ctx,
        call,
        owner,
        &clean_args,
        &[vec![comp_of_t]],
        &[str_ty],
    ));

    // Passing `Holder<RawComp>` where `RawComp` itself is not a raw class type and not a type var:
    // `mentions_raw_class_type` is false for `RawComp` (non-generic class), so fast path returns false.
    let holder_of_raw_comp = applied1(db.db(), holder_tid, TypeArg::Invariant(raw_comp));
    let non_raw_class_args = Arguments {
        formals: vec![holder_of_t],
        pairs: vec![(holder_of_t, holder_of_raw_comp)],
        exprs: vec![call],
        positions: vec![0],
        joined: Vec::new(),
        exact: Vec::new(),
        pending: Vec::new(),
    };
    assert!(!applies_unchecked(
        &ctx,
        call,
        owner,
        &non_raw_class_args,
        &[vec![comp_of_t]],
        &[raw_comp],
    ));
}

#[test]
fn complete_unchecked_nested_calls_replaces_direct_and_deep_calls_and_truncates_diags() {
    let (db, sf) = java_db(
        "package p;\n\
         class C {\n\
             void m() {\n\
                 a(); b(); c();\n\
             }\n\
             Object a() { return null; }\n\
             Object b() { return null; }\n\
             Object c() { return null; }\n\
         }",
    );
    let mut ctx = context_for(db.db(), sf, 0, 0);
    let owner = resolve_class(db.db(), "p", "C");
    let obj_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "java.lang", "Object"),
        &[],
        Nullability::Unknown,
    );
    let str_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "java.lang", "String"),
        &[],
        Nullability::Unknown,
    );
    let calls = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Call { .. }));
    assert_eq!(calls.len(), 3);

    let direct = make_nested_call(
        calls[0],
        owner,
        vec![vec![]],
        Vec::new(),
        Vec::new(),
        str_ty,
        Vec::new(),
    );
    let in_lambda = make_nested_call(
        calls[1],
        owner,
        vec![vec![]],
        Vec::new(),
        Vec::new(),
        str_ty,
        Vec::new(),
    );
    ctx.nested_calls.insert(calls[0], direct.clone());
    ctx.nested_calls.insert(calls[1], in_lambda.clone());
    ctx.in_progress.invocations.insert(
        calls[0],
        Invocation {
            polymorphic_signature: false,
            member: (owner, 1),
            vararg_element: None,
            method_type_params: None,
            signature_parameters: None,
            signature_result: None,
            unchecked_args: Vec::new(),
            unchecked_bound: false,
        },
    );

    let mut arguments = Arguments {
        formals: vec![obj_ty, obj_ty],
        pairs: vec![(obj_ty, str_ty), (obj_ty, str_ty)],
        exprs: vec![calls[0], calls[1]],
        positions: vec![0, 1],
        joined: vec![
            Joined {
                pair: 0,
                kind: JoinedKind::Call(Box::new(direct)),
            },
            Joined {
                pair: 1,
                kind: JoinedKind::Lambda(JoinedLambda {
                    params: None,
                    results: vec![LambdaResult::Call(Box::new(in_lambda))],
                }),
            },
        ],
        exact: Vec::new(),
        pending: Vec::new(),
    };

    // Empty slice does nothing and returns false.
    assert!(!complete_unchecked_nested_calls::<ObjectRetypeWalk>(
        &mut ctx,
        &mut arguments,
        &[],
    ));

    // Completing both `calls[0]` (direct) and `calls[1]` (inside lambda result) replaces both.
    let replaced = complete_unchecked_nested_calls::<ObjectRetypeWalk>(
        &mut ctx,
        &mut arguments,
        &[calls[0], calls[1]],
    );
    assert!(replaced);
    assert!(ctx.unchecked_reduction_invocations.contains(&calls[0]));
    assert!(ctx.unchecked_reduction_invocations.contains(&calls[1]));
    assert!(ctx.in_progress.invocations[&calls[0]].unchecked_bound);
    assert!(!ctx.nested_calls.contains_key(&calls[0]));
    assert!(!ctx.nested_calls.contains_key(&calls[1]));
    // Diagnostics pushed by `ObjectRetypeWalk::retype_poly_argument_in_place` were truncated.
    assert!(ctx.in_progress.diagnostics.is_empty());
    // Direct call was removed from `joined` and its pair updated to `obj_ty`.
    assert_eq!(arguments.pairs[0].1, obj_ty);
    assert_eq!(arguments.joined.len(), 1);
    assert_eq!(arguments.joined[0].pair, 1);
    // Lambda result call was replaced in place by `LambdaResult::Type(obj_ty)`.
    let JoinedKind::Lambda(lam) = &arguments.joined[0].kind else {
        panic!("expected remaining JoinedKind::Lambda");
    };
    assert!(matches!(lam.results[0], LambdaResult::Type(t) if t == obj_ty));
}

#[test]
fn complete_unchecked_nested_calls_handles_none_retype_and_missing_joined() {
    let (db, sf) = java_db(
        "package p;\n\
         class C {\n\
             void m() { a(); b(); }\n\
             Object a() { return null; }\n\
             Object b() { return null; }\n\
         }",
    );
    let mut ctx = context_for(db.db(), sf, 0, 0);
    let owner = resolve_class(db.db(), "p", "C");
    let str_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "java.lang", "String"),
        &[],
        Nullability::Unknown,
    );
    let calls = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Call { .. }));

    let nested = make_nested_call(
        calls[0],
        owner,
        vec![vec![]],
        Vec::new(),
        Vec::new(),
        str_ty,
        Vec::new(),
    );
    ctx.nested_calls.insert(calls[0], nested.clone());

    let mut arguments = Arguments {
        formals: vec![str_ty],
        pairs: vec![(str_ty, str_ty)],
        exprs: vec![calls[0]],
        positions: vec![0],
        joined: vec![Joined {
            pair: 0,
            kind: JoinedKind::Call(Box::new(nested)),
        }],
        exact: Vec::new(),
        pending: Vec::new(),
    };

    // StubWalk returns None from retype_poly_argument_in_place -> marks unchecked & removes from
    // `nested_calls`, but does NOT replace in `arguments.joined` and returns false.
    let replaced_stub =
        complete_unchecked_nested_calls::<StubWalk>(&mut ctx, &mut arguments, &[calls[0]]);
    assert!(!replaced_stub);
    assert!(ctx.unchecked_reduction_invocations.contains(&calls[0]));
    assert!(!ctx.nested_calls.contains_key(&calls[0]));
    assert_eq!(arguments.joined.len(), 1);

    // Target call not present in `arguments.joined` -> returns false even with `ObjectRetypeWalk`.
    let replaced_missing =
        complete_unchecked_nested_calls::<ObjectRetypeWalk>(&mut ctx, &mut arguments, &[calls[1]]);
    assert!(!replaced_missing);
    assert!(ctx.unchecked_reduction_invocations.contains(&calls[1]));
    assert_eq!(arguments.joined.len(), 1);

    // Mixed slice `[missing, present]` returns true when at least one succeeds.
    let replaced_mixed = complete_unchecked_nested_calls::<ObjectRetypeWalk>(
        &mut ctx,
        &mut arguments,
        &[calls[1], calls[0]],
    );
    assert!(replaced_mixed);
    assert!(arguments.joined.is_empty());
}

#[test]
fn invocation_type_respects_recorded_receiver_selection_decided_and_undecided() {
    let (db, sf) = java_db(
        "package p;\n\
         class C {\n\
             void m(String s) {\n\
                 s.length();\n\
                 s.toString();\n\
                 s.hashCode();\n\
             }\n\
         }",
    );
    let mut ctx = context_for(db.db(), sf, 0, 0);
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let str_ty = applied_ty(db.db(), str_tid, &[], Nullability::Unknown);
    let int_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "java.lang", "Integer"),
        &[],
        Nullability::Unknown,
    );
    let calls = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Call { .. }));
    assert_eq!(calls.len(), 3);

    // 1. No receiver selection recorded -> returns `typed` unchanged.
    assert_eq!(
        invocation_type(&ctx, calls[0], InferTy::Resolved(str_ty)),
        InferTy::Resolved(str_ty)
    );

    // 2. Decided receiver selection (`undecided == false`) -> returns `typed` unchanged.
    let cand_decided = make_candidate(
        ResolvedName::Member {
            owner: str_tid,
            member_index: 0,
        },
        "toString",
        Vec::new(),
        str_ty,
    );
    ctx.receiver_selections.insert(
        calls[1],
        make_receiver_selection(str_ty, cand_decided, false),
    );
    assert_eq!(
        invocation_type(&ctx, calls[1], InferTy::Resolved(str_ty)),
        InferTy::Resolved(str_ty)
    );

    // 3. Undecided receiver selection (`undecided == true`) -> returns error type.
    let cand_undecided = make_candidate(
        ResolvedName::Member {
            owner: str_tid,
            member_index: 0,
        },
        "hashCode",
        Vec::new(),
        int_ty,
    );
    ctx.receiver_selections.insert(
        calls[2],
        make_receiver_selection(str_ty, cand_undecided, true),
    );
    assert_eq!(
        invocation_type(&ctx, calls[2], InferTy::Resolved(int_ty)),
        InferTy::Resolved(Type::new_error(db.db()))
    );
}
