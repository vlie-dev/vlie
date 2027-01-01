// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The lambdas a call takes as arguments, the labels that gives them, and the
//! function literal a `return` leaves.

use smol_str::SmolStr;
use vlie_syntax_kind::SyntaxKind;

use crate::{Body, BodyWithSourceMap, Expr, ExprId, LabelId};

/// How a `return` written in a function literal leaves it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReturnScope {
    /// A Java lambda, which every `return` in it leaves.
    JavaLambda,
    /// A Kotlin anonymous or local function (`fun() { ... }` or
    /// `fun name() { ... }`): a `return` without a label or with the `label@`
    /// it is written under leaves it, and no `return` leaves a literal around
    /// it.
    KotlinFunction {
        /// The `label@` it is written under.
        label: Option<LabelId>,
    },
    /// A Kotlin lambda (`{ ... }`): only a `return@label` leaves it.
    KotlinLambda {
        /// The `label@` it is written under, which takes the place of the
        /// called function's name.
        label: Option<LabelId>,
        /// The name of the function it is an argument of
        /// ([`Body::call_argument_labels`]).
        call_label: Option<SmolStr>,
    },
}

impl<'db> BodyWithSourceMap<'db> {
    /// Whether the Kotlin function literal `literal` is written as a local
    /// `fun` or a `fun` expression, not as a lambda.
    pub fn is_function_expression(&self, literal: ExprId<'db>) -> bool {
        self.source_map.is_local_fun(&literal)
            || ((literal.into_raw().into_u32() as usize) < self.body.exprs.len()
                && matches!(
                    self.body.exprs[literal],
                    Expr::Lambda {
                        signature: Some(_),
                        ..
                    }
                ))
            || self
                .source_map
                .expr_map_back
                .get(literal)
                .and_then(|ptr| ptr.as_ref())
                .is_some_and(|ptr| {
                    matches!(
                        ptr.kind,
                        SyntaxKind::KT_ANONYMOUS_FUN_EXPR | SyntaxKind::KT_FUN_DECL
                    )
                })
    }

    /// How a `return` leaves the Kotlin function literal `literal`, an
    /// argument of the function `call_label` names.
    pub fn kotlin_return_scope(
        &self,
        literal: ExprId<'db>,
        call_label: Option<&SmolStr>,
    ) -> ReturnScope {
        let label = match self.body.exprs[literal] {
            Expr::Lambda { label, .. } => label,
            _ => None,
        };
        if self.is_function_expression(literal) {
            ReturnScope::KotlinFunction { label }
        } else {
            ReturnScope::KotlinLambda {
                label,
                call_label: call_label.filter(|_| label.is_none()).cloned(),
            }
        }
    }

    /// The index in `scopes`, the function literals around the `return`
    /// expression `ret` from the outermost in, of the one it leaves. `None`
    /// when it leaves the function the body is of.
    pub fn returned_scope<'s>(
        &self,
        ret: ExprId<'db>,
        scopes: impl DoubleEndedIterator<Item = &'s ReturnScope> + ExactSizeIterator,
    ) -> Option<usize> {
        let target = match self.body.exprs[ret] {
            Expr::Return { target, .. } => target,
            _ => None,
        };
        let name = match target {
            Some(label) => Some(self.body.labels[label].name.as_str()),
            None => (self.source_map.unresolved_jump_labels.get(&ret)).map(SmolStr::as_str),
        };
        for (index, scope) in scopes.enumerate().rev() {
            let leaves = match scope {
                ReturnScope::JavaLambda => name.is_none(),
                ReturnScope::KotlinFunction { label } => {
                    name.is_none() || (label.is_some() && *label == target)
                }
                ReturnScope::KotlinLambda {
                    label: Some(label), ..
                } => target == Some(*label),
                ReturnScope::KotlinLambda {
                    label: None,
                    call_label,
                } => name.is_some() && call_label.as_deref() == name,
            };
            if leaves {
                return Some(index);
            }
            // A `return@` can't cross the boundary of a function.
            if !matches!(scope, ReturnScope::KotlinLambda { .. }) {
                return None;
            }
        }
        None
    }
}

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
