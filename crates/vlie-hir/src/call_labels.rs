// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The lambdas a call takes as arguments, and the labels that gives them.

use smol_str::SmolStr;

use crate::{Body, Expr, ExprId};

impl<'db> Body<'db> {
    /// The expression `expr` annotates, or `expr` itself when it has no
    /// annotation. Returns `None` if `expr` (or an inner target) is out of
    /// bounds of [`Body::exprs`] or forms an annotation cycle.
    pub fn unannotated(&self, mut expr: ExprId<'db>) -> Option<ExprId<'db>> {
        for _ in 0..self.exprs.len() {
            if (expr.into_raw().into_u32() as usize) >= self.exprs.len() {
                return None;
            }
            match &self.exprs[expr] {
                Expr::Annotated { expr: inner, .. } => expr = *inner,
                _ => return Some(expr),
            }
        }
        None
    }

    /// Each Kotlin lambda written with no `label@` that a call takes as an
    /// argument, with the name of the called function, which `return@name`
    /// leaves the lambda by. An operator that lowers to a call is included.
    pub fn call_argument_labels(&self) -> impl Iterator<Item = (ExprId<'db>, &SmolStr)> {
        self.exprs.iter().flat_map(move |(_, expr)| {
            let (args, name): (&[ExprId<'db>], _) = match expr {
                Expr::Call {
                    args, method_name, ..
                } => (args, Some(method_name)),
                _ => (&[], None),
            };
            args.iter().filter_map(move |&arg| {
                let inner = self.unannotated(arg)?;
                matches!(self.exprs[inner], Expr::Lambda { label: None, .. })
                    .then_some(inner)
                    .zip(name)
            })
        })
    }
}
