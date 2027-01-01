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
use vlie_hir_queries::{ExprId, FunctionLoc};
use vlie_salsa::Db;

use crate::context::InferenceContext;

/// Whether `switch` in `func` is enhanced by its selector's inferred type in
/// `infer` (JLS 14.11.2).
pub fn switch_is_enhanced_in<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    switch: ExprId<'db>,
    infer: &vlie_hir_queries::InferenceResult<'db>,
) -> bool {
    let bwsm = vlie_hir_queries::function_body(db, func);
    let idx = u32::from(switch.into_raw()) as usize;
    if idx >= bwsm.body.exprs.len() {
        return false;
    }
    let vlie_hir_queries::Expr::Match { scrutinee, .. } = &bwsm.body.exprs[switch] else {
        return false;
    };
    let view = ClassViewKey::of_file(db, func.file(db));
    infer.expr_types.get(*scrutinee).is_some_and(|ty| {
        vlie_name_resolution::completion::selector_type_is_enhanced(
            db,
            view,
            ty.capture_upper_bound(db),
        )
    })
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
    pub fn new(ctx: &'a InferenceContext<'db>) -> Self {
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
            let idx = u32::from(switch.into_raw()) as usize;
            if idx >= self.ctx.bwsm.body.exprs.len() {
                return false;
            }
            let vlie_hir_queries::Expr::Match { scrutinee, .. } = &self.ctx.bwsm.body.exprs[switch]
            else {
                return false;
            };
            let Some(ty) = self.ctx.in_progress.expr_tys.get(*scrutinee) else {
                return false;
            };
            let Some(resolved) = self.ctx.table.peek_resolved(ty, db) else {
                return false;
            };
            return vlie_name_resolution::completion::selector_type_is_enhanced(
                db,
                self.ctx.view,
                resolved.capture_upper_bound(db),
            );
        }
        switch_is_enhanced_in(
            db,
            func,
            switch,
            vlie_inference_interface::body_inference_hooks::inference_cyclic(db, func).as_ref(),
        )
    }
}
