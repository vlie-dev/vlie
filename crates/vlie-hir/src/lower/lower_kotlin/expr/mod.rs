// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Expression lowering for Kotlin.

use rowan::TextRange;
use smol_str::SmolStr;
use vlie_common::SyntaxKind;
use vlie_def::TypeRef;
use vlie_parser::SyntaxNode;
use vlie_parser::lexer::float_literal::{double_literal_value, float_literal_value};
use vlie_parser::lexer::kotlin_literal::kotlin_char_value;

use super::super::{
    LoweringCtx, child_node, kt_value_arg_expr, kt_value_arg_name, left_spine, node_ident_range,
    node_ident_text, parse_kotlin_int_literal, parse_kotlin_unsigned_literal,
};
use super::jump::{lower_kt_jump_expr, lower_kt_labeled_expr};
use super::kind::{detect_kt_in_op, is_kt_type, kt_binary_op, kt_type_args, kt_type_ref};
use super::lower_kt_block;
use super::lower_kt_fun_decl_as_lambda;
use super::significant_range;
use super::stmt::{lower_kt_for_stmt, lower_kt_if_expr, lower_kt_try_expr, lower_kt_while_stmt};
use super::when::lower_kt_when_expr;
use crate::{ConventionSiteKind, Expr, ExprId, Literal, LiteralKind, Path, UnaryOp};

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
            let qualifier =
                child_node(node, SyntaxKind::KT_NAME_REF).and_then(|label| node_ident_text(&label));
            let supertype = node
                .children()
                .find(|c| is_kt_type(c.kind()))
                .map(|t| kt_type_ref(&t));
            ctx.alloc_expr_with_ptr(
                Expr::Super {
                    qualifier,
                    supertype,
                },
                node,
            )
        }
        SyntaxKind::KT_BINARY_EXPR => lower_kt_binary_expr(ctx, node),
        SyntaxKind::KT_ASSIGNMENT_STMT => super::stmt::lower_kt_assignment_stmt(ctx, node),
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
        SyntaxKind::KT_FUN_DECL | SyntaxKind::KT_ANONYMOUS_FUN_EXPR => {
            let function = lower_kt_fun_decl_as_lambda(ctx, node);
            // Kotlinc reports nothing at the brace of a function literal.
            if let Expr::Lambda { body, .. } = &ctx.exprs[function] {
                ctx.source_map.block_braces.remove(body);
            }
            function
        }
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
            .unwrap_or_else(|| ctx.absent_expr(node)),
        SyntaxKind::KT_BLOCK => lower_kt_block(ctx, node),
        SyntaxKind::KT_FOR_STMT => lower_kt_for_stmt(ctx, node),
        SyntaxKind::KT_WHILE_STMT => lower_kt_while_stmt(ctx, node),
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
                SyntaxKind::UINT_LITERAL => {
                    Some(LiteralKind::UInt(parse_kotlin_unsigned_literal(text)))
                }
                SyntaxKind::ULONG_LITERAL => {
                    Some(LiteralKind::ULong(parse_kotlin_unsigned_literal(text)))
                }
                SyntaxKind::FLOAT_LITERAL => {
                    Some(LiteralKind::Float(float_literal_value(text).unwrap_or(0.0)))
                }
                SyntaxKind::DOUBLE_LITERAL => Some(LiteralKind::Double(
                    double_literal_value(text).unwrap_or(0.0),
                )),
                SyntaxKind::CHAR_LITERAL => Some(LiteralKind::Char(kotlin_char_value(text))),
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

/// Lowers a binary expression, walking the left spine of a left-associative
/// chain iteratively (`left_spine`) as Java lowering does: the innermost left
/// operand first, then each right operand and node outward.
fn lower_kt_binary_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let spine = left_spine(node, |n| {
        n.children_with_tokens()
            .filter_map(|it| it.into_token())
            .find_map(|t| kt_binary_op(t.kind()))
    });
    // A node with no recognized operator comes from error recovery. Decided
    // before the operands, so none is left unreachable in the arena.
    let Some((innermost, _)) = spine.last() else {
        return ctx.alloc_expr_with_ptr(Expr::Missing, node);
    };
    let mut lhs = innermost
        .children()
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.absent_expr(innermost));
    for (link, op) in spine.iter().rev() {
        let rhs = link
            .children()
            .nth(1)
            .map(|c| lower_expr(ctx, &c))
            .unwrap_or_else(|| ctx.absent_expr(link));
        lhs = ctx.alloc_expr_with_ptr(Expr::BinaryOp { lhs, rhs, op: *op }, link);
    }
    lhs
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
        .unwrap_or_else(|| ctx.absent_expr(node));
    let rhs = children
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.absent_expr(node));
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
            .unwrap_or_else(|| ctx.absent_expr(node));
        let expr = if is_pre_inc {
            Expr::PreIncrement { target }
        } else {
            Expr::PreDecrement { target }
        };
        return ctx.alloc_expr_with_ptr(expr, node);
    }

    // `+a` is the `unaryPlus` convention, kept as its own operator so a
    // class's `unaryPlus` types it, as `-a` takes `unaryMinus`.
    let op = node.children_with_tokens().find_map(|it| match it {
        rowan::NodeOrToken::Token(t) => match t.kind() {
            SyntaxKind::PLUS => Some(UnaryOp::Plus),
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
        .unwrap_or_else(|| ctx.absent_expr(node));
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
        .unwrap_or_else(|| ctx.absent_expr(node));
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
        .unwrap_or_else(|| ctx.absent_expr(node));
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
        .unwrap_or_else(|| ctx.absent_expr(node));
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
        .unwrap_or_else(|| ctx.absent_expr(node));
    let fallback = children
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.absent_expr(node));
    ctx.alloc_expr_with_ptr(Expr::Elvis { expr, fallback }, node)
}

fn lower_kt_infix_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    // infix function call: a infixFn b → a.infixFn(b)
    let mut children = node.children();
    let receiver = children
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.absent_expr(node));
    let method_name = node_ident_text(node).unwrap_or_else(|| SmolStr::new_inline("invoke"));
    let arg = children
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.absent_expr(node));
    let expr = ctx.alloc_expr_with_ptr(
        Expr::Call {
            receiver: Some(receiver),
            method_name,
            args: Box::new([arg]),
            arg_names: Box::new([None]),
            type_args: Box::new([]),
            outer: None,
        },
        node,
    );
    if let Some(range) = node_ident_range(node) {
        ctx.record_convention_site(expr, range, ConventionSiteKind::ValueCall);
    }
    expr
}

/// What the callee syntax of a call calls.
struct CallTarget<'db> {
    /// The value the function is selected on, or the function value itself
    /// for an `invoke`.
    receiver: Option<ExprId<'db>>,
    name: SmolStr,
    /// `x` of `x.(f)(1)`, the receiver that the function value `f` takes as
    /// its first argument.
    leading_argument: Option<ExprId<'db>>,
    /// The value whose `null` makes a `?.` call `null`.
    safe_on: Option<ExprId<'db>>,
    /// Where source calls a convention function without naming it: the
    /// callee name, which calls an `invoke` when it names a value, or the
    /// whole callee when source writes no name for the call.
    site: Option<(TextRange, ConventionSiteKind)>,
}

/// The target a `KT_CALL_EXPR`'s callee syntax implies.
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
) -> CallTarget<'db> {
    let unnamed = |callee: &SyntaxNode| {
        significant_range(callee).map(|range| (range, ConventionSiteKind::Unnamed))
    };
    let invoke = |function, site| CallTarget {
        receiver: Some(function),
        name: SmolStr::new_inline("invoke"),
        leading_argument: None,
        safe_on: None,
        site,
    };
    let named = |receiver, name_node: &SyntaxNode, safe_on| match node_ident_text(name_node) {
        Some(name) => CallTarget {
            receiver,
            site: node_ident_range(name_node).map(|range| (range, ConventionSiteKind::ValueCall)),
            name,
            leading_argument: None,
            safe_on,
        },
        None => CallTarget {
            receiver,
            name: SmolStr::new_inline("invoke"),
            leading_argument: None,
            safe_on,
            site: unnamed(name_node),
        },
    };
    let Some(callee) = callee_node else {
        return invoke(ctx.absent_expr(node), None);
    };
    match callee.kind() {
        SyntaxKind::KT_NAME_EXPR => named(None, callee, None),
        SyntaxKind::KT_DOT_EXPR | SyntaxKind::KT_SAFE_ACCESS_EXPR => {
            let is_safe = callee.kind() == SyntaxKind::KT_SAFE_ACCESS_EXPR;
            let mut children = callee.children();
            let base = children
                .next()
                .map(|c| lower_expr(ctx, &c))
                .unwrap_or_else(|| ctx.absent_expr(node));
            let safe_on = is_safe.then_some(base);
            // `x.(f)()` and `x.{ }()` select no member: they call a value.
            let function = children.find(|c| {
                matches!(
                    c.kind(),
                    SyntaxKind::KT_PAREN_EXPR | SyntaxKind::KT_LAMBDA_EXPR
                )
            });
            if let Some(function) = function {
                let function = lower_expr(ctx, &function);
                // The call runs only when `x` of `x?.(f)()` is not null.
                let argument = if is_safe {
                    ctx.alloc_expr(Expr::NotNullAssert(base), None)
                } else {
                    base
                };
                return CallTarget {
                    leading_argument: Some(argument),
                    safe_on,
                    ..invoke(function, unnamed(callee))
                };
            }
            named(Some(base), callee, safe_on)
        }
        SyntaxKind::KT_CALL_EXPR if child_node(callee, SyntaxKind::KT_VALUE_ARG_LIST).is_none() => {
            call_target(ctx, node, callee.children().next().as_ref())
        }
        _ => invoke(lower_expr(ctx, callee), unnamed(callee)),
    }
}

/// The type arguments of a call. `f<T> { }` holds them on an inner call node
/// with no value arguments, which [`call_target`] looks through.
fn call_type_args(
    node: &SyntaxNode,
    flattened: Option<&SyntaxNode>,
    target: Option<&SyntaxNode>,
) -> Box<[TypeRef]> {
    let bare_callee = target.filter(|t| {
        t.kind() == SyntaxKind::KT_CALL_EXPR
            && child_node(t, SyntaxKind::KT_VALUE_ARG_LIST).is_none()
    });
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
            // Its annotations and its label come before it, in this order.
            let mut lambda = c.clone();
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
        None => (callee_node.clone(), own_arg_list),
    };
    let CallTarget {
        receiver,
        name: method_name,
        leading_argument,
        safe_on,
        site,
    } = call_target(ctx, node, target_node.as_ref());
    let type_args = call_type_args(node, flattened_inner, target_node.as_ref());

    let (mut args, mut arg_names) = lower_value_args(ctx, arg_list_node.as_ref());
    if let Some(argument) = leading_argument {
        args.insert(0, argument);
        arg_names.insert(0, None);
    }

    // Trailing lambda: `{ ... }`, `label@{ ... }` or `@Ann { ... }`
    let has_trailing_lambda = own_lambda.is_some();
    if let Some(trailing) = own_lambda {
        args.push(lower_expr(ctx, &trailing));
        arg_names.push(None);
    }

    if let Some(receiver_id) = safe_on {
        // Safe-navigated method call: `receiver?.method(args)` is `Call`
        // short-circuited by `receiver`'s nullness, exactly like a
        // safe-navigated property access — the `Call` itself carries the
        // real method signature so overload resolution/name lookup runs
        // the same as it would for the equivalent non-null `.` call. The
        // `SafeCall` owns the syntax, so the `Call` reports there.
        let call = ctx.alloc_expr_reported_at(
            Expr::Call {
                receiver,
                method_name,
                args: args.into_boxed_slice(),
                arg_names: arg_names.into_boxed_slice(),
                type_args,
                outer: None,
            },
            node,
        );
        if has_trailing_lambda {
            ctx.source_map.trailing_lambda_calls.insert(call);
        }
        record_member_name(ctx, call, target_node.as_ref());
        if let Some((range, kind)) = site {
            ctx.record_convention_site(call, range, kind);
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
            type_args,
            outer: None,
        },
        node,
    );
    if has_trailing_lambda {
        ctx.source_map.trailing_lambda_calls.insert(call);
    }
    record_member_name(ctx, call, target_node.as_ref());
    if let Some((range, kind)) = site {
        ctx.record_convention_site(call, range, kind);
    }
    call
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

/// Record where the name that the call or access `expr` selects is written:
/// the name of `target`, the callee of a call, its type arguments aside, or
/// the access itself. An `invoke` of any other value is written nowhere.
fn record_member_name<'db>(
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
                if let Some(name) = node_ident_range(&callee) {
                    ctx.source_map.member_names.insert(expr, name);
                }
                return;
            }
            SyntaxKind::KT_CALL_EXPR
                if child_node(&callee, SyntaxKind::KT_VALUE_ARG_LIST).is_none() =>
            {
                callee.children().next()
            }
            _ => return,
        };
    }
}

fn lower_kt_dot_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let mut children = node.children();
    let Some(receiver_node) = children.next() else {
        let name =
            node_ident_text(node).unwrap_or_else(|| SmolStr::new_static(crate::MISSING_NAME));
        let receiver = ctx.absent_expr(node);
        return ctx.alloc_expr_with_ptr(Expr::FieldAccess { receiver, name }, node);
    };
    let name = node_ident_text(node).unwrap_or_else(|| SmolStr::new_static(crate::MISSING_NAME));

    let receiver = lower_expr(ctx, &receiver_node);
    let access = ctx.alloc_expr_with_ptr(Expr::FieldAccess { receiver, name }, node);
    record_member_name(ctx, access, Some(node));
    access
}

fn lower_kt_safe_access_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    // receiver?.member  → SafeCall { receiver, call: FieldAccess(receiver, name) }
    // receiver?.method() is wrapped by an outer KT_CALL_EXPR that sees this as callee.
    let mut children = node.children();
    let receiver = children
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.absent_expr(node));
    // The member name is a `KT_NAME_REF` token child, or absent in recovery
    // (`s?.`), so the access is always a `FieldAccess` on the receiver, which
    // keeps `SafeCall::call` a `FieldAccess` by construction.
    let name = node_ident_text(node).unwrap_or_else(|| SmolStr::new_static(crate::MISSING_NAME));
    let access = ctx.alloc_expr_reported_at(Expr::FieldAccess { receiver, name }, node);
    record_member_name(ctx, access, Some(node));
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
        .unwrap_or_else(|| ctx.absent_expr(node));
    let indices: Vec<ExprId<'db>> = children.map(|c| lower_expr(ctx, &c)).collect();
    if indices.len() <= 1 {
        let index = indices
            .first()
            .copied()
            .unwrap_or_else(|| ctx.absent_expr(node));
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
pub(super) use lambda::lower_anonymous_class;
