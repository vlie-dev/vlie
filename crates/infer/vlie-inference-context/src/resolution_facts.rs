// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Inference-supplied [`vlie_name_resolution::ResolutionFacts`] helpers and live walk
//! provider.
//!
//! [`crate::resolution_facts::WalkFacts`] serves the body walk inside
//! [`crate::context::InferenceContext`], reading selector types already
//! inferred in lexical order for the current body (avoiding any Salsa
//! query cycle) and delegating enclosing creating bodies to
//! `inference_cyclic`.
//! [`crate::resolution_facts::switch_is_enhanced_in`] backs both the
//! live walk provider and the `vlie_inference_bodies::InferredFacts` adapter
//! without calling the `inference` dispatcher from inside the
//! inference graph.

use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::{Body, Expr, ExprId, FunctionLoc, InferenceResult};
use vlie_salsa::Db;
use vlie_type_model::Type;

use crate::context::InferenceContext;

/// Whether `switch` in `func` is enhanced by its selector's inferred type in
/// `infer` (JLS 14.11.2).
pub fn switch_is_enhanced_in<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    switch: ExprId<'db>,
    infer: &InferenceResult<'db>,
) -> bool {
    let view = ClassViewKey::of_file(db, func.file(db));
    selector_of(&vlie_hir_queries::function_body(db, func).body, switch)
        .and_then(|selector| infer.expr_types.get(selector))
        .is_some_and(|ty| is_enhanced_by(db, view, ty))
}

/// The selector of the `switch` of `body`, `None` for an expression that is
/// no switch of it.
fn selector_of<'db>(body: &Body<'db>, switch: ExprId<'db>) -> Option<ExprId<'db>> {
    let index = u32::from(switch.into_raw()) as usize;
    if index >= body.exprs.len() {
        return None;
    }
    match &body.exprs[switch] {
        Expr::Match { scrutinee, .. } => Some(*scrutinee),
        _ => None,
    }
}

/// Whether a selector of type `ty` makes its switch enhanced. A captured type
/// is read as its upper bound.
fn is_enhanced_by<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, ty: Type<'db>) -> bool {
    vlie_name_resolution::completion::selector_type_is_enhanced(
        db,
        view,
        ty.capture_upper_bound(db),
    )
}

/// Live [`vlie_name_resolution::ResolutionFacts`] during an active inference walk.
///
/// For `ctx.func` itself, `switch_is_enhanced` inspects the selector types
/// already recorded in `ctx.in_progress.expr_tys` (every switch inside an `if`
/// or loop is inferred in lexical order before any statement after it), so
/// name resolution never re-enters `inference(db, ctx.func)`. For an enclosing
/// creating body (captured locals in a local or anonymous class), it reads the
/// creating body's `inference_cyclic`.
#[derive(Copy, Clone)]
pub struct WalkFacts<'a, 'db> {
    ctx: &'a InferenceContext<'db>,
}

impl<'a, 'db> WalkFacts<'a, 'db> {
    pub(crate) fn new(ctx: &'a InferenceContext<'db>) -> Self {
        Self { ctx }
    }
}

impl<'db> vlie_name_resolution::ResolutionFacts<'db> for WalkFacts<'_, 'db> {
    fn switch_is_enhanced(
        &self,
        db: &'db dyn Db,
        func: FunctionLoc<'db>,
        switch: ExprId<'db>,
    ) -> bool {
        if func == self.ctx.func {
            return selector_of(&self.ctx.bwsm.body, switch)
                .and_then(|selector| self.ctx.in_progress.expr_tys.get(selector))
                .and_then(|ty| self.ctx.table.peek_resolved(ty, db))
                .is_some_and(|ty| is_enhanced_by(db, self.ctx.view, ty));
        }
        switch_is_enhanced_in(
            db,
            func,
            switch,
            vlie_inference_interface::body_inference_hooks::inference_cyclic(db, func).as_ref(),
        )
    }
}
