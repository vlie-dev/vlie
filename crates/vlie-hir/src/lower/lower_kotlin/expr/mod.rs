// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Expression lowering for Kotlin.

use smol_str::SmolStr;
use vlie_common::SyntaxKind;
use vlie_def::TypeRef;
use vlie_parser::SyntaxNode;

use super::super::{
    LoweringCtx, child_node, kt_value_arg_expr, kt_value_arg_name, node_ident_text,
    parse_char_literal, parse_float_literal, parse_float32_literal, parse_kotlin_int_literal,
};
use super::kind::{
    detect_kt_in_op, is_kt_assign_op, is_kt_binary_op, is_kt_type, kt_binary_op,
    kt_compound_assign_op, kt_type_ref,
};
use super::lower_kt_block;
use super::lower_kt_fun_decl_as_lambda;
use super::stmt::{
    lower_kt_for_stmt, lower_kt_if_expr, lower_kt_jump_expr, lower_kt_labeled_expr,
    lower_kt_try_expr, lower_kt_when_expr, lower_kt_while_stmt,
};
use crate::{BinaryOp, Expr, ExprId, Literal, LiteralKind, Path, UnaryOp};

/// Lower one Kotlin expression, taking one level of the thread's recursion
/// budget for it (REQ-9889).
pub(crate) fn lower_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let Some(_depth) = vlie_common::depth::enter() else {
        return ctx.depth_exceeded(node, vlie_common::Language::Kotlin);
    };
    lower_expr_at_depth(ctx, node)
}

fn lower_expr_at_depth<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    match node.kind() {
        SyntaxKind::KT_LITERAL_EXPR => lower_kt_literal_expr(ctx, node),
        SyntaxKind::KT_NAME_EXPR => lower_kt_name_expr(ctx, node),
        SyntaxKind::KT_THIS_EXPR => {
            let qualifier = node_ident_text(node);
            ctx.alloc_expr_with_ptr(Expr::This { qualifier }, node)
        }
        SyntaxKind::KT_SUPER_EXPR => {
            let qualifier = node_ident_text(node);
            ctx.alloc_expr_with_ptr(Expr::Super { qualifier }, node)
        }
        SyntaxKind::KT_BINARY_EXPR => lower_kt_binary_expr(ctx, node),
        SyntaxKind::KT_IN_EXPR => lower_kt_in_expr(ctx, node),
        SyntaxKind::KT_UNARY_EXPR => lower_kt_unary_expr(ctx, node),
        SyntaxKind::KT_POSTFIX_EXPR => lower_kt_postfix_expr(ctx, node),
        SyntaxKind::KT_AS_EXPR => lower_kt_as_expr(ctx, node),
        SyntaxKind::KT_IS_EXPR => lower_kt_is_expr(ctx, node),
        SyntaxKind::KT_ELVIS_EXPR => lower_kt_elvis_expr(ctx, node),
        SyntaxKind::KT_INFIX_EXPR => lower_kt_infix_expr(ctx, node),
        SyntaxKind::KT_CALL_EXPR => lower_kt_call_expr(ctx, node),
        SyntaxKind::KT_DOT_EXPR => lower_kt_dot_expr(ctx, node),
        SyntaxKind::KT_SAFE_ACCESS_EXPR => lower_kt_safe_access_expr(ctx, node),
        SyntaxKind::KT_INDEX_EXPR => lower_kt_index_expr(ctx, node),
        SyntaxKind::KT_LAMBDA_EXPR => lambda::lower_kt_lambda_expr(ctx, node),
        // A named function literal used directly in expression position
        // (`val x = fun named(): Int { ... }`) parses as a plain KT_FUN_DECL.
        SyntaxKind::KT_FUN_DECL => lower_kt_fun_decl_as_lambda(ctx, node),
        SyntaxKind::KT_IF_EXPR => lower_kt_if_expr(ctx, node),
        SyntaxKind::KT_WHEN_EXPR => lower_kt_when_expr(ctx, node),
        SyntaxKind::KT_TRY_EXPR => lower_kt_try_expr(ctx, node),
        SyntaxKind::KT_JUMP_EXPR => lower_kt_jump_expr(ctx, node),
        SyntaxKind::KT_OBJECT_LITERAL => lambda::lower_kt_object_literal(ctx, node),
        SyntaxKind::KT_CALLABLE_REF => lambda::lower_kt_callable_ref(ctx, node),
        SyntaxKind::KT_STRING_TEMPLATE_EXPR => lambda::lower_kt_string_template(ctx, node),
        SyntaxKind::KT_LABELED_EXPR => lower_kt_labeled_expr(ctx, node),
        SyntaxKind::KT_ANNOTATED_EXPR => lambda::lower_kt_annotated_expr(ctx, node),
        SyntaxKind::KT_SPREAD_EXPR => lambda::lower_kt_spread_expr(ctx, node),
        SyntaxKind::KT_RANGE_EXPR => lambda::lower_kt_range_expr(ctx, node),
        SyntaxKind::KT_COLLECTION_LITERAL_EXPR => lambda::lower_kt_collection_literal(ctx, node),
        SyntaxKind::KT_PAREN_EXPR => node
            .children()
            .next()
            .map(|c| lower_expr(ctx, &c))
            .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node)),
        SyntaxKind::KT_BLOCK => lower_kt_block(ctx, node),
        SyntaxKind::KT_FOR_STMT => lower_kt_for_stmt(ctx, node),
        SyntaxKind::KT_WHILE_STMT => lower_kt_while_stmt(ctx, node),
        SyntaxKind::KT_ANONYMOUS_FUN_EXPR => lambda::lower_kt_anonymous_fun(ctx, node),
        // A CST ERROR node marks a position where the parser could not build an expression
        // (e.g. a missing binary operand). Map Missing directly to it so the source-map
        // entry satisfies the corpus checker's Missing-must-point-to-ERROR invariant.
        SyntaxKind::ERROR => ctx.alloc_expr_with_ptr(Expr::Missing, node),
        // Declaration nodes in expression position (M5 — classes, objects, type aliases,
        // properties used where an expression is expected). The syntax analysis will report
        // the appropriate diagnostic. Recover as an empty block so HIR consumers see a
        // well-formed body rather than an unrooted Missing.
        SyntaxKind::KT_CLASS_DECL
        | SyntaxKind::KT_OBJECT_DECL
        | SyntaxKind::KT_TYPEALIAS_DECL
        | SyntaxKind::KT_PROPERTY_DECL => {
            // Whatever the declaration reads is lowered nowhere.
            ctx.record_unlowered_capture_names(node);
            ctx.alloc_expr_with_ptr(
                Expr::Block {
                    stmts: Box::new([]),
                    tail: None,
                    label: None,
                },
                node,
            )
        }
        _ => ctx.alloc_expr_with_ptr(Expr::Missing, node),
    }
}

fn lower_kt_literal_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let kind = node.children_with_tokens().find_map(|it| match it {
        rowan::NodeOrToken::Token(t) => {
            let text = t.text();
            match t.kind() {
                SyntaxKind::INT_LITERAL | SyntaxKind::BIG_INT_LITERAL => {
                    Some(LiteralKind::Int(parse_kotlin_int_literal(text)))
                }
                SyntaxKind::LONG_LITERAL => Some(LiteralKind::Long(parse_kotlin_int_literal(text))),
                SyntaxKind::FLOAT_LITERAL => Some(LiteralKind::Float(parse_float32_literal(text))),
                SyntaxKind::DOUBLE_LITERAL => Some(LiteralKind::Double(parse_float_literal(text))),
                SyntaxKind::CHAR_LITERAL => Some(LiteralKind::Char(parse_char_literal(text))),
                SyntaxKind::BOOL_LITERAL => Some(LiteralKind::Bool(text == "true")),
                SyntaxKind::KT_TRUE_KW => Some(LiteralKind::Bool(true)),
                SyntaxKind::KT_FALSE_KW => Some(LiteralKind::Bool(false)),
                SyntaxKind::NULL_LITERAL => Some(LiteralKind::Null),
                _ => None,
            }
        }
        _ => None,
    });
    let kind = kind.unwrap_or(LiteralKind::Null);
    ctx.alloc_expr_with_ptr(Expr::Literal(Literal { kind }), node)
}

fn lower_kt_name_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let name = node_ident_text(node).unwrap_or_else(|| SmolStr::new_inline("_"));
    ctx.alloc_expr_with_ptr(
        Expr::Path(Path {
            segments: Box::new([name]),
        }),
        node,
    )
}

fn lower_kt_binary_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    // The Kotlin parser emits KT_BINARY_EXPR for both pure binary ops and assignments.
    // Detect the operator token to dispatch correctly.
    //
    // `in`/`!in` are special: they use keyword tokens, and `!in` has BANG immediately
    // before KT_IN_KW as direct token children of the KT_BINARY_EXPR.
    let in_op = detect_kt_in_op(node);
    let op_token = if in_op.is_none() {
        node.children_with_tokens().find_map(|it| match it {
            rowan::NodeOrToken::Token(t)
                if is_kt_binary_op(t.kind())
                    || t.kind() == SyntaxKind::EQ
                    || is_kt_assign_op(t.kind()) =>
            {
                Some(t.kind())
            }
            _ => None,
        })
    } else {
        None
    };
    let form = match (in_op, op_token) {
        (Some(op), _) => KtBinaryForm::Binary(op),
        (None, Some(SyntaxKind::EQ)) => KtBinaryForm::Assign,
        (None, Some(kind)) if is_kt_assign_op(kind) => KtBinaryForm::Compound(
            // kind was gated by is_kt_assign_op, so kt_compound_assign_op is always Some.
            kt_compound_assign_op(kind).expect("invariant: kind passes is_kt_assign_op"),
        ),
        (None, kind) => match kind.and_then(kt_binary_op) {
            Some(op) => KtBinaryForm::Binary(op),
            // No recognized operator (e.g. CST error recovery): produce Missing before
            // lowering an operand, so no operand is left unreachable in the arena.
            None => return ctx.alloc_expr_with_ptr(Expr::Missing, node),
        },
    };
    let mut children = node.children();
    let lhs = children
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));
    let rhs = children
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));
    let expr = match form {
        KtBinaryForm::Binary(op) => Expr::BinaryOp { lhs, rhs, op },
        KtBinaryForm::Assign => Expr::Assign {
            target: lhs,
            value: rhs,
        },
        KtBinaryForm::Compound(op) => Expr::CompoundAssign {
            target: lhs,
            value: rhs,
            op,
        },
    };
    ctx.alloc_expr_with_ptr(expr, node)
}

/// What a `KT_BINARY_EXPR`'s operator token makes of it.
enum KtBinaryForm {
    Binary(BinaryOp),
    Assign,
    Compound(BinaryOp),
}

/// Lower a `KT_IN_EXPR` node — `x in range` or `x !in range`.
///
/// The `!` and `in` keywords are direct token children. `detect_kt_in_op` scans
/// them to choose between `BinaryOp::In` and `BinaryOp::NotIn`; without the
/// `in` keyword (CST error recovery) the expression lowers to `Missing`.
fn lower_kt_in_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let Some(op) = detect_kt_in_op(node) else {
        return ctx.alloc_expr_with_ptr(Expr::Missing, node);
    };
    let mut children = node.children();
    let lhs = children
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));
    let rhs = children
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));
    ctx.alloc_expr_with_ptr(Expr::BinaryOp { lhs, rhs, op }, node)
}

fn lower_kt_unary_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    // Prefix ++/-- are semantically distinct from postfix: ++x evaluates to the
    // *new* value of x, whereas x++ evaluates to the *old* value. Use dedicated
    // Expr variants so type inference can handle them correctly.
    let is_pre_inc = node
        .children_with_tokens()
        .any(|it| matches!(&it, rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::PLUS_PLUS));
    let is_pre_dec = node.children_with_tokens().any(
        |it| matches!(&it, rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::MINUS_MINUS),
    );
    if is_pre_inc || is_pre_dec {
        let target = node
            .children()
            .next()
            .map(|c| lower_expr(ctx, &c))
            .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));
        let expr = if is_pre_inc {
            Expr::PreIncrement { target }
        } else {
            Expr::PreDecrement { target }
        };
        return ctx.alloc_expr_with_ptr(expr, node);
    }

    // Unary + is a no-op for numeric types — lower the operand directly.
    let is_unary_plus = node
        .children_with_tokens()
        .any(|it| matches!(&it, rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::PLUS));
    if is_unary_plus {
        return node
            .children()
            .next()
            .map(|c| lower_expr(ctx, &c))
            .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));
    }

    let op = node.children_with_tokens().find_map(|it| match it {
        rowan::NodeOrToken::Token(t) => match t.kind() {
            SyntaxKind::MINUS => Some(UnaryOp::Neg),
            SyntaxKind::BANG => Some(UnaryOp::Not),
            SyntaxKind::TILDE => Some(UnaryOp::BitNot),
            _ => None,
        },
        _ => None,
    });
    // If no recognized unary operator is present (e.g. CST error recovery), produce Missing.
    let Some(op) = op else {
        return ctx.alloc_expr_with_ptr(Expr::Missing, node);
    };
    let expr = node
        .children()
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));
    ctx.alloc_expr_with_ptr(Expr::UnaryOp { expr, op }, node)
}

fn lower_kt_postfix_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let has_token = |kind: SyntaxKind| {
        node.children_with_tokens()
            .any(|it| matches!(&it, rowan::NodeOrToken::Token(t) if t.kind() == kind))
    };
    let (is_assert, is_inc, is_dec) = (
        has_token(SyntaxKind::BANG_BANG),
        has_token(SyntaxKind::PLUS_PLUS),
        has_token(SyntaxKind::MINUS_MINUS),
    );
    // No postfix operator (e.g. CST error recovery): nothing to lower.
    if !is_assert && !is_inc && !is_dec {
        return ctx.alloc_expr_with_ptr(Expr::Missing, node);
    }
    let operand = node
        .children()
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));
    let expr = if is_assert {
        Expr::NotNullAssert(operand)
    } else if is_inc {
        Expr::PostIncrement { target: operand }
    } else {
        Expr::PostDecrement { target: operand }
    };
    ctx.alloc_expr_with_ptr(expr, node)
}

fn lower_kt_as_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let mut children = node.children();
    let expr = children
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));
    let safe = node.children_with_tokens().any(
        |it| matches!(&it, rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::KT_AS_SAFE_KW),
    );
    let target_type = children
        .find(|c| is_kt_type(c.kind()))
        .map(|t| kt_type_ref(&t))
        .unwrap_or(TypeRef::Error);
    ctx.alloc_expr_with_ptr(
        Expr::Cast {
            expr,
            target_type,
            safe,
        },
        node,
    )
}

fn lower_kt_is_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let mut children = node.children();
    let expr = children
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));
    let negated = node
        .children_with_tokens()
        .any(|it| matches!(&it, rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::BANG));
    let target_type = children
        .find(|c| is_kt_type(c.kind()))
        .map(|t| kt_type_ref(&t))
        .unwrap_or(TypeRef::Error);
    ctx.alloc_expr_with_ptr(
        Expr::TypeCheck {
            expr,
            target_type,
            negated,
            binding: None,
            pattern: None,
        },
        node,
    )
}

fn lower_kt_elvis_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let mut children = node.children();
    let expr = children
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));
    let fallback = children
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));
    ctx.alloc_expr_with_ptr(Expr::Elvis { expr, fallback }, node)
}

fn lower_kt_infix_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    // infix function call: a infixFn b → a.infixFn(b)
    let mut children = node.children();
    let receiver = children
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));
    let method_name = node_ident_text(node).unwrap_or_else(|| SmolStr::new_inline("invoke"));
    let arg = children
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));
    ctx.alloc_expr_with_ptr(
        Expr::Call {
            receiver: Some(receiver),
            method_name,
            args: Box::new([arg]),
            arg_names: Box::new([None]),
            type_args: Box::new([]),
            outer: None,
        },
        node,
    )
}

/// The `(receiver, method_name, is_safe)` a `KT_CALL_EXPR`'s callee syntax
/// implies — factored out of [`lower_kt_call_expr`] so the
/// explicit-type-argument case below can recurse into it.
///
/// `f<T> { lambda }` (a type argument list with no parenthesized value-args
/// of its own, immediately followed by a trailing lambda or further call
/// suffix) parses as *two nested* `KT_CALL_EXPR` nodes — an inner one
/// (callee `f`, just the `KT_TYPE_ARG_LIST`) wrapped by an outer one holding
/// the lambda — rather than one flat call carrying both. `kotlinx.coroutines
/// .runBlocking<Unit> { ... }` is exactly this shape. Without unwrapping it,
/// the outer `KT_CALL_EXPR`'s callee is itself a `KT_CALL_EXPR`, which falls
/// into the generic "invoke a value" case below, and `runBlocking<Unit>`'s
/// own resolution (correct on its own) never reaches the outer call at all —
/// only its `invoke` on the result does, reporting `invoke` unresolved on a
/// call that is otherwise perfectly ordinary.
fn call_target<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
    callee_node: Option<&SyntaxNode>,
) -> (Option<ExprId<'db>>, SmolStr, bool) {
    let Some(callee) = callee_node else {
        return (
            Some(ctx.alloc_expr_with_ptr(Expr::Missing, node)),
            SmolStr::new_inline("invoke"),
            false,
        );
    };
    match callee.kind() {
        SyntaxKind::KT_NAME_EXPR => {
            let name = node_ident_text(callee).unwrap_or_else(|| SmolStr::new_inline("invoke"));
            (None, name, false)
        }
        SyntaxKind::KT_DOT_EXPR | SyntaxKind::KT_SAFE_ACCESS_EXPR => {
            let base = callee
                .children()
                .next()
                .map(|c| lower_expr(ctx, &c))
                .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, callee));
            let name = node_ident_text(callee).unwrap_or_else(|| SmolStr::new_inline("invoke"));
            let is_safe = callee.kind() == SyntaxKind::KT_SAFE_ACCESS_EXPR;
            (Some(base), name, is_safe)
        }
        SyntaxKind::KT_CALL_EXPR if child_node(callee, SyntaxKind::KT_VALUE_ARG_LIST).is_none() => {
            call_target(ctx, node, callee.children().next().as_ref())
        }
        _ => (
            Some(lower_expr(ctx, callee)),
            SmolStr::new_inline("invoke"),
            false,
        ),
    }
}

fn lower_kt_call_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    // KT_CALL_EXPR: callee(args) [lambda_trailer]
    //
    // Shape the call from the callee's syntax so name resolution and overload
    // selection see a real method call, mirroring the Java lowering:
    //   - a simple name `g(...)`  → Call { receiver: None, method_name: g }
    //   - a dotted `a.b(...)`     → Call { receiver: a, method_name: b }
    //   - anything else (a value being invoked, a safe/scope access, a
    //     parenthesized or index result) → the callee is lowered as a value and
    //     the call becomes an explicit `invoke` on it.
    let callee_node = node.children().next();
    // `receiver?.method(...)`'s callee is a `KT_SAFE_ACCESS_EXPR`, not a plain
    // `KT_DOT_EXPR` — without its own arm here it fell into the catch-all
    // below, which lowers the whole safe-access as a *value* (`SafeCall` over
    // a synthetic `FieldAccess`) and treats the call as an `invoke` on that
    // value. That only resolves when the member is itself a callable-typed
    // property; a real method looked up as a field (`lookup_field_in_type`
    // filters to `Field`/`Property` members only) came back unresolved, so
    // `logger?.log("hi")` reported K06004 on `log` even though the identical
    // `logger.log("hi")` (a `KT_DOT_EXPR` callee) resolved fine. `is_safe`
    // records whether to re-wrap the resulting direct method `Call` in a
    // `SafeCall` afterward, mirroring the property-access case's own
    // null-short-circuit semantics.
    // Trailing lambda after parenthesized arguments (`with(y) { ... }`,
    // `r?.foo(a) { ... }`) parses as an outer `KT_CALL_EXPR(inner, lambda)`
    // with no `KT_VALUE_ARG_LIST` on the outer node and `KT_VALUE_ARG_LIST` on
    // the inner `KT_CALL_EXPR` (for PSI parity). Flatten that wrapper into one
    // HIR `Expr::Call` carrying both the parenthesized arguments and the
    // trailing lambda (inside one `Expr::SafeCall` when `?.` is present).
    let find_trailing_lambda = |n: &SyntaxNode| {
        n.children().skip(1).find(|c| {
            c.kind() == SyntaxKind::KT_LAMBDA_EXPR
                || (c.kind() == SyntaxKind::KT_LABELED_EXPR
                    && child_node(c, SyntaxKind::KT_LAMBDA_EXPR).is_some())
        })
    };
    let own_arg_list = child_node(node, SyntaxKind::KT_VALUE_ARG_LIST);
    let own_lambda = find_trailing_lambda(node);
    let flattened_inner = callee_node.as_ref().filter(|callee| {
        own_arg_list.is_none()
            && own_lambda.is_some()
            && callee.kind() == SyntaxKind::KT_CALL_EXPR
            && child_node(callee, SyntaxKind::KT_VALUE_ARG_LIST).is_some()
            && find_trailing_lambda(callee).is_none()
    });
    let (target_node, arg_list_node) = match flattened_inner {
        Some(inner) => (
            inner.children().next(),
            child_node(inner, SyntaxKind::KT_VALUE_ARG_LIST),
        ),
        None => (callee_node, own_arg_list),
    };
    let (receiver, method_name, is_safe) = call_target(ctx, node, target_node.as_ref());

    let value_arg_nodes: Vec<SyntaxNode> = arg_list_node
        .map(|al| {
            al.children()
                .filter(|c| c.kind() == SyntaxKind::KT_VALUE_ARG)
                .collect()
        })
        .unwrap_or_default();
    let mut arg_names: Vec<Option<SmolStr>> =
        value_arg_nodes.iter().map(kt_value_arg_name).collect();
    let mut args: Vec<ExprId<'db>> = value_arg_nodes
        .iter()
        .map(|a| {
            kt_value_arg_expr(a)
                .map(|c| lower_expr(ctx, &c))
                .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node))
        })
        .collect();

    // Trailing lambda (plain `{ ... }` or explicitly labeled `label@{ ... }`)
    let has_trailing_lambda = own_lambda.is_some();
    if let Some(trailing) = own_lambda {
        let lambda_id = if trailing.kind() == SyntaxKind::KT_LAMBDA_EXPR {
            lambda::lower_kt_lambda_expr(ctx, &trailing)
        } else {
            lower_kt_labeled_expr(ctx, &trailing)
        };
        args.push(lambda_id);
        arg_names.push(None);
    }

    if is_safe {
        // Safe-navigated method call: `receiver?.method(args)` is `Call`
        // short-circuited by `receiver`'s nullness, exactly like a
        // safe-navigated property access — the `Call` itself carries the
        // real method signature so overload resolution/name lookup runs
        // the same as it would for the equivalent non-null `.` call.
        let receiver_id = receiver.expect("KT_SAFE_ACCESS_EXPR callee always has a receiver");
        let call = ctx.alloc_expr(
            Expr::Call {
                receiver,
                method_name,
                args: args.into_boxed_slice(),
                arg_names: arg_names.into_boxed_slice(),
                type_args: Box::new([]),
                outer: None,
            },
            None,
        );
        if has_trailing_lambda {
            ctx.source_map.trailing_lambda_calls.insert(call);
        }
        return ctx.alloc_expr_with_ptr(
            Expr::SafeCall {
                receiver: receiver_id,
                call,
            },
            node,
        );
    }

    let call = ctx.alloc_expr_with_ptr(
        Expr::Call {
            receiver,
            method_name,
            args: args.into_boxed_slice(),
            arg_names: arg_names.into_boxed_slice(),
            type_args: Box::new([]),
            outer: None,
        },
        node,
    );
    if has_trailing_lambda {
        ctx.source_map.trailing_lambda_calls.insert(call);
    }
    call
}

fn lower_kt_dot_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let mut children = node.children();
    let Some(receiver_node) = children.next() else {
        let name =
            node_ident_text(node).unwrap_or_else(|| SmolStr::new_static(crate::MISSING_NAME));
        let receiver = ctx.alloc_expr_with_ptr(Expr::Missing, node);
        return ctx.alloc_expr_with_ptr(Expr::FieldAccess { receiver, name }, node);
    };
    let name = node_ident_text(node).unwrap_or_else(|| SmolStr::new_static(crate::MISSING_NAME));

    // `X::class.java` is Kotlin's own documented equivalent of Java's
    // `X.class` (kotlinc specializes this exact idiom at compile time), and
    // recognized here as a single unit: `X::class` alone has no real HIR
    // representation of `kotlin.reflect.KClass` to fall back on — the
    // callable-reference lowering below sees a *value*-position identifier
    // before `::`, not a type, and mints a bogus `MethodRef` to a
    // nonexistent method literally named "ref". Without this, `X::class
    // .java` never resolved to `Class<X>`, so `mock(I::class.java)` (a
    // generic `mock(Class<T>): T`) had nothing to infer `T` from — the
    // single largest remaining false-positive source in mockito's own
    // Kotlin test suite (every `mock(SomeType::class.java)` call).
    if name == "java"
        && let Some(type_ref) = kt_callable_ref_class_literal_type(&receiver_node)
    {
        return ctx.alloc_expr_with_ptr(Expr::ClassLiteral(type_ref), node);
    }

    let receiver = lower_expr(ctx, &receiver_node);
    ctx.alloc_expr_with_ptr(Expr::FieldAccess { receiver, name }, node)
}

/// If `node` is a `KT_CALLABLE_REF` shaped like `SimpleName::class` (a class
/// literal referring to a type by its bare, unqualified name — the common
/// case, and the only one this recognizes), returns that type's `TypeRef`.
/// `None` for every other callable-reference shape (`x::foo`, `X::bar`, a
/// qualified `a.b.X::class`, …), which fall through to ordinary
/// method-reference lowering unchanged.
fn kt_callable_ref_class_literal_type(node: &SyntaxNode) -> Option<TypeRef> {
    if node.kind() != SyntaxKind::KT_CALLABLE_REF {
        return None;
    }
    let has_class_kw = node
        .children_with_tokens()
        .any(|c| matches!(c, rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::KT_CLASS_KW));
    if !has_class_kw {
        return None;
    }
    let first = node.children().next()?;
    let name = if is_kt_type(first.kind()) {
        return Some(kt_type_ref(&first));
    } else if first.kind() == SyntaxKind::KT_NAME_EXPR {
        node_ident_text(&first)?
    } else {
        return None;
    };
    Some(TypeRef::named([], vlie_def::Name::new(name.as_str())))
}

fn lower_kt_safe_access_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    // receiver?.member  → SafeCall { receiver, call: FieldAccess(receiver, name) }
    // receiver?.method() is wrapped by an outer KT_CALL_EXPR that sees this as callee.
    let mut children = node.children();
    let receiver = children
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));
    // The member name is a `KT_NAME_REF` token child, or absent in recovery
    // (`s?.`), so the access is always a `FieldAccess` on the receiver, which
    // keeps `SafeCall::call` a `FieldAccess` by construction.
    let name = node_ident_text(node).unwrap_or_else(|| SmolStr::new_static(crate::MISSING_NAME));
    let access = ctx.alloc_expr(Expr::FieldAccess { receiver, name }, None);
    ctx.alloc_expr_with_ptr(
        Expr::SafeCall {
            receiver,
            call: access,
        },
        node,
    )
}

fn lower_kt_index_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let mut children = node.children();
    let base = children
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));
    let indices: Vec<ExprId<'db>> = children.map(|c| lower_expr(ctx, &c)).collect();
    if indices.len() <= 1 {
        let index = indices
            .first()
            .copied()
            .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));
        ctx.alloc_expr_with_ptr(Expr::Index { base, index }, node)
    } else {
        let arg_names = vec![None; indices.len()].into_boxed_slice();
        ctx.alloc_expr_with_ptr(
            Expr::Call {
                receiver: Some(base),
                method_name: SmolStr::new_inline("get"),
                args: indices.into_boxed_slice(),
                arg_names,
                type_args: Box::new([]),
                outer: None,
            },
            node,
        )
    }
}

mod lambda;
