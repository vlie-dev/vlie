// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `DivisionByConstantZero` (J32002): an integral `/` or `%`, or `/=` or
//! `%=`, whose divisor is a constant expression equal to zero, which throws
//! `ArithmeticException` whenever it runs (JLS 15.17.2, 15.17.3). javac
//! reports it in its `divzero` category, off by default.
//!
//! The operation's inferred type decides whether the division is integral,
//! and the constant evaluator whether the divisor is a constant zero.

use vlie_common::{Diagnostic, DiagnosticKind};
use vlie_hir::{BinaryOp, Expr, ExprId, HirNode};
use vlie_types::constant::Constant;
use vlie_types::{PrimitiveType, TypeKind};

use super::{HirCheck, HirContext, HirVisitor};

const KIND: DiagnosticKind = DiagnosticKind::DivisionByConstantZero;

/// The J32002 check.
pub(super) struct DivisionByZero;

impl HirCheck for DivisionByZero {
    fn name(&self) -> &'static str {
        "division-by-constant-zero"
    }

    fn kinds(&self) -> &'static [DiagnosticKind] {
        &[KIND]
    }

    fn visitor(&self) -> Box<dyn HirVisitor> {
        Box::new(DivisionVisitor)
    }
}

struct DivisionVisitor;

impl HirVisitor for DivisionVisitor {
    fn enter<'db>(
        &mut self,
        node: HirNode<'db>,
        cx: &HirContext<'_, 'db>,
        out: &mut Vec<Diagnostic>,
    ) {
        let HirNode::Expr(id) = node else {
            return;
        };
        // The expression whose type decides whether the division is
        // integral: the operation's own, or a compound assignment's target.
        let (typed, divisor) = match cx.expr(id) {
            Expr::BinaryOp {
                rhs,
                op: BinaryOp::Div | BinaryOp::Mod,
                ..
            } => (id, *rhs),
            Expr::CompoundAssign {
                target,
                value,
                op: BinaryOp::Div | BinaryOp::Mod,
            } => (*target, *value),
            _ => return,
        };
        let constants = vlie_resolve::constant::body_constants(cx.db(), cx.func());
        let zero = matches!(
            constants.get(divisor),
            Some(
                Constant::Int(0)
                    | Constant::Long(0)
                    | Constant::Short(0)
                    | Constant::Byte(0)
                    | Constant::Char(0)
            )
        );
        if !zero || !is_integral(cx, typed) {
            return;
        }
        // The body drops the parentheses around the divisor, which javac
        // reports at its `(`.
        let at = match cx
            .source_map()
            .parenthesized_range_at(&divisor, vlie_hir::body_base_offset(cx.db(), cx.func()))
        {
            Some(parenthesized) => parenthesized,
            None => cx.expr_diagnostic_range(divisor),
        };
        if at.is_empty() {
            return;
        }
        out.push(Diagnostic::new(KIND, at));
    }

    fn finish(&mut self, _cx: &HirContext<'_, '_>, _out: &mut Vec<Diagnostic>) {
        // One run of the check per body (REQ-3915).
        vlie_common::counters::record_check(KIND);
    }
}

/// Whether `expr`'s inferred type is an integral primitive. An operation on a
/// box is typed by its unboxed operand, so a boxed divisor needs no case here.
fn is_integral<'db>(cx: &HirContext<'_, 'db>, expr: ExprId<'db>) -> bool {
    cx.inference().expr_types.get(expr).is_some_and(|ty| {
        matches!(
            ty.kind(cx.db()),
            TypeKind::Primitive(
                PrimitiveType::Int
                    | PrimitiveType::Long
                    | PrimitiveType::Short
                    | PrimitiveType::Byte
                    | PrimitiveType::Char
            )
        )
    })
}
