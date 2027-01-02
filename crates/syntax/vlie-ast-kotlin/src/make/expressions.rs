// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::iter;

use vlie_syntax_kind::SyntaxKind::{self, *};

use crate::{
    KtBlock, KtCallExpr, KtExpr, KtJumpExpr, KtLabeledExpr, KtLambdaExpr, KtLambdaParam,
    KtParenExpr, KtStatement, KtStringTemplateExpr, KtType, KtValueArg, KtWhenCondition,
    KtWhenEntry, KtWhenExpr,
};
use vlie_parser_kotlin::expressions::{is_expr_start, operator_binding_power};
use vlie_syntax::parser::{AstNode, SyntaxNode, SyntaxToken};

use super::{Builder, Identifier, build};

/// Builds an explicitly grouped expression.
#[must_use]
pub fn parenthesized(expr: &KtExpr) -> KtParenExpr {
    KtParenExpr {
        syntax: build(KT_PAREN_EXPR, |out| {
            out.token(L_PAREN, "(");
            out.child(expr);
            out.token(R_PAREN, ")");
        }),
    }
}

/// The position of a substituted expression relative to an enclosing operator.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ExpressionContext {
    /// An expression bounded by delimiters, such as a sole value argument.
    Delimited,
    /// The left operand of an infix token. Use `IDENT` for a named infix
    /// call, `KT_IN_KW` for `!in` and `KT_IS_KW` for `!is`.
    InfixLeft(SyntaxKind),
    /// The right operand of an infix token. Operator kinds follow `InfixLeft`.
    InfixRight(SyntaxKind),
    /// The operand immediately after a unary operator token.
    Prefix(SyntaxKind),
    /// The receiver or callee immediately before a postfix suffix.
    Postfix,
}

/// Groups an expression when the destination would otherwise rebind its
/// operators or consume its body. Existing parentheses are retained.
#[must_use]
pub fn parenthesize_if_needed(expr: &KtExpr, context: ExpressionContext) -> KtExpr {
    if needs_parentheses(expr, context) {
        KtExpr::KtParenExpr(parenthesized(expr))
    } else {
        expr.clone()
    }
}

fn needs_parentheses(expr: &KtExpr, context: ExpressionContext) -> bool {
    use ExpressionContext::*;

    let kind = expr.syntax().kind();
    if context == Delimited || kind == KT_PAREN_EXPR {
        return false;
    }

    // These expressions may take the operator into their own operand or body.
    if matches!(
        kind,
        KT_IF_EXPR | KT_JUMP_EXPR | KT_SPREAD_EXPR | KT_ANONYMOUS_FUN_EXPR
    ) {
        return true;
    }

    let infix = expression_binding_power(expr);
    match context {
        Delimited => false,
        InfixLeft(operator) => {
            let Some((left, _, _)) = operator_binding_power(operator) else {
                return true;
            };
            // A type on the right of a cast/check can take '<' as the
            // opening token of a generic type argument list.
            infix.is_some_and(|(own_left, _)| own_left < left)
                || rightmost_operands(expr).any(|node| match node.kind() {
                    KT_AS_EXPR | KT_IS_EXPR => operator == LT,
                    // A closing angle can complete a speculative type-argument
                    // list starting at an earlier less-than comparison.
                    KT_BINARY_EXPR => {
                        operator == GT && direct_tokens(&node).any(|token| token.kind() == LT)
                    }
                    KT_IF_EXPR | KT_SPREAD_EXPR => true,
                    KT_ANNOTATED_EXPR => annotation_has_line_break(&node),
                    KT_JUMP_EXPR => {
                        node.children().any(|child| KtExpr::can_cast(child.kind()))
                            || (is_expr_start(operator)
                                && direct_tokens(&node).any(|token| token.kind() == KT_RETURN_KW))
                    }
                    KT_ANONYMOUS_FUN_EXPR => direct_tokens(&node).any(|token| token.kind() == EQ),
                    _ => false,
                })
        }
        InfixRight(operator) => {
            let Some((_, right, _)) = operator_binding_power(operator) else {
                return true;
            };
            infix.is_some_and(|(own_left, _)| own_left < right)
        }
        Prefix(operator) => infix.is_some() || prefix_tokens_merge(operator, expr),
        Postfix => {
            infix.is_some()
                || matches!(
                    kind,
                    KT_UNARY_EXPR
                        | KT_LAMBDA_EXPR
                        | KT_ANNOTATED_EXPR
                        | KT_LABELED_EXPR
                        | KT_CALLABLE_REF
                )
        }
    }
}

// A newline between an annotation and its operand makes the parser read a
// full expression, which can consume a following infix operator.
fn annotation_has_line_break(node: &SyntaxNode) -> bool {
    let Some(operand) = node
        .last_child()
        .filter(|child| KtExpr::can_cast(child.kind()))
    else {
        return false;
    };
    direct_tokens(node).any(|token| token.kind().is_trivia() && token.text().contains(['\n', '\r']))
        || operand
            .descendants_with_tokens()
            .filter_map(rowan::NodeOrToken::into_token)
            .take_while(|token| token.kind().is_trivia())
            .any(|token| token.text().contains(['\n', '\r']))
}

fn expression_binding_power(expr: &KtExpr) -> Option<(u8, u8)> {
    let operator = match expr.syntax().kind() {
        KT_AS_EXPR => KT_AS_KW,
        KT_IS_EXPR => KT_IS_KW,
        KT_IN_EXPR => KT_IN_KW,
        KT_ELVIS_EXPR => ELVIS,
        KT_INFIX_EXPR => IDENT,
        KT_RANGE_EXPR => RANGE,
        KT_BINARY_EXPR => expr
            .syntax()
            .children_with_tokens()
            .filter_map(rowan::NodeOrToken::into_token)
            .map(|token| token.kind())
            .find(|kind| operator_binding_power(*kind).is_some())?,
        _ => return None,
    };
    operator_binding_power(operator).map(|(left, right, _)| (left, right))
}

// Operators added on the right can reach past the enclosing operators into
// a terminal if branch, jump value, or expression body. Delimited nodes end
// the walk because they already protect the expression inside.
fn rightmost_operands(expr: &KtExpr) -> impl Iterator<Item = SyntaxNode> {
    iter::successors(Some(expr.syntax().clone()), |node| match node.kind() {
        KT_BINARY_EXPR
        | KT_IN_EXPR
        | KT_ELVIS_EXPR
        | KT_INFIX_EXPR
        | KT_RANGE_EXPR
        | KT_UNARY_EXPR
        | KT_LABELED_EXPR
        | KT_ANNOTATED_EXPR
        | KT_SPREAD_EXPR
        | KT_IF_EXPR
        | KT_JUMP_EXPR
        | KT_ANONYMOUS_FUN_EXPR => node.last_child(),
        _ => None,
    })
}

fn direct_tokens(node: &SyntaxNode) -> impl Iterator<Item = SyntaxToken> {
    node.children_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
}

fn prefix_tokens_merge(operator: SyntaxKind, expr: &KtExpr) -> bool {
    first_token(expr).is_some_and(|token| match operator {
        PLUS => token.text().starts_with('+'),
        MINUS => token.text().starts_with('-'),
        BANG => token.text().starts_with('!'),
        _ => false,
    })
}

fn first_token(expr: &KtExpr) -> Option<SyntaxToken> {
    expr.syntax()
        .descendants_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .find(|token| !token.kind().is_trivia())
}

/// Builds a named lambda parameter with an optional type annotation.
#[must_use]
pub fn lambda_parameter(name: &Identifier, type_: Option<&KtType>) -> KtLambdaParam {
    KtLambdaParam {
        syntax: build(KT_LAMBDA_PARAM, |out| {
            out.name(KT_NAME, name);
            if let Some(type_) = type_ {
                out.annotation(type_);
            }
        }),
    }
}

/// Builds a lambda with statements. `None` uses implicit parameters, while an
/// empty explicit list emits an arrow and declares zero parameters.
#[must_use]
pub fn lambda(parameters: Option<&[KtLambdaParam]>, statements: &[KtStatement]) -> KtLambdaExpr {
    KtLambdaExpr {
        syntax: build(KT_LAMBDA_EXPR, |out| {
            out.token(L_BRACE, "{");
            if let Some(parameters) = parameters {
                out.space();
                out.node(KT_LAMBDA_PARAM_LIST, |out| out.comma_list(parameters));
                out.space();
                out.token(ARROW, "->");
            }
            out.node(KT_BLOCK, |out| {
                if !statements.is_empty() {
                    out.space();
                    out.separated(statements, (SEMICOLON, ";"), Builder::child);
                }
            });
            if parameters.is_some() || !statements.is_empty() {
                out.space();
            }
            out.token(R_BRACE, "}");
        }),
    }
}

/// Builds a lambda that can be the target of an explicit labeled return.
#[must_use]
pub fn labeled_lambda(label: &Identifier, lambda: &KtLambdaExpr) -> KtLabeledExpr {
    KtLabeledExpr {
        syntax: build(KT_LABELED_EXPR, |out| {
            out.name(KT_NAME, label);
            out.token(AT, "@");
            out.space();
            out.child(lambda);
        }),
    }
}

/// A plain or explicitly labeled lambda following a call's value arguments.
#[derive(Copy, Clone, Debug)]
pub enum TrailingLambda<'a> {
    /// A lambda literal.
    Plain(&'a KtLambdaExpr),
    /// A labeled lambda such as the result of [`labeled_lambda`].
    Labeled(&'a KtLabeledExpr),
}

/// Builds a positional or named value argument.
#[must_use]
pub fn value_argument(name: Option<&Identifier>, expr: &KtExpr) -> KtValueArg {
    KtValueArg {
        syntax: build(KT_VALUE_ARG, |out| {
            if let Some(name) = name {
                out.name(KT_NAME_REF, name);
                out.equals();
            }
            out.child(expr);
        }),
    }
}

/// Builds a call. Omit the argument list to use trailing-lambda-only syntax.
/// Without a trailing lambda an empty argument list is always emitted.
#[must_use]
pub fn call(
    callee: &KtExpr,
    arguments: Option<&[KtValueArg]>,
    trailing: Option<TrailingLambda<'_>>,
) -> KtCallExpr {
    let needs_boundary = has_implicit_qualified_call(callee)
        || (arguments.is_none() && trailing.is_some() && has_trailing_lambda(callee));
    let callee = if needs_boundary {
        KtExpr::KtParenExpr(parenthesized(callee))
    } else {
        parenthesize_if_needed(callee, ExpressionContext::Postfix)
    };
    let syntax = build(KT_CALL_EXPR, |out| {
        let arguments = arguments.or_else(|| trailing.is_none().then_some([].as_slice()));
        if let Some(arguments) = arguments {
            let value_call = |out: &mut Builder| {
                out.child(&callee);
                out.node(KT_VALUE_ARG_LIST, |out| {
                    out.token(L_PAREN, "(");
                    out.comma_list(arguments);
                    out.token(R_PAREN, ")");
                });
            };
            if trailing.is_some() {
                out.node(KT_CALL_EXPR, value_call);
            } else {
                value_call(out);
            }
        } else {
            out.child(&callee);
        }

        if let Some(trailing) = trailing {
            out.space();
            match trailing {
                TrailingLambda::Plain(lambda) => out.child(lambda),
                TrailingLambda::Labeled(lambda) => out.child(lambda),
            }
        }
    });
    KtCallExpr { syntax }
}

// A qualified generic call with no value arguments has an empty outer call
// wrapper. A suffix immediately after the type arguments takes over that
// wrapper, so group the reused expression to preserve it.
fn has_implicit_qualified_call(expr: &KtExpr) -> bool {
    if expr.syntax().kind() != KT_CALL_EXPR {
        return false;
    }
    let mut children = expr.syntax().children();
    let Some(inner) = children.next() else {
        return false;
    };
    children.next().is_none()
        && inner.kind() == KT_CALL_EXPR
        && inner.children().any(|node| node.kind() == KT_TYPE_ARG_LIST)
        && inner
            .first_child()
            .is_some_and(|node| matches!(node.kind(), KT_DOT_EXPR | KT_SAFE_ACCESS_EXPR))
}

fn has_trailing_lambda(expr: &KtExpr) -> bool {
    expr.syntax().kind() == KT_CALL_EXPR
        && expr.syntax().children().skip(1).any(|node| {
            matches!(
                node.kind(),
                KT_LAMBDA_EXPR | KT_LABELED_EXPR | KT_ANNOTATED_EXPR
            )
        })
}

/// One condition in a `when` branch.
#[derive(Copy, Clone, Debug)]
pub enum WhenCondition<'a> {
    /// A value or boolean expression.
    Expression(&'a KtExpr),
    /// An `is` check against a type.
    Is(&'a KtType),
    /// A negated `is` check.
    IsNot(&'a KtType),
    /// An `in` check against a range or collection.
    In(&'a KtExpr),
    /// A negated `in` check.
    NotIn(&'a KtExpr),
}

/// Builds a `when` condition, including subject-relative type or membership checks.
#[must_use]
pub fn when_condition(condition: WhenCondition<'_>) -> KtWhenCondition {
    KtWhenCondition {
        syntax: build(KT_WHEN_CONDITION, |out| match condition {
            WhenCondition::Expression(expr) => before_when_arrow(out, expr),
            WhenCondition::Is(type_) | WhenCondition::IsNot(type_) => {
                if matches!(condition, WhenCondition::IsNot(_)) {
                    out.token(BANG, "!");
                }
                out.token(KT_IS_KW, "is");
                out.space();
                out.syntax(&when_test_type(type_));
            }
            WhenCondition::In(expr) | WhenCondition::NotIn(expr) => {
                if matches!(condition, WhenCondition::NotIn(_)) {
                    out.token(BANG, "!");
                }
                out.token(KT_IN_KW, "in");
                out.space();
                before_when_arrow(out, expr);
            }
        }),
    }
}

// A parenthesized type can take the entry arrow as part of a function type.
// Preserve modifiers and comments on parentheses that need a separator.
fn when_test_type(type_: &KtType) -> SyntaxNode {
    let mut node = type_.syntax().clone();
    while node.kind() == KT_PAREN_TYPE
        && direct_tokens(&node)
            .all(|token| matches!(token.kind(), L_PAREN | R_PAREN | WHITESPACE | NEWLINE))
        && let Some(inner) = node
            .first_child()
            .filter(|child| KtType::can_cast(child.kind()))
    {
        node = inner;
    }
    node
}

fn before_when_arrow(out: &mut Builder, expr: &KtExpr) {
    if rightmost_operands(expr).any(|node| {
        matches!(node.kind(), KT_AS_EXPR | KT_IS_EXPR)
            && node
                .last_token()
                .is_some_and(|token| token.kind() == R_PAREN)
    }) {
        out.child(&parenthesized(expr));
    } else {
        out.child(expr);
    }
}

/// The pattern or fallback of a `when` entry.
#[derive(Copy, Clone, Debug)]
pub enum WhenBranch<'a> {
    /// The first condition and any comma-separated alternatives.
    Cases(&'a KtWhenCondition, &'a [KtWhenCondition]),
    /// The fallback branch.
    Else,
}

/// The syntax after a `when` entry's arrow.
#[derive(Copy, Clone, Debug)]
pub enum WhenBody<'a> {
    /// A result expression. Brace-leading expressions are grouped.
    Expression(&'a KtExpr),
    /// A statement block.
    Block(&'a KtBlock),
}

/// Builds a `when` entry with an optional guard.
#[must_use]
pub fn when_entry(
    branch: WhenBranch<'_>,
    guard: Option<&KtExpr>,
    body: WhenBody<'_>,
) -> KtWhenEntry {
    KtWhenEntry {
        syntax: build(KT_WHEN_ENTRY, |out| {
            match branch {
                WhenBranch::Else => out.token(KT_ELSE_KW, "else"),
                WhenBranch::Cases(first, rest) => {
                    out.separated(iter::once(first).chain(rest), (COMMA, ","), Builder::child);
                    let last = rest.last().unwrap_or(first).syntax();
                    if guard.is_none()
                        && last
                            .last_child()
                            .is_some_and(|node| KtType::can_cast(node.kind()))
                        && last
                            .last_token()
                            .is_some_and(|token| token.kind() == R_PAREN)
                    {
                        out.token(COMMA, ",");
                    }
                }
            }
            if let Some(guard) = guard {
                out.space();
                out.node(KT_WHEN_GUARD, |out| {
                    out.token(KT_IF_KW, "if");
                    out.space();
                    before_when_arrow(out, guard);
                });
            }
            out.space();
            out.token(ARROW, "->");
            out.space();
            match body {
                WhenBody::Expression(expr) => {
                    if first_token(expr).is_some_and(|token| matches!(token.kind(), L_BRACE | AT)) {
                        out.child(&parenthesized(expr));
                    } else {
                        out.child(expr);
                    }
                }
                WhenBody::Block(block) => out.child(block),
            }
        }),
    }
}

/// Builds a subject-based or subjectless `when` with ordered entries.
#[must_use]
pub fn when_expr(subject: Option<&KtExpr>, entries: &[KtWhenEntry]) -> KtWhenExpr {
    KtWhenExpr {
        syntax: build(KT_WHEN_EXPR, |out| {
            out.token(KT_WHEN_KW, "when");
            if let Some(subject) = subject {
                out.space();
                out.node(KT_WHEN_SUBJECT, |out| {
                    out.token(L_PAREN, "(");
                    out.child(subject);
                    out.token(R_PAREN, ")");
                });
            }
            out.space();
            out.token(L_BRACE, "{");
            if !entries.is_empty() {
                out.space();
                out.separated(entries, (SEMICOLON, ";"), Builder::child);
                out.space();
            }
            out.token(R_BRACE, "}");
        }),
    }
}

/// One piece of an ordinary double-quoted Kotlin string template.
#[derive(Copy, Clone, Debug)]
pub enum TemplateEntry<'a> {
    /// Literal characters to be escaped.
    Literal(&'a str),
    /// An identifier reference written with `$` when it can be delimited.
    Reference(&'a Identifier),
    /// An expression interpolation delimited by dollar-brace syntax.
    Expression(&'a KtExpr),
}

/// Builds a double-quoted string template with escaped literal entries.
#[must_use]
pub fn string_template(entries: &[TemplateEntry<'_>]) -> KtStringTemplateExpr {
    KtStringTemplateExpr {
        syntax: build(KT_STRING_TEMPLATE_EXPR, |out| {
            out.token(STRING_TEMPLATE_START, "\"");
            let mut literal = String::new();
            for (index, entry) in entries.iter().enumerate() {
                match *entry {
                    TemplateEntry::Literal(text) => escape_literal(&mut literal, text),
                    TemplateEntry::Reference(name) => {
                        flush_literal(out, &mut literal);
                        // A plain reference followed by an identifier continuation
                        // would lex as one longer reference.
                        if !name.0.starts_with('`') && continues_identifier(&entries[index + 1..]) {
                            out.token(TEMPLATE_ENTRY_START, "${");
                            out.node(KT_NAME_EXPR, |out| out.name(KT_NAME_REF, name));
                            out.token(TEMPLATE_ENTRY_END, "}");
                        } else {
                            out.token(STRING_REF, &format!("${}", name.0));
                        }
                    }
                    TemplateEntry::Expression(expr) => {
                        flush_literal(out, &mut literal);
                        out.token(TEMPLATE_ENTRY_START, "${");
                        out.child(expr);
                        out.token(TEMPLATE_ENTRY_END, "}");
                    }
                }
            }
            flush_literal(out, &mut literal);
            out.token(STRING_TEMPLATE_END, "\"");
        }),
    }
}

fn continues_identifier(entries: &[TemplateEntry<'_>]) -> bool {
    let next = entries
        .iter()
        .find(|entry| !matches!(entry, TemplateEntry::Literal("")));
    let Some(TemplateEntry::Literal(text)) = next else {
        return false;
    };
    text.starts_with(vlie_lexing::lexer::is_kotlin_identifier_part)
}

fn flush_literal(out: &mut Builder, literal: &mut String) {
    if !literal.is_empty() {
        out.token(STRING_TEMPLATE_PART, literal);
        literal.clear();
    }
}

fn escape_literal(out: &mut String, text: &str) {
    use std::fmt::Write as _;

    for ch in text.chars() {
        match ch {
            '$' => out.push_str("\\$"),
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            control if control.is_control() => {
                let _ = write!(out, "\\u{:04X}", u32::from(control));
            }
            _ => out.push(ch),
        }
    }
}

/// Builds `return@label` with an optional result expression.
#[must_use]
pub fn return_to(label: &Identifier, result: Option<&KtExpr>) -> KtJumpExpr {
    KtJumpExpr {
        syntax: build(KT_JUMP_EXPR, |out| {
            out.token(KT_RETURN_KW, "return");
            out.node(KT_LABEL, |out| {
                out.token(AT, "@");
                out.name(KT_NAME_REF, label);
            });
            if let Some(result) = result {
                out.space();
                if commented_leading_newline(result) {
                    out.child(&parenthesized(result));
                } else {
                    out.child(result);
                }
            }
        }),
    }
}

// The builder discards initial layout but keeps comments and the layout after
// them. Parentheses keep a line break in that trivia inside the return value.
fn commented_leading_newline(expr: &KtExpr) -> bool {
    expr.syntax()
        .descendants_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .skip_while(|token| matches!(token.kind(), WHITESPACE | NEWLINE))
        .take_while(|token| token.kind().is_trivia())
        .any(|token| token.text().contains(['\r', '\n']))
}
