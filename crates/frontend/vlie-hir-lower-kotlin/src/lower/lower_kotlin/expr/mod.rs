// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin expression entry point and non-recursive leaf/helper functions.
//!
//! Recursive expression lowering runs on the explicit heap stack in
//! `super::driver`.

use smol_str::SmolStr;
use vlie_item_tree::TypeRef;
use vlie_parse_queries::SyntaxNode;
use vlie_parse_queries::lexer::float_literal::{double_literal_value, float_literal_value};
use vlie_parse_queries::lexer::kotlin_literal::kotlin_char_value;
use vlie_syntax_kind::SyntaxKind;

use super::super::{
    LoweringCtx, child_node, kt_value_arg_expr, kt_value_arg_name, node_ident_range,
    node_ident_text, parse_kotlin_int_literal_checked, parse_kotlin_unsigned_literal_checked,
};
use super::kind::kt_type_args;
use crate::{Expr, ExprId, Literal, LiteralKind, Path};

mod lambda;
pub(super) use lambda::{
    generic_type_operand, lower_anonymous_class, lower_kt_lambda_param, named_type_operand,
};

/// Lower one Kotlin expression using the explicit heap-backed lowering stack
/// (`REQ-9889`).
pub(crate) fn lower_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    super::driver::run_expr(ctx, node)
}

pub(super) fn lower_kt_literal_expr<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
) -> ExprId<'db> {
    let mut overflowed = false;
    let kind = node.children_with_tokens().find_map(|it| match it {
        rowan::NodeOrToken::Token(t) => {
            let text = t.text();
            match t.kind() {
                SyntaxKind::INT_LITERAL | SyntaxKind::BIG_INT_LITERAL => {
                    let (v, ov) = parse_kotlin_int_literal_checked(text);
                    overflowed = ov;
                    Some(LiteralKind::Int(v))
                }
                SyntaxKind::LONG_LITERAL => {
                    let (v, ov) = parse_kotlin_int_literal_checked(text);
                    overflowed = ov;
                    Some(LiteralKind::Long(v))
                }
                SyntaxKind::UINT_LITERAL => {
                    let (v, ov) = parse_kotlin_unsigned_literal_checked(text);
                    overflowed = ov;
                    Some(LiteralKind::UInt(v))
                }
                SyntaxKind::ULONG_LITERAL => {
                    let (v, ov) = parse_kotlin_unsigned_literal_checked(text);
                    overflowed = ov;
                    Some(LiteralKind::ULong(v))
                }
                SyntaxKind::FLOAT_LITERAL => {
                    Some(LiteralKind::Float(float_literal_value(text).unwrap_or(0.0)))
                }
                SyntaxKind::DOUBLE_LITERAL => Some(LiteralKind::Double(
                    double_literal_value(text).unwrap_or(0.0),
                )),
                SyntaxKind::CHAR_LITERAL => Some(LiteralKind::Char(kotlin_char_value(text))),
                SyntaxKind::KT_TRUE_KW => Some(LiteralKind::Bool(true)),
                SyntaxKind::KT_FALSE_KW => Some(LiteralKind::Bool(false)),
                SyntaxKind::KT_NULL_KW => Some(LiteralKind::Null),
                _ => None,
            }
        }
        _ => None,
    });
    let Some(kind) = kind else {
        return ctx.alloc_expr_with_ptr(Expr::Missing, node);
    };
    let id = ctx.alloc_expr_with_ptr(Expr::Literal(Literal { kind }), node);
    if overflowed {
        ctx.overflowing_literals.push(id);
    }
    id
}

pub(super) fn lower_kt_name_expr<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
) -> ExprId<'db> {
    let name = node_ident_text(node).unwrap_or_else(|| SmolStr::new_inline("_"));
    ctx.alloc_expr_with_ptr(
        Expr::Path(Path {
            segments: Box::new([name]),
        }),
        node,
    )
}

/// Find a trailing lambda through its annotation and label wrappers.
pub(super) fn trailing_lambda(node: &SyntaxNode) -> Option<SyntaxNode> {
    node.children().skip(1).find(|child| {
        let mut lambda = child.clone();
        while matches!(
            lambda.kind(),
            SyntaxKind::KT_ANNOTATED_EXPR | SyntaxKind::KT_LABELED_EXPR
        ) {
            let Some(inner) = lambda.last_child() else {
                return false;
            };
            lambda = inner;
        }
        lambda.kind() == SyntaxKind::KT_LAMBDA_EXPR
    })
}

/// Whether a call-shaped node holds only a callee and its type arguments.
/// A trailing lambda is an argument even without a parenthesized list.
pub(super) fn bare_type_argument_call(node: &SyntaxNode) -> bool {
    node.kind() == SyntaxKind::KT_CALL_EXPR
        && child_node(node, SyntaxKind::KT_VALUE_ARG_LIST).is_none()
        && trailing_lambda(node).is_none()
}

/// The type arguments of a call. `f<T> { }` holds them on an inner call node
/// with no value arguments.
pub(super) fn call_type_args(
    node: &SyntaxNode,
    flattened: Option<&SyntaxNode>,
    target: Option<&SyntaxNode>,
) -> Box<[TypeRef]> {
    let bare_callee = target.filter(|target| bare_type_argument_call(target));
    [Some(node), flattened, bare_callee]
        .into_iter()
        .flatten()
        .map(kt_type_args)
        .find(|args| !args.is_empty())
        .unwrap_or_default()
        .into_boxed_slice()
}

/// Lower the arguments of the `KT_VALUE_ARG_LIST` `list`, each with the name
/// it is passed by.
pub(crate) fn lower_value_args<'db>(
    ctx: &mut LoweringCtx<'db>,
    list: Option<&SyntaxNode>,
) -> (Vec<ExprId<'db>>, Vec<Option<SmolStr>>) {
    list.into_iter()
        .flat_map(|list| list.children())
        .filter(|c| c.kind() == SyntaxKind::KT_VALUE_ARG)
        .map(|arg| {
            let value = kt_value_arg_expr(&arg)
                .map(|c| lower_expr(ctx, &c))
                .unwrap_or_else(|| ctx.absent_expr(&arg));
            (value, kt_value_arg_name(&arg))
        })
        .unzip()
}

/// Record where the class whose constructor `expr` calls for the supertype
/// `specifier` is named.
pub(super) fn record_supertype_name<'db>(
    ctx: &mut LoweringCtx<'db>,
    expr: ExprId<'db>,
    specifier: &SyntaxNode,
) {
    let name = specifier
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_USER_TYPE)
        .and_then(|class| {
            class
                .children()
                .filter(|c| c.kind() == SyntaxKind::KT_NAME_REF)
                .last()
        })
        .and_then(|name| node_ident_range(&name));
    if let Some(name) = name {
        ctx.source_map.member_names.insert(expr, name);
    }
}

/// The name that `callee`, a call's target such as `a.f` or `f`, selects, and
/// where it is written. In `a.this(b)` it is `this`, which kotlinc calls as the
/// function value of the implicit receiver.
pub(super) fn selector_name(callee: &SyntaxNode) -> Option<(SmolStr, rowan::TextRange)> {
    if let (Some(name), Some(range)) = (node_ident_text(callee), node_ident_range(callee)) {
        return Some((name, range));
    }
    let this = callee
        .children()
        .nth(1)
        .filter(|selector| selector.kind() == SyntaxKind::KT_THIS_EXPR)?;
    let keyword = this
        .children_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .find(|token| !token.kind().is_trivia())?;
    (this.last_token().as_ref() == Some(&keyword))
        .then(|| (SmolStr::new(keyword.text()), keyword.text_range()))
}

/// Record where the name that the call or access `expr` selects is written.
pub(super) fn record_member_name<'db>(
    ctx: &mut LoweringCtx<'db>,
    expr: ExprId<'db>,
    target: Option<&SyntaxNode>,
) {
    let mut target = target.cloned();
    while let Some(callee) = target {
        target = match callee.kind() {
            SyntaxKind::KT_NAME_EXPR
            | SyntaxKind::KT_DOT_EXPR
            | SyntaxKind::KT_SAFE_ACCESS_EXPR => {
                if let Some((_, name)) = selector_name(&callee) {
                    ctx.source_map.member_names.insert(expr, name);
                }
                return;
            }
            SyntaxKind::KT_CALL_EXPR if bare_type_argument_call(&callee) => {
                callee.children().next()
            }
            _ => return,
        };
    }
}
