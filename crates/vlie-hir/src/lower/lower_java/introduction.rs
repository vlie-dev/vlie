// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The pattern variables a Java boolean expression introduces when true and
//! when false (JLS 6.3.1), read off the lowered expression, and the scopes
//! lowering opens with them.
//!
//! The rules follow the operator alone: `a && b` introduces when true what
//! either operand does, `a || b` introduces when false what either operand
//! does, `!a` swaps `a`'s two sets, and parentheses, which lowering drops,
//! keep them. Every other expression, `a ? b : c` included, introduces
//! nothing.

use smallvec::SmallVec;
use smol_str::SmolStr;
use text_size::TextRange;

use super::LoweringCtx;
use crate::{BinaryOp, BindingId, Expr, ExprId, Pat, PatId, UnaryOp};

/// The bindings `expr` introduces when it is `when` (JLS 6.3.1).
pub(super) fn introduced_when<'db>(
    ctx: &LoweringCtx<'db>,
    expr: ExprId<'db>,
    when: bool,
) -> SmallVec<[BindingId<'db>; 4]> {
    let mut out = SmallVec::new();
    collect(ctx, expr, when, &mut out);
    out
}

fn collect<'db>(
    ctx: &LoweringCtx<'db>,
    expr: ExprId<'db>,
    when: bool,
    out: &mut SmallVec<[BindingId<'db>; 4]>,
) {
    let mut stack: SmallVec<[(ExprId<'db>, bool); 8]> = SmallVec::new();
    stack.push((expr, when));
    while let Some((expr, when)) = stack.pop() {
        match &ctx.exprs[expr] {
            Expr::TypeCheck {
                binding, pattern, ..
            } if when => {
                out.extend(*binding);
                if let Some(pattern) = pattern {
                    pattern_bindings(ctx, *pattern, out);
                }
            }
            Expr::UnaryOp {
                expr,
                op: UnaryOp::Not,
            } => stack.push((*expr, !when)),
            Expr::BinaryOp {
                lhs,
                rhs,
                op: BinaryOp::And,
            } if when => {
                stack.push((*rhs, true));
                stack.push((*lhs, true));
            }
            Expr::BinaryOp {
                lhs,
                rhs,
                op: BinaryOp::Or,
            } if !when => {
                stack.push((*rhs, false));
                stack.push((*lhs, false));
            }
            _ => {}
        }
    }
}

/// Records, for the operator at `at`, each name two of `pairs`' sets both
/// introduce, which JLS 6.3.1 makes a compile-time error for the sets it
/// pairs where neither set is in scope where the other is declared.
pub(super) fn record_conflicts<'db>(
    ctx: &mut LoweringCtx<'db>,
    at: TextRange,
    pairs: &[(&[BindingId<'db>], &[BindingId<'db>])],
) {
    let mut names: SmallVec<[SmolStr; 2]> = SmallVec::new();
    for (left, right) in pairs {
        for &l in *left {
            let name = &ctx.bindings[l].name;
            if right.iter().any(|&r| ctx.bindings[r].name == *name) && !names.contains(name) {
                names.push(name.clone());
            }
        }
    }
    for name in names {
        ctx.source_map
            .conflicting_pattern_variables
            .push((at, name));
    }
}

/// The bindings a record or type pattern declares, nested ones included.
fn pattern_bindings<'db>(
    ctx: &LoweringCtx<'db>,
    pat: PatId<'db>,
    out: &mut SmallVec<[BindingId<'db>; 4]>,
) {
    let mut stack: SmallVec<[PatId<'db>; 8]> = SmallVec::new();
    stack.push(pat);
    while let Some(pat) = stack.pop() {
        match &ctx.pats[pat] {
            Pat::Bind { binding, subpat } => {
                out.push(*binding);
                if let Some(sub) = subpat {
                    stack.push(*sub);
                }
            }
            Pat::TypeTest { binding, .. } => out.extend(*binding),
            Pat::Destructure { fields, .. } => {
                for &field in fields.iter().rev() {
                    stack.push(field);
                }
            }
            Pat::Or(alternatives) => {
                for &alternative in alternatives.iter().rev() {
                    stack.push(alternative);
                }
            }
            Pat::Missing | Pat::Wild | Pat::Literal(_) | Pat::Path(_) => {}
        }
    }
}
