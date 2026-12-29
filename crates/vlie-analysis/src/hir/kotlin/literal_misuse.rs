// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The kotlinc warnings on a call whose arguments are literals:
//! `DIVISION_BY_ZERO` (K32001), `EMPTY_RANGE` (K32002) and
//! `TRIM_MARGIN_BLANK_PREFIX` (K32003), as kotlinc 2.4.20 reports them.
//!
//! kotlinc reads only literal operands, so a `val` that holds zero, or a
//! prefix held in a variable, is no finding. Each check reads the literal
//! values the lowering kept, a signed integer literal counting as one
//! literal, and reports the whole expression. A division or margin call
//! counts only when kotlinc's own function is the callee, never a function
//! of the same name a program declares.

use std::cmp::Ordering;

use vlie_common::{Diagnostic, DiagnosticKind};
use vlie_hir::{BinaryOp, DefKind, Expr, ExprId, HirNode, Literal, LiteralKind, UnaryOp};
use vlie_resolve::ConventionName;
use vlie_types::{PrimitiveType, TypeKind};

use crate::hir::{HirCheck, HirContext, HirVisitor};

/// A literal operand's value, as kotlinc compares it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Operand {
    /// An integer literal of any width or signedness.
    Integer(i128),
    Float(f32),
    Double(f64),
    Char(u16),
}

impl Operand {
    /// The order of two operands of one kind, `None` for two kinds.
    fn compare(self, other: Self) -> Option<Ordering> {
        match (self, other) {
            (Self::Integer(a), Self::Integer(b)) => Some(a.cmp(&b)),
            (Self::Float(a), Self::Float(b)) => Some(a.total_cmp(&b)),
            (Self::Double(a), Self::Double(b)) => Some(a.total_cmp(&b)),
            (Self::Char(a), Self::Char(b)) => Some(a.cmp(&b)),
            _ => None,
        }
    }

    /// Whether the literal is a zero of any numeric kind.
    fn is_zero(self) -> bool {
        match self {
            Self::Integer(v) => v == 0,
            Self::Float(v) => v == 0.0,
            Self::Double(v) => v == 0.0,
            Self::Char(_) => false,
        }
    }
}

/// The literal `id` is, or an integer literal under a unary `-` or `+`,
/// which kotlinc reads as one literal.
fn operand<'db>(cx: &HirContext<'_, 'db>, id: ExprId<'db>) -> Option<Operand> {
    match cx.expr(id) {
        Expr::Literal(Literal { kind }) => match kind {
            LiteralKind::Int(v) | LiteralKind::Long(v) => Some(Operand::Integer((*v).into())),
            LiteralKind::UInt(v) | LiteralKind::ULong(v) => Some(Operand::Integer((*v).into())),
            LiteralKind::Float(v) => Some(Operand::Float(*v)),
            LiteralKind::Double(v) => Some(Operand::Double(*v)),
            LiteralKind::Char(c) => Some(Operand::Char(*c)),
            _ => None,
        },
        Expr::UnaryOp { expr, op } if matches!(op, UnaryOp::Neg | UnaryOp::Plus) => {
            let Expr::Literal(Literal { kind }) = cx.expr(*expr) else {
                return None;
            };
            match kind {
                LiteralKind::Int(v) | LiteralKind::Long(v) => {
                    let v = i128::from(*v);
                    Some(Operand::Integer(if *op == UnaryOp::Neg { -v } else { v }))
                }
                LiteralKind::Float(v) => {
                    Some(Operand::Float(if *op == UnaryOp::Neg { -*v } else { *v }))
                }
                LiteralKind::Double(v) => {
                    Some(Operand::Double(if *op == UnaryOp::Neg { -*v } else { *v }))
                }
                _ => None,
            }
        }
        _ => None,
    }
}

/// The single argument of a call, `None` for any other count.
fn sole_argument<'db>(args: &[ExprId<'db>]) -> Option<ExprId<'db>> {
    match args {
        [only] => Some(*only),
        _ => None,
    }
}

/// The `kotlin` classes whose `div` kotlinc checks.
const NUMBER_CLASSES: [&str; 10] = [
    "Byte", "Short", "Int", "Long", "Float", "Double", "UByte", "UShort", "UInt", "ULong",
];

/// Declares a check that reports one kind, with the visitor it runs.
macro_rules! check {
    ($check:ident, $visitor:ident, $name:literal, $kind:expr) => {
        pub(in crate::hir) struct $check;

        impl HirCheck for $check {
            fn name(&self) -> &'static str {
                $name
            }

            fn codes(&self) -> &'static [DiagnosticKind] {
                &[$kind]
            }

            fn visitor(&self) -> Box<dyn HirVisitor> {
                Box::new($visitor)
            }
        }

        struct $visitor;
    };
}

check!(
    DivisionByZero,
    DivisionVisitor,
    "kotlin-division-by-zero",
    DiagnosticKind::KDivisionByZero
);
check!(
    EmptyRange,
    RangeVisitor,
    "kotlin-empty-range",
    DiagnosticKind::KEmptyRange
);
check!(
    TrimMarginBlankPrefix,
    TrimMarginVisitor,
    "kotlin-trim-margin-blank-prefix",
    DiagnosticKind::KTrimMarginBlankPrefix
);

/// The call a node stands for, with the node a diagnostic about it is
/// reported at. A safe call reports its whole expression, which the call
/// inside it has no source range for.
fn call_site<'a, 'db>(
    cx: &HirContext<'a, 'db>,
    id: ExprId<'db>,
) -> Option<(ExprId<'db>, ExprId<'db>)> {
    match cx.expr(id) {
        Expr::SafeCall { call, .. } => Some((*call, id)),
        Expr::Call { .. } => cx.expr_range(id).map(|_| (id, id)),
        _ => None,
    }
}

/// Pushes `kind` over the whole expression `at`, unless it has no source.
fn report<'db>(
    kind: DiagnosticKind,
    cx: &HirContext<'_, 'db>,
    at: ExprId<'db>,
    out: &mut Vec<Diagnostic>,
) {
    if let Some(range) = cx.expr_range(at).filter(|range| !range.is_empty()) {
        out.push(Diagnostic::new(kind, range));
    }
}

/// Whether `ty` is a `kotlin` number class or the primitive it compiles to.
fn is_number_type<'db>(cx: &HirContext<'_, 'db>, ty: vlie_types::Type<'db>) -> bool {
    match ty.kind(cx.db()) {
        TypeKind::Primitive(p) => matches!(
            p,
            PrimitiveType::Byte
                | PrimitiveType::Short
                | PrimitiveType::Int
                | PrimitiveType::Long
                | PrimitiveType::Float
                | PrimitiveType::Double
        ),
        TypeKind::Applied { base, .. } => {
            let fqn = base.fqn(cx.db());
            fqn.package.as_str() == "kotlin"
                && matches!(fqn.class_path.as_ref(), [class] if NUMBER_CLASSES.contains(&class.as_str()))
        }
        _ => false,
    }
}

/// Whether `expr` has a `kotlin` number type, the type whose `div` kotlinc
/// checks.
fn has_number_type<'db>(cx: &HirContext<'_, 'db>, expr: ExprId<'db>) -> bool {
    cx.type_of(expr).is_some_and(|ty| is_number_type(cx, ty))
}

/// Whether the call `id`, written without a receiver, resolved to a member
/// of a `kotlin` number class, as `div(0)` does inside `with(1) { }`.
fn resolves_to_number_member<'db>(cx: &HirContext<'_, 'db>, id: ExprId<'db>) -> bool {
    let Some(def) = cx.call_resolution(id) else {
        return false;
    };
    let DefKind::Function(member) = def.kind else {
        return false;
    };
    let fqn = member.owner.fqn(cx.db());
    fqn.package.as_str() == "kotlin"
        && matches!(fqn.class_path.as_ref(), [class] if NUMBER_CLASSES.contains(&class.as_str()))
}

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
        let (at, divisor, on_number) = match cx.expr(id) {
            Expr::BinaryOp {
                lhs,
                rhs,
                op: BinaryOp::Div,
            } => (id, *rhs, has_number_type(cx, *lhs)),
            Expr::CompoundAssign {
                target,
                value,
                op: BinaryOp::Div,
            } => (id, *value, has_number_type(cx, *target)),
            Expr::Call { .. } | Expr::SafeCall { .. } => {
                let Some((call, at)) = call_site(cx, id) else {
                    return;
                };
                let Expr::Call {
                    receiver,
                    method_name,
                    args,
                    ..
                } = cx.expr(call)
                else {
                    return;
                };
                if ConventionName::from_name(method_name) != Some(ConventionName::Div) {
                    return;
                }
                let Some(divisor) = sole_argument(args) else {
                    return;
                };
                let on_number = match receiver {
                    Some(receiver) => has_number_type(cx, *receiver),
                    None => resolves_to_number_member(cx, call),
                };
                (at, divisor, on_number)
            }
            _ => return,
        };
        if on_number && operand(cx, divisor).is_some_and(Operand::is_zero) {
            report(DiagnosticKind::KDivisionByZero, cx, at, out);
        }
    }

    fn finish(&mut self, _cx: &HirContext<'_, '_>, _out: &mut Vec<Diagnostic>) {
        vlie_common::counters::record_check(DiagnosticKind::KDivisionByZero);
    }
}

impl HirVisitor for RangeVisitor {
    fn enter<'db>(
        &mut self,
        node: HirNode<'db>,
        cx: &HirContext<'_, 'db>,
        out: &mut Vec<Diagnostic>,
    ) {
        let HirNode::Expr(id) = node else {
            return;
        };
        let Some((call, at)) = call_site(cx, id) else {
            return;
        };
        let Expr::Call {
            receiver: Some(from),
            method_name,
            args,
            ..
        } = cx.expr(call)
        else {
            return;
        };
        let Some(to) = sole_argument(args) else {
            return;
        };
        let (Some(from), Some(to)) = (operand(cx, *from), operand(cx, to)) else {
            return;
        };
        let Some(order) = from.compare(to) else {
            return;
        };
        let empty = match ConventionName::from_name(method_name) {
            Some(ConventionName::RangeTo) => order == Ordering::Greater,
            Some(ConventionName::RangeUntil) => order != Ordering::Less,
            _ => match method_name.as_str() {
                "downTo" if is_stdlib_range(cx, call) => order == Ordering::Less,
                "until" if is_stdlib_range(cx, call) => order != Ordering::Less,
                _ => false,
            },
        };
        if empty {
            report(DiagnosticKind::KEmptyRange, cx, at, out);
        }
    }

    fn finish(&mut self, _cx: &HirContext<'_, '_>, _out: &mut Vec<Diagnostic>) {
        vlie_common::counters::record_check(DiagnosticKind::KEmptyRange);
    }
}

impl HirVisitor for TrimMarginVisitor {
    fn enter<'db>(
        &mut self,
        node: HirNode<'db>,
        cx: &HirContext<'_, 'db>,
        out: &mut Vec<Diagnostic>,
    ) {
        let HirNode::Expr(id) = node else {
            return;
        };
        let Some((call, at)) = call_site(cx, id) else {
            return;
        };
        let Expr::Call {
            method_name, args, ..
        } = cx.expr(call)
        else {
            return;
        };
        if method_name != "trimMargin" || !resolves_to_kotlin_text(cx, call) {
            return;
        }
        let Some(prefix) = sole_argument(args).and_then(|arg| string_value(cx, arg)) else {
            return;
        };
        if prefix.chars().all(is_kotlin_whitespace) {
            report(DiagnosticKind::KTrimMarginBlankPrefix, cx, at, out);
        }
    }

    fn finish(&mut self, _cx: &HirContext<'_, '_>, _out: &mut Vec<Diagnostic>) {
        vlie_common::counters::record_check(DiagnosticKind::KTrimMarginBlankPrefix);
    }
}

/// Whether the call `id` is not resolved to a user-defined function outside
/// `kotlin` / `kotlin.ranges`.
fn is_stdlib_range<'db>(cx: &HirContext<'_, 'db>, id: ExprId<'db>) -> bool {
    let Some(def) = cx.call_resolution(id) else {
        return true;
    };
    let DefKind::Function(member) = def.kind else {
        return false;
    };
    matches!(
        member.owner.fqn(cx.db()).package.as_str(),
        "kotlin" | "kotlin.ranges"
    )
}

/// Whether the call `id` resolved to a function of the `kotlin.text`
/// package, where kotlinc's `trimMargin` lives.
fn resolves_to_kotlin_text<'db>(cx: &HirContext<'_, 'db>, id: ExprId<'db>) -> bool {
    let Some(def) = cx.call_resolution(id) else {
        return false;
    };
    let DefKind::Function(member) = def.kind else {
        return false;
    };
    member.owner.fqn(cx.db()).package.as_str() == "kotlin.text"
}

/// Kotlin's `Char.isWhitespace`: a Java whitespace character or a space
/// separator, so U+00A0 and U+001C are blank and U+0085 is not.
fn is_kotlin_whitespace(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{B}' | '\u{C}' | '\r' | '\u{1C}'..='\u{1F}'
            | ' ' | '\u{A0}' | '\u{1680}' | '\u{2000}'..='\u{200A}' | '\u{2028}'
            | '\u{2029}' | '\u{202F}' | '\u{205F}' | '\u{3000}'
    )
}

/// The characters of a string literal that holds no `$` template part.
fn string_value<'a, 'db>(cx: &HirContext<'a, 'db>, id: ExprId<'db>) -> Option<&'a str> {
    let Expr::StringConcat(parts) = cx.expr(id) else {
        return None;
    };
    match parts.as_ref() {
        [only] => match cx.expr(*only) {
            Expr::Literal(Literal {
                kind: LiteralKind::String(text),
            }) => text.as_str(),
            _ => None,
        },
        _ => None,
    }
}
