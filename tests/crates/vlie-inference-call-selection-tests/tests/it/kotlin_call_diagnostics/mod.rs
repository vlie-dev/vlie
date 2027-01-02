// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Isolated unit tests for `vlie_inference_call_selection::kotlin_call_diagnostics`.

use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_context::context::InferenceContext;
use vlie_inference_context::state::{Candidate, Site};
use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{Db, FileId, TestDb, TypeId};
use vlie_type_model::{InferTy, Nullability, Type, TypeArg};

use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, find_all_exprs_sorted,
    member_indices_named, resolve_class,
};

mod ambiguity;
mod argument_judgability;
mod arity_and_fallback_errors;
mod call_application;
mod choice;
mod named_and_spread_errors;
mod nullability_and_refused;

pub(super) fn kt_db() -> TestDb {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    db
}

pub(super) fn kt_ty<'db>(
    db: &'db dyn Db,
    pkg: &str,
    name: &str,
    nullability: Nullability,
) -> Type<'db> {
    applied_ty(db, resolve_class(db, pkg, name), &[], nullability)
}

pub(super) fn kt_generic_ty<'db>(
    db: &'db dyn Db,
    pkg: &str,
    name: &str,
    args: &[TypeArg<'db>],
    nullability: Nullability,
) -> Type<'db> {
    applied_ty(db, resolve_class(db, pkg, name), args, nullability)
}

pub(super) fn kt_int<'db>(db: &'db dyn Db) -> Type<'db> {
    kt_ty(db, "kotlin", "Int", Nullability::NotNull)
}

pub(super) fn kt_string<'db>(db: &'db dyn Db, nullability: Nullability) -> Type<'db> {
    kt_ty(db, "kotlin", "String", nullability)
}

pub(super) fn kt_any<'db>(db: &'db dyn Db, nullability: Nullability) -> Type<'db> {
    kt_ty(db, "kotlin", "Any", nullability)
}

pub(super) fn kt_unit<'db>(db: &'db dyn Db) -> Type<'db> {
    kt_ty(db, "kotlin", "Unit", Nullability::NotNull)
}

pub(super) fn top_fn_candidate<'db>(
    ctx: &InferenceContext<'db>,
    file: FileId,
    item_index: u32,
) -> Candidate<'db> {
    let name = ResolvedName::TopLevelFn { file, item_index };
    Candidate::of(ctx, &name, Site::Declared)
        .unwrap_or_else(|| panic!("expected top-level candidate at index {item_index}"))
}

pub(super) fn member_candidates<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    method_name: &str,
) -> Vec<Candidate<'db>> {
    member_indices_named(ctx.db, owner, method_name)
        .into_iter()
        .map(|member_index| {
            let name = ResolvedName::Member {
                owner,
                member_index,
            };
            Candidate::of(ctx, &name, Site::Declared).unwrap_or_else(|| {
                panic!("expected member candidate `{method_name}` at index {member_index}")
            })
        })
        .collect()
}

pub(super) fn find_calls_named<'db>(
    ctx: &InferenceContext<'db>,
    method_name: &str,
) -> Vec<(ExprId<'db>, Vec<ExprId<'db>>)> {
    find_all_exprs_sorted(
        ctx,
        |e| matches!(e, Expr::Call { method_name: m, .. } if m.as_str() == method_name),
    )
    .into_iter()
    .map(|call_id| {
        let args = match &ctx.bwsm.body.exprs[call_id] {
            Expr::Call { args, .. } => args.to_vec(),
            _ => unreachable!("filtered to Call"),
        };
        (call_id, args)
    })
    .collect()
}

pub(super) fn find_call_named<'db>(
    ctx: &InferenceContext<'db>,
    method_name: &str,
) -> (ExprId<'db>, Vec<ExprId<'db>>) {
    find_calls_named(ctx, method_name)
        .into_iter()
        .next()
        .unwrap_or_else(|| panic!("expected call named `{method_name}`"))
}

pub(super) fn diag_kinds(ctx: &InferenceContext<'_>) -> Vec<DiagnosticKind> {
    ctx.in_progress.diagnostics.iter().map(|d| d.kind).collect()
}

pub(super) fn record_arg_tys<'db>(
    ctx: &mut InferenceContext<'db>,
    args: &[ExprId<'db>],
    tys: &[InferTy<'db>],
) {
    for (&arg, ty) in args.iter().zip(tys.iter()) {
        ctx.in_progress.record_expr(arg, ty.clone());
    }
}
