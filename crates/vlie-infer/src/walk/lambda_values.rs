// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Whether anything uses the value a Kotlin lambda gives.

use vlie_def::TypeRef;
use vlie_hir::{Expr, ExprId};
use vlie_salsa::TypeId;
use vlie_types::{Nullability, Type, TypeArg, TypeKind};

use crate::context::InferenceContext;

/// Record that the call `expr` constructs the interface `tid`, so its
/// argument, when it is a lambda, implements the interface's method.
pub(super) fn record_interface_construction<'db>(
    ctx: &mut InferenceContext<'db>,
    expr: ExprId<'db>,
    tid: TypeId<'db>,
    args: &[ExprId<'db>],
    type_args: &[TypeRef],
) {
    let &[arg] = args else {
        return;
    };
    let lambda = ctx.bwsm.body.unannotated(arg);
    if !matches!(ctx.bwsm.body.exprs[lambda], Expr::Lambda { .. }) {
        return;
    }
    let at = ctx.expr_position(expr);
    let args = type_args
        .iter()
        .map(|arg| TypeArg::Invariant(super::resolve::resolve_type_ref_in_body_scope(ctx, arg, at)))
        .collect();
    let interface = Type::new(
        ctx.db,
        TypeKind::Applied {
            base: tid,
            args,
            outer: None,
        },
        Nullability::NotNull,
    );
    ctx.constructed_interfaces.insert(lambda, interface);
}

impl<'db> InferenceContext<'db> {
    /// The Kotlin lambdas, typed as `expr_types` has them, whose function
    /// type or functional interface returns no value.
    pub(crate) fn discarded_lambda_values(
        &self,
        expr_types: &[Option<Type<'db>>],
    ) -> Vec<ExprId<'db>> {
        if super::flow::is_java(self) {
            return Vec::new();
        }
        let gives_unit = |ty: Type<'db>| {
            let ret = match ty.kind(self.db) {
                TypeKind::Function { ret, .. } => Some(*ret),
                _ => super::func::extract_sam_signature(ty, self).map(|(_, ret)| ret),
            };
            ret.is_some_and(|ret| crate::kotlin_view::is_unit(self.db, ret))
        };
        self.bwsm
            .body
            .exprs
            .iter()
            .filter(|(_, expr)| matches!(expr, Expr::Lambda { .. }))
            .filter_map(|(id, _)| {
                let slot = id.into_raw().into_u32() as usize;
                let own = expr_types.get(slot).copied().flatten();
                // A constructed interface does not type its lambda, whose
                // own type then keeps the value the interface discards.
                let constructed = self.constructed_interfaces.get(&id).copied();
                own.into_iter()
                    .chain(constructed)
                    .any(gives_unit)
                    .then_some(id)
            })
            .collect()
    }
}
