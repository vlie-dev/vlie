// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Isolated unit tests for `vlie_inference_call_selection::unstable_smartcast`.

use smallvec::smallvec;
use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{BindingId, Expr, ExprId};
use vlie_inference_context::context::{
    InferenceContext, PendingLocalSmartcast, SmartcastDemand, UnstableSmartcast, UnstableTypeTest,
};
use vlie_inference_context::refinements::LocalRead;
use vlie_inference_context::state::{Candidate, Site};
use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{Db, FileId, TestDb};
use vlie_type_model::{InferTy, Nullability, Type, TypeArg};

use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, find_all_exprs_sorted, resolve_class,
};

mod declared_copied_asserted;
mod edge_cases;
mod search_and_arguments;
mod state_and_results;
mod target_and_receivers;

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

pub(super) fn kt_int<'db>(db: &'db dyn Db, nullability: Nullability) -> Type<'db> {
    kt_ty(db, "kotlin", "Int", nullability)
}

pub(super) fn kt_string<'db>(db: &'db dyn Db, nullability: Nullability) -> Type<'db> {
    kt_ty(db, "kotlin", "String", nullability)
}

pub(super) fn kt_any<'db>(db: &'db dyn Db, nullability: Nullability) -> Type<'db> {
    kt_ty(db, "kotlin", "Any", nullability)
}

pub(super) fn kt_char_seq<'db>(db: &'db dyn Db, nullability: Nullability) -> Type<'db> {
    kt_ty(db, "java.lang", "CharSequence", nullability)
}

pub(super) fn member_cast<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    kind: DiagnosticKind,
    declared: Type<'db>,
    narrowed_label: &str,
    prop_name: &str,
) -> UnstableSmartcast<'db> {
    UnstableSmartcast {
        declared,
        report: Diagnostic::with_args(
            kind,
            ctx.expr_diagnostic_range(expr),
            [SmolStr::new(narrowed_label), SmolStr::new(prop_name)],
        ),
    }
}

pub(super) fn insert_member_cast<'db>(
    ctx: &mut InferenceContext<'db>,
    expr: ExprId<'db>,
    kind: DiagnosticKind,
    declared: Type<'db>,
    narrowed: Type<'db>,
    prop_name: &str,
) {
    let label = ctx.type_printer().display_type(narrowed);
    let cast = member_cast(ctx, expr, kind, declared, &label, prop_name);
    ctx.in_progress
        .record_expr(expr, InferTy::Resolved(narrowed));
    ctx.in_progress.unstable_smartcasts.insert(expr, cast);
    ctx.smart_casts.insert(expr);
    if ctx.record_lowering_facts {
        ctx.smart_cast_declared_types
            .insert(expr, (declared, narrowed));
    }
}

pub(super) fn make_pending_local<'db>(
    ctx: &InferenceContext<'db>,
    read_expr: ExprId<'db>,
    binding: BindingId<'db>,
    kind: DiagnosticKind,
    declared: Type<'db>,
    narrowed: Type<'db>,
) -> PendingLocalSmartcast<'db> {
    let read = LocalRead {
        body: ctx.func,
        expr: read_expr,
        scope: ctx.bwsm.scopes.scope_of(read_expr),
        at: ctx.expr_diagnostic_range(read_expr).start(),
        narrowed: Some(narrowed),
    };
    PendingLocalSmartcast {
        read_expr,
        owner: ctx.func,
        binding,
        read,
        kind,
        declared,
        narrowed,
        recorded_smart_cast: true,
        suppress_diagnostic: false,
    }
}

pub(super) fn insert_pending_local<'db>(
    ctx: &mut InferenceContext<'db>,
    read_expr: ExprId<'db>,
    binding: BindingId<'db>,
    kind: DiagnosticKind,
    declared: Type<'db>,
    narrowed: Type<'db>,
) {
    let pending = make_pending_local(ctx, read_expr, binding, kind, declared, narrowed);
    ctx.in_progress
        .record_expr(read_expr, InferTy::Resolved(narrowed));
    ctx.in_progress
        .pending_local_smartcasts
        .insert(read_expr, pending);
    ctx.smart_casts.insert(read_expr);
    if ctx.record_lowering_facts {
        ctx.smart_cast_declared_types
            .insert(read_expr, (declared, narrowed));
    }
}

pub(super) fn insert_member_type_test<'db>(
    ctx: &mut InferenceContext<'db>,
    expr: ExprId<'db>,
    kind: DiagnosticKind,
    declared: Type<'db>,
    narrowed: Type<'db>,
    prop_name: &str,
) {
    let label = ctx.type_printer().display_type(narrowed);
    let cast = member_cast(ctx, expr, kind, declared, &label, prop_name);
    ctx.in_progress
        .record_expr(expr, InferTy::Resolved(declared));
    ctx.in_progress.unstable_type_tests.insert(
        expr,
        UnstableTypeTest {
            narrowed,
            demands: smallvec![SmartcastDemand::Member(cast)],
        },
    );
}

pub(super) fn find_binding_named<'db>(ctx: &InferenceContext<'db>, name: &str) -> BindingId<'db> {
    ctx.bwsm
        .body
        .bindings
        .iter()
        .find_map(|(id, b)| (b.name.as_str() == name).then_some(id))
        .unwrap_or_else(|| panic!("expected binding `{name}`"))
}

pub(super) fn find_local_reads_named<'db>(
    ctx: &InferenceContext<'db>,
    name: &str,
) -> Vec<ExprId<'db>> {
    let binding = find_binding_named(ctx, name);
    let mut found: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, _)| {
            (ctx.resolve_local(id) == Some(binding) && !ctx.is_assignment_target(id)).then_some(id)
        })
        .collect();
    found.sort_by_key(|&id| ctx.expr_diagnostic_range(id).start());
    found
}

pub(super) fn find_lambdas<'db>(ctx: &InferenceContext<'db>) -> Vec<ExprId<'db>> {
    find_all_exprs_sorted(ctx, |e| matches!(e, Expr::Lambda { .. }))
}

pub(super) fn find_assignments<'db>(ctx: &InferenceContext<'db>) -> Vec<ExprId<'db>> {
    find_all_exprs_sorted(ctx, |e| matches!(e, Expr::Assign { .. }))
}

pub(super) fn find_call_named<'db>(
    ctx: &InferenceContext<'db>,
    method_name: &str,
) -> (ExprId<'db>, Vec<ExprId<'db>>) {
    let call = find_all_exprs_sorted(
        ctx,
        |e| matches!(e, Expr::Call { method_name: m, .. } if m.as_str() == method_name),
    )
    .into_iter()
    .next()
    .unwrap_or_else(|| panic!("expected call named `{method_name}`"));
    let args = match &ctx.bwsm.body.exprs[call] {
        Expr::Call { args, .. } => args.to_vec(),
        _ => unreachable!("filtered to Call"),
    };
    (call, args)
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
