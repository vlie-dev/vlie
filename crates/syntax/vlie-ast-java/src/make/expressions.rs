// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Parentheses that keep an expression's tree in its destination.

use rowan::NodeOrToken;
use vlie_syntax_kind::SyntaxKind::{self, *};

use crate::{Expr, ParenExpr};
use vlie_parser_java::expressions::{PREFIX_BP, infix_binding_power};
use vlie_syntax::parser::AstNode;

use super::build;

/// Groups an expression.
pub fn parenthesized(expr: &Expr) -> ParenExpr {
    ParenExpr {
        syntax: build(PAREN_EXPR, |out| {
            out.token(L_PAREN, "(");
            out.child(expr);
            out.token(R_PAREN, ")");
        }),
    }
}

/// The destination expression operand slot.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ExpressionContext {
    /// Left operand of a Java infix operator.
    InfixLeft(SyntaxKind),
    /// Right operand of a Java infix operator.
    InfixRight(SyntaxKind),
    /// Unary operand, with its operator for token-boundary checks.
    Prefix(SyntaxKind),
    /// A cast operand, using the reference-cast grammar (JLS 15.16).
    /// A leading unary sign or pre-increment/decrement needs grouping.
    Cast,
    /// Receiver of a postfix operation.
    Postfix,
    /// Conditional middle branch or delimited expression.
    Delimited,
}

// An expression-bodied lambda at the right edge can absorb a following
// operator, including through an enclosing cast, conditional, binary or unary expression.
fn ends_in_lambda_body(expr: &Expr) -> bool {
    let mut node = expr.syntax().clone();
    loop {
        match node.kind() {
            LAMBDA_EXPR => return node.children().any(|child| Expr::can_cast(child.kind())),
            CAST_EXPR | TERNARY_EXPR | BINARY_EXPR | UNARY_EXPR => {
                let Some(child) = node
                    .children()
                    .last()
                    .filter(|child| Expr::can_cast(child.kind()))
                else {
                    return false;
                };
                node = child;
            }
            _ => return false,
        }
    }
}

/// Groups an operand when its precedence or associativity would change its tree.
pub fn parenthesize_if_needed(expr: &Expr, context: ExpressionContext) -> Expr {
    let binding = expr
        .syntax()
        .children_with_tokens()
        .filter_map(NodeOrToken::into_token)
        .find_map(|token| infix_binding_power(token.kind()));
    let (left, right) = match expr {
        Expr::LambdaExpr(_) | Expr::MethodRefExpr(_) => (0, 0),
        Expr::UnaryExpr(_) | Expr::CastExpr(_) => (PREFIX_BP, PREFIX_BP),
        Expr::BinaryExpr(_)
        | Expr::AssignExpr(_)
        | Expr::TernaryExpr(_)
        | Expr::InstanceofExpr(_) => binding.unwrap_or((0, 0)),
        _ => (u8::MAX, u8::MAX),
    };
    let first = expr
        .syntax()
        .descendants_with_tokens()
        .filter_map(NodeOrToken::into_token)
        .find(|token| !token.kind().is_trivia())
        .map(|token| token.kind());
    let needs = match context {
        ExpressionContext::InfixLeft(op) => {
            infix_binding_power(op).is_some_and(|(l, _)| l >= right || ends_in_lambda_body(expr))
        }
        ExpressionContext::InfixRight(op) => {
            infix_binding_power(op).is_some_and(|(_, r)| {
                // Assignment and conditional else branches admit lambdas.
                left < r
                    && !(matches!(expr, Expr::LambdaExpr(_) | Expr::MethodRefExpr(_)) && r <= 3)
            })
        }
        ExpressionContext::Prefix(op) => {
            left < PREFIX_BP
                || matches!(
                    (op, first),
                    (PLUS | PLUS_PLUS, Some(PLUS | PLUS_PLUS))
                        | (MINUS | MINUS_MINUS, Some(MINUS | MINUS_MINUS))
                )
        }
        ExpressionContext::Cast => {
            // A reference cast takes UnaryExpressionNotPlusMinus or LambdaExpression.
            (left < PREFIX_BP && !matches!(expr, Expr::LambdaExpr(_) | Expr::MethodRefExpr(_)))
                || matches!(first, Some(PLUS | MINUS | PLUS_PLUS | MINUS_MINUS))
        }
        ExpressionContext::Postfix => {
            left <= PREFIX_BP
                || matches!(
                    expr,
                    Expr::NewArrayExpr(_) | Expr::SwitchExpr(_) | Expr::PostfixExpr(_)
                )
        }
        ExpressionContext::Delimited => false,
    };
    if needs {
        Expr::ParenExpr(parenthesized(expr))
    } else {
        expr.clone()
    }
}
