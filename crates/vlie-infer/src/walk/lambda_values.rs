// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Whether anything uses the value a Kotlin lambda gives.

use vlie_hir::{Expr, ExprId};
use vlie_types::{Type, TypeKind};

use crate::context::InferenceContext;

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
            ret.is_some_and(|ret| crate::kotlin_view::is_unit(self.db, self.view, ret))
        };
        self.bwsm
            .body
            .exprs
            .iter()
            .filter(|(_, expr)| matches!(expr, Expr::Lambda { .. }))
            .filter_map(|(id, _)| {
                let slot = id.into_raw().into_u32() as usize;
                let own = expr_types.get(slot).copied().flatten();
                own.is_some_and(gives_unit).then_some(id)
            })
            .collect()
    }
}
