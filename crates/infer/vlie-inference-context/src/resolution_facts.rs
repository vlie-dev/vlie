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
use vlie_declaration_types::DeclKind;
use vlie_hir_queries::{ExprId, FunctionLoc, local_class_item};
use vlie_item_tree::ClassKind;
use vlie_salsa::{Db, DeclOrigin, TypeId, WellKnownType};
use vlie_type_hierarchy::{expand_java_upper_bounds, nominal_type_is_readable};
use vlie_type_model::{PrimitiveType, Type, TypeKind};
use vlie_type_relations::castability::boxed_primitive_of;

use crate::context::InferenceContext;

/// Whether a resolved selector type makes its Java `switch` statement enhanced
/// (JLS 14.11.2, JLS 5.1.8).
///
/// Legacy constant `switch` statements accept `char`, `byte`, `short`, `int`,
/// direct `String`, direct enum types, and reference, type-variable, captured,
/// or intersection selectors convertible by unboxing conversion to `char`,
/// `byte`, `short`, or `int`. Every other resolved selector type makes the
/// `switch` enhanced, whereas unresolved, cyclic, or erroneous types return
/// `false` so recovery never drops the fall-through edge past the `switch`.
pub fn selector_type_is_enhanced<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    mut ty: Type<'db>,
) -> bool {
    while let TypeKind::Flexible { lower, .. } = ty.kind(db) {
        ty = *lower;
    }
    if ty.has_error(db) {
        return false;
    }
    match ty.kind(db) {
        TypeKind::Primitive(p) => !matches!(
            p,
            PrimitiveType::Char | PrimitiveType::Byte | PrimitiveType::Short | PrimitiveType::Int
        ),
        TypeKind::Array(_) => true,
        TypeKind::Applied { base, .. } => {
            if is_legacy_box(db, *base) || base.fqn(db).is(WellKnownType::JavaLangString) {
                return false;
            }
            nominal_class_is_non_enum(db, view, *base)
        }
        TypeKind::TypeParam { .. } | TypeKind::Captured { .. } | TypeKind::Intersection(_) => {
            let Some(leaves) = expand_java_upper_bounds(db, view, ty) else {
                return false;
            };
            leaves.into_iter().all(|leaf| match leaf.kind(db) {
                TypeKind::Applied { base, .. } => !is_legacy_box(db, *base),
                TypeKind::Array(_) => true,
                _ => false,
            })
        }
        _ => false,
    }
}

fn is_legacy_box(db: &dyn Db, base: TypeId<'_>) -> bool {
    matches!(
        boxed_primitive_of(db, base),
        Some(PrimitiveType::Char | PrimitiveType::Byte | PrimitiveType::Short | PrimitiveType::Int)
    )
}

fn nominal_class_is_non_enum<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    base: TypeId<'db>,
) -> bool {
    if !nominal_type_is_readable(db, view, base) {
        return false;
    }
    match base.origin(db) {
        DeclOrigin::Anonymous { .. } => true,
        DeclOrigin::Local { .. } => {
            local_class_item(db, base).is_some_and(|item| item.kind != ClassKind::Enum)
        }
        DeclOrigin::Source(_) | DeclOrigin::Bytecode => {
            vlie_declaration_index::type_decl_in(db, view, base).kind(db) != DeclKind::Enum
        }
        _ => false,
    }
}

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
    infer
        .expr_types
        .get(*scrutinee)
        .is_some_and(|ty| selector_type_is_enhanced(db, view, ty))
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
            return selector_type_is_enhanced(db, self.ctx.view, resolved);
        }
        switch_is_enhanced_in(
            db,
            func,
            switch,
            vlie_inference_interface::body_inference_hooks::inference_cyclic(db, func).as_ref(),
        )
    }
}
