// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Explicit receivers whose type is a postponed variable.

use rustc_hash::FxHashSet;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::ExprId;
use vlie_inference_constraints::{Bound, BoundSource};
use vlie_salsa::Db;
use vlie_type_model::{InferTy, InferVarFlavour, InferVarId, Type, TypeKind};

use crate::context::InferenceContext;

/// The builder-inference receiver variable exposed directly by `ty`,
/// unwrapping definitely non-null intersections, platform (`Flexible`) types
/// from Java generics (such as `E!` substituted with a builder variable), and
/// transparent type aliases.
pub(super) fn receiver_variable<'db>(db: &'db dyn Db, ty: Type<'db>) -> Option<InferVarId> {
    let mut work = vec![ty];
    let mut visited = FxHashSet::default();
    while let Some(ty) = work.pop() {
        if !visited.insert(ty) {
            continue;
        }
        match ty.kind(db) {
            TypeKind::InferVar {
                id,
                flavour: InferVarFlavour::BuilderReceiver,
            } => return Some(*id),
            TypeKind::Intersection(parts) => work.extend(parts.iter().rev().copied()),
            TypeKind::Flexible { lower, upper } => work.extend([*upper, *lower]),
            _ => {}
        }
    }
    None
}

/// K2 considers an unfixed builder variable exposed directly by an explicit
/// receiver illegal; a selected callable on such a receiver receives K2's
/// `TypeVariableAsExplicitReceiver` diagnostic at the receiver source.
pub fn unfixed_explicit_receiver<'db>(
    ctx: &InferenceContext<'db>,
    receiver: ExprId<'db>,
) -> Option<rowan::TextRange> {
    if crate::utils::is_java(ctx) {
        return None;
    }
    let InferTy::Resolved(ty) = ctx.receiver_ty(receiver) else {
        return None;
    };
    receiver_variable(ctx.db, ty)?;
    let range = ctx.expr_diagnostic_range(receiver);
    (!range.is_empty()).then_some(range)
}

/// Report stub receiver.
pub fn report_stub_receiver(ctx: &mut InferenceContext<'_>, range: rowan::TextRange) {
    let kind = DiagnosticKind::KBuilderInferenceStubReceiverEscapes;
    if !ctx
        .in_progress
        .diagnostics
        .iter()
        .any(|d| d.kind == kind && d.range == range)
    {
        ctx.in_progress
            .diagnostics
            .push(Diagnostic::new(kind, range));
    }
}

/// Semi-fix an explicit receiver at the point where its members are needed.
/// A successful fixation contributes an equality to all later body calls.
pub fn semi_fix_receiver<'db>(ctx: &mut InferenceContext<'db>, receiver: ExprId<'db>) {
    if crate::utils::is_java(ctx) {
        return;
    }
    let InferTy::Resolved(ty) = ctx.expr_ty(receiver) else {
        return;
    };
    let Some(id) = receiver_variable(ctx.db, ty) else {
        return;
    };
    if ctx.pcla.input_representative(id).is_some() {
        return;
    }
    // K2 semi-fixes only a variable with a proper constraint, not the type
    // arguments of an already nominal receiver.
    let Some((fixed, _)) = ctx.pcla.callback_input_type(ctx.db, id) else {
        return;
    };
    crate::utils::record_postponed_bindings(
        ctx,
        receiver,
        vec![(id, Bound::equal(fixed, BoundSource::Receiver))],
    );
    ctx.pcla.complete(&[(id, fixed)]);
    let fixed = ctx.pcla.substitute_fixed(ctx.db, ty);
    ctx.in_progress
        .record_expr(receiver, InferTy::Resolved(fixed));
}
