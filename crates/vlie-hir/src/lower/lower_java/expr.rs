// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use vlie_common::SyntaxKind;
use vlie_def::TypeRef;
use vlie_parser::AstNode;
use vlie_parser::SyntaxNode;
use vlie_parser::ast::java::{
    CallExpr, HasArgList, HasClassBody, HasParamList, LambdaExpr, NewExpr,
};

use smallvec::SmallVec;

use super::LoweringCtx;
use super::binary_op_from_kind;
use super::compound_assign_op;
use super::introduced_when;
use super::is_binary_op;
use super::is_compound_assign_op;
use super::is_java_type;
use super::java_type_ref;
use super::lower_block;
use super::lower_expr_or_block;
use super::lower_if_stmt;
use super::lower_param;
use super::lower_switch_expr;
use super::node_ident_range;
use super::node_ident_text;
use super::ptr_of;
use super::record_conflicts;
use crate::lower::util::pattern_is_final;
use crate::lower::{
    parse_char_literal, parse_float_literal, parse_float32_literal, parse_java_int_literal,
};
use crate::scopes::ScopeKind;
use crate::{
    AnonMethodInfo, BinaryOp, Binding, Expr, ExprId, Literal, LiteralKind, PatId, Path, UnaryOp,
};

/// Reinterpret a `NAME_EXPR` (or a dotted `FIELD_ACCESS_EXPR` chain rooted in
/// one) as a `TypeRef::Named` — the qualifier of a plain reference-type class
/// literal (`Foo.class`, `a.b.Foo.class`), which the parser cannot tell apart
/// from a field access at parse time. Collects every `IDENT` token under the
/// node in document (left-to-right) order; the last is the simple name, the
/// rest form the qualifier.
fn name_expr_to_type_ref(node: &SyntaxNode) -> Option<TypeRef> {
    // An annotation on the type, `@A String.class`, names no segment of it.
    let idents: Vec<SmolStr> = node
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| t.kind() == SyntaxKind::IDENT)
        .filter(|t| {
            !t.parent_ancestors()
                .take_while(|a| a != node)
                .any(|a| a.kind() == SyntaxKind::ANNOTATION)
        })
        .map(|t| SmolStr::new(t.text()))
        .collect();
    let (name, qualifier) = idents.split_last()?;
    Some(TypeRef::named(
        qualifier
            .iter()
            .map(|s| vlie_def::Name::new(s.as_str()))
            .collect::<Vec<_>>(),
        vlie_def::Name::new(name.as_str()),
    ))
}

/// Lower one Java expression, taking one level of the thread's recursion
/// budget for it (REQ-9889).
pub(crate) fn lower_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let Some(_depth) = vlie_common::depth::enter() else {
        return ctx.depth_exceeded(node, vlie_common::Language::Java);
    };
    lower_expr_at_depth(ctx, node)
}

fn lower_expr_at_depth<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    match node.kind() {
        SyntaxKind::ERROR => ctx.alloc_expr_with_ptr(Expr::Missing, node),
        SyntaxKind::LITERAL_EXPR => lower_literal_expr(ctx, node),
        SyntaxKind::NAME_EXPR => lower_name_expr(ctx, node),
        SyntaxKind::THIS_EXPR => {
            let qualifier = keyword_qualifier(node);
            ctx.alloc_expr_with_ptr(Expr::This { qualifier }, node)
        }
        SyntaxKind::SUPER_EXPR => {
            let qualifier = keyword_qualifier(node);
            ctx.alloc_expr_with_ptr(Expr::Super { qualifier }, node)
        }
        SyntaxKind::CLASS_LITERAL_EXPR => {
            // `int[].class`/`String[].class` parse their qualifier as a real
            // type node (`ARRAY_TYPE`/`PRIMITIVE_TYPE`/`CLASS_TYPE`). A plain
            // `Foo.class` is lexically identical to a field access, so the
            // parser produces an expression-shaped qualifier instead — a
            // `NAME_EXPR` for a simple name, a `FIELD_ACCESS_EXPR` for a
            // dotted one (`Enhance.InvokeSuper.class`) — which is
            // reinterpreted as a type reference here rather than silently
            // falling through to `TypeRef::Error`.
            let type_ref = node
                .children()
                .find(|c| is_java_type(c.kind()))
                .map(|t| java_type_ref(&t))
                .or_else(|| {
                    node.children()
                        .find(|c| {
                            matches!(
                                c.kind(),
                                SyntaxKind::NAME_EXPR | SyntaxKind::FIELD_ACCESS_EXPR
                            )
                        })
                        .and_then(|n| name_expr_to_type_ref(&n))
                })
                .unwrap_or(TypeRef::Error);
            ctx.alloc_expr_with_ptr(Expr::ClassLiteral(type_ref), node)
        }
        SyntaxKind::BINARY_EXPR => lower_binary_expr(ctx, node),
        SyntaxKind::UNARY_EXPR => lower_unary_expr(ctx, node),
        SyntaxKind::POSTFIX_EXPR => lower_postfix_expr(ctx, node),
        SyntaxKind::ASSIGN_EXPR => lower_assign_expr(ctx, node),
        SyntaxKind::TERNARY_EXPR => lower_ternary_expr(ctx, node),
        SyntaxKind::CAST_EXPR => lower_cast_expr(ctx, node),
        SyntaxKind::INSTANCEOF_EXPR => lower_instanceof_expr(ctx, node),
        SyntaxKind::CALL_EXPR => lower_call_expr(ctx, node),
        SyntaxKind::FIELD_ACCESS_EXPR => lower_field_access_expr(ctx, node),
        SyntaxKind::ARRAY_ACCESS_EXPR => lower_array_access_expr(ctx, node),
        SyntaxKind::NEW_EXPR => lower_new_expr(ctx, node),
        SyntaxKind::NEW_ARRAY_EXPR => lower_new_array_expr(ctx, node),
        SyntaxKind::ARRAY_INIT_EXPR => lower_array_init_expr(ctx, node),
        SyntaxKind::LAMBDA_EXPR => lower_lambda_expr(ctx, node),
        SyntaxKind::METHOD_REF_EXPR => lower_method_ref_expr(ctx, node),
        SyntaxKind::SWITCH_EXPR => lower_switch_expr(ctx, node),
        SyntaxKind::PAREN_EXPR => {
            // Parenthesized expression — lower the inner expression, and keep
            // that it stood in parentheses (`BodySourceMap::parenthesized`).
            // Recovery-only parentheses with only a parser ERROR child have no semantic
            // child; lower that ERROR so Missing keeps the recovery source pointer.
            match node.children().next() {
                Some(child) => {
                    let inner = lower_expr(ctx, &child);
                    ctx.source_map
                        .parenthesized
                        .insert(inner, node.text_range());
                    inner
                }
                None => ctx.alloc_expr_with_ptr(Expr::Missing, node),
            }
        }
        SyntaxKind::BLOCK => lower_block(ctx, node),
        // If statements can appear as expressions in switch rules.
        SyntaxKind::IF_STMT => lower_if_stmt(ctx, node),
        _ => ctx.alloc_expr_with_ptr(Expr::Missing, node),
    }
}

/// The class name before `.this` or `.super` (`Outer.this`, `Seq.super`),
/// the keyword node's only child, with the trivia left out.
fn keyword_qualifier(node: &SyntaxNode) -> Option<SmolStr> {
    node.first_child().map(|q| {
        let text: String = q
            .descendants_with_tokens()
            .filter_map(|e| e.into_token())
            .filter(|t| !t.kind().is_trivia())
            .map(|t| t.text().to_string())
            .collect();
        SmolStr::new(text)
    })
}

fn lower_literal_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let kind = node.children_with_tokens().find_map(|it| match it {
        rowan::NodeOrToken::Token(t) => {
            let text = t.text();
            match t.kind() {
                SyntaxKind::INT_LITERAL | SyntaxKind::BIG_INT_LITERAL => {
                    Some(LiteralKind::Int(parse_java_int_literal(text)))
                }
                SyntaxKind::LONG_LITERAL => Some(LiteralKind::Long(parse_java_int_literal(text))),
                SyntaxKind::FLOAT_LITERAL => Some(LiteralKind::Float(parse_float32_literal(text))),
                SyntaxKind::DOUBLE_LITERAL => Some(LiteralKind::Double(parse_float_literal(text))),
                SyntaxKind::CHAR_LITERAL => Some(LiteralKind::Char(parse_char_literal(text))),
                SyntaxKind::STRING_LITERAL | SyntaxKind::TEXT_BLOCK => Some(LiteralKind::String(
                    vlie_parser::lexer::java_literal::java_string_value(t.kind(), text).into(),
                )),
                SyntaxKind::BOOL_LITERAL => Some(LiteralKind::Bool(text == "true")),
                SyntaxKind::NULL_LITERAL => Some(LiteralKind::Null),
                _ => None,
            }
        }
        _ => None,
    });
    let kind = kind.unwrap_or(LiteralKind::Null);
    ctx.alloc_expr_with_ptr(Expr::Literal(Literal { kind }), node)
}

fn lower_name_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    // An annotated qualified name in value position (e.g. `@A C.f`) parses as
    // `NAME_EXPR { CLASS_TYPE { ANNOTATION, NAME_REF, DOT, NAME_REF } }`.
    // Lower its name segments as a path / field-access chain instead of Missing.
    if let Some(class_type) = node.children().find(|c| c.kind() == SyntaxKind::CLASS_TYPE)
        && let Some(expr) = lower_class_type_as_name(ctx, node, &class_type)
    {
        return expr;
    }
    // A name expression with no identifier, such as a primitive type standing
    // as a value (`Object c = int;`, the syntax error J01089), wraps its
    // misplaced tokens in a parser `ERROR` child; bind `Expr::Missing` to that
    // `ERROR` node so the HIR source map honours REQ-2606.
    let Some(name) = node_ident_text(node) else {
        let err = node.children().find(|c| c.kind() == SyntaxKind::ERROR);
        return ctx.alloc_expr_with_ptr(Expr::Missing, err.as_ref().unwrap_or(node));
    };
    ctx.alloc_expr_with_ptr(
        Expr::Path(Path {
            segments: Box::new([name]),
        }),
        node,
    )
}

fn lower_class_type_as_name<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
    class_type: &SyntaxNode,
) -> Option<ExprId<'db>> {
    // The full expression owns NAME_EXPR. Each intermediate receiver has
    // its own NAME_REF so both directions of the source map stay unique.
    let mut names = class_type
        .children()
        .filter(|c| c.kind() == SyntaxKind::NAME_REF)
        .filter_map(|nr| node_ident_text(&nr).map(|name| (nr, name)))
        .peekable();
    let (first, name) = names.next()?;
    let mut expr = ctx.alloc_expr_with_ptr(
        Expr::Path(Path {
            segments: Box::new([name]),
        }),
        if names.peek().is_some() { &first } else { node },
    );
    while let Some((segment, name)) = names.next() {
        expr = ctx.alloc_expr_with_ptr(
            Expr::FieldAccess {
                receiver: expr,
                name,
            },
            if names.peek().is_some() {
                &segment
            } else {
                node
            },
        );
    }
    Some(expr)
}

fn lower_binary_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let op_token = node.children_with_tokens().find_map(|it| match it {
        rowan::NodeOrToken::Token(t) if is_binary_op(t.kind()) => Some(t),
        _ => None,
    });
    // If no recognized operator token is present (e.g. CST error recovery), produce Missing
    // before lowering an operand, so no operand is left unreachable in the arena.
    let Some((op, op_range)) =
        op_token.and_then(|t| binary_op_from_kind(t.kind()).map(|op| (op, t.text_range())))
    else {
        return ctx.alloc_expr_with_ptr(Expr::Missing, node);
    };
    let mut children = node.children();
    let lhs = children
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));
    // JLS 6.3.1.1, 6.3.1.2: the right operand of `&&` sees what the left
    // introduces when true, and that of `||` what it introduces when false.
    let seen = match op {
        BinaryOp::And => introduced_when(ctx, lhs, true),
        BinaryOp::Or => introduced_when(ctx, lhs, false),
        _ => SmallVec::new(),
    };
    let pushed = ctx.push_pattern_scope(&seen);
    let rhs = children
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));
    ctx.pop_pattern_scope(pushed);
    // JLS 6.3.1.1, 6.3.1.2: neither operand may introduce a pattern variable
    // of a name the other introduces on the same outcome; the outcome the
    // right operand sees was checked as a redeclaration in its scope.
    let unseen = match op {
        BinaryOp::And => Some(false),
        BinaryOp::Or => Some(true),
        _ => None,
    };
    if let Some(when) = unseen {
        let left = introduced_when(ctx, lhs, when);
        let right = introduced_when(ctx, rhs, when);
        record_conflicts(ctx, op_range, &[(&left, &right)]);
    }
    ctx.alloc_expr_with_ptr(Expr::BinaryOp { lhs, rhs, op }, node)
}

fn lower_unary_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let is_inc = node
        .children_with_tokens()
        .any(|it| matches!(&it, rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::PLUS_PLUS));
    let is_dec = node.children_with_tokens().any(
        |it| matches!(&it, rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::MINUS_MINUS),
    );

    if is_inc || is_dec {
        // Prefix ++/--: use dedicated variants (distinct from postfix, which returns old value).
        let target = node
            .children()
            .next()
            .map(|c| lower_expr(ctx, &c))
            .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));
        let expr = if is_inc {
            Expr::PreIncrement { target }
        } else {
            Expr::PreDecrement { target }
        };
        ctx.alloc_expr_with_ptr(expr, node)
    } else {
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
            .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));
        ctx.alloc_expr_with_ptr(Expr::UnaryOp { expr, op }, node)
    }
}

fn lower_postfix_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    // Postfix x++ / x-- evaluate to the *old* value of x, then mutate x.
    // Use dedicated Expr variants so type inference can distinguish them from
    // prefix ++x / --x (which evaluate to the new value).
    let is_inc = node
        .children_with_tokens()
        .any(|it| matches!(&it, rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::PLUS_PLUS));
    let is_dec = node.children_with_tokens().any(
        |it| matches!(&it, rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::MINUS_MINUS),
    );
    // Neither `++` nor `--` (e.g. CST error recovery): no operator to lower.
    if !is_inc && !is_dec {
        return ctx.alloc_expr_with_ptr(Expr::Missing, node);
    }
    let target = node
        .children()
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));
    let expr = if is_inc {
        Expr::PostIncrement { target }
    } else {
        Expr::PostDecrement { target }
    };
    ctx.alloc_expr_with_ptr(expr, node)
}

fn lower_assign_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let mut children = node.children();
    let target = children
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));
    let op_token = node.children_with_tokens().find_map(|it| match it {
        rowan::NodeOrToken::Token(t) if is_compound_assign_op(t.kind()) => Some(t.kind()),
        _ => None,
    });
    let value = children
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));

    if let Some(op_kind) = op_token {
        // op_kind was gated by is_compound_assign_op, so compound_assign_op is always Some.
        let op =
            compound_assign_op(op_kind).expect("invariant: op_kind passes is_compound_assign_op");
        ctx.alloc_expr_with_ptr(Expr::CompoundAssign { target, value, op }, node)
    } else {
        ctx.alloc_expr_with_ptr(Expr::Assign { target, value }, node)
    }
}

fn lower_ternary_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let mut children = node.children();
    let condition = children
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));
    // JLS 6.3.1.4: the second operand sees what the condition introduces
    // when true, the third what it introduces when false, and the whole
    // expression introduces nothing.
    let when_true = introduced_when(ctx, condition, true);
    let pushed = ctx.push_pattern_scope(&when_true);
    let then_branch = children
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));
    ctx.pop_pattern_scope(pushed);
    let when_false = introduced_when(ctx, condition, false);
    let pushed = ctx.push_pattern_scope(&when_false);
    let else_branch = children
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));
    ctx.pop_pattern_scope(pushed);
    // JLS 6.3.1.4: the operands may not introduce a pattern variable of one
    // name in these pairs, where neither sees the other's.
    if let Some(question) = node.children_with_tokens().find_map(|it| match it {
        rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::QUESTION => Some(t.text_range()),
        _ => None,
    }) {
        let [a_true, b_true, c_true] =
            [condition, then_branch, else_branch].map(|e| introduced_when(ctx, e, true));
        let [b_false, c_false] = [then_branch, else_branch].map(|e| introduced_when(ctx, e, false));
        record_conflicts(
            ctx,
            question,
            &[
                (&a_true, &c_true),
                (&a_true, &c_false),
                (&when_false, &b_true),
                (&when_false, &b_false),
                (&b_true, &c_true),
                (&b_false, &c_false),
            ],
        );
    }
    ctx.alloc_expr_with_ptr(
        Expr::If {
            condition,
            then_branch,
            else_branch: Some(else_branch),
        },
        node,
    )
}

fn lower_cast_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    // `(A & B) e` casts to the intersection of its types (JLS 15.16).
    let mut types: Vec<TypeRef> = node
        .children()
        .filter(|c| is_java_type(c.kind()))
        .map(|t| java_type_ref(&t))
        .collect();
    let target_type = match types.len() {
        0 => TypeRef::Error,
        1 => types.remove(0),
        _ => TypeRef::Intersection(types.into_boxed_slice()),
    };
    let expr = node
        .children()
        .find(|c| c.kind() != SyntaxKind::ANNOTATION && !is_java_type(c.kind()))
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));
    ctx.alloc_expr_with_ptr(
        Expr::Cast {
            expr,
            target_type,
            safe: false,
        },
        node,
    )
}

fn lower_instanceof_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let mut children = node.children();
    let expr = children
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));
    // The right side is a TYPE_PATTERN node (even without a binding variable),
    // or a RECORD_PATTERN, which lowers to the pattern a switch arm would.
    let right = children.find(|c| {
        matches!(
            c.kind(),
            SyntaxKind::TYPE_PATTERN | SyntaxKind::RECORD_PATTERN
        )
    });
    if let Some(record) = right
        .as_ref()
        .filter(|r| r.kind() == SyntaxKind::RECORD_PATTERN)
    {
        let target_type = record
            .children()
            .next()
            .filter(|c| is_java_type(c.kind()))
            .map(|t| java_type_ref(&t))
            .unwrap_or(TypeRef::Error);
        // The pattern's bindings are declared in a scope of their own; the
        // scopes JLS 6.3.1 gives them hold them (see `introduction`).
        ctx.push_scope(ScopeKind::Pattern);
        let pattern = super::lower_pattern_node(ctx, record);
        ctx.pop_scope();
        return ctx.alloc_expr_with_ptr(
            Expr::TypeCheck {
                expr,
                target_type,
                negated: false,
                binding: None,
                pattern: Some(pattern),
            },
            node,
        );
    }
    let type_pattern = right;
    let target_type = type_pattern
        .as_ref()
        .and_then(|tp| tp.children().find(|c| is_java_type(c.kind())))
        .map(|t| java_type_ref(&t))
        .unwrap_or(TypeRef::Error);
    ctx.push_scope(ScopeKind::Pattern);
    let binding = type_pattern.as_ref().and_then(|tp| {
        node_ident_text(tp).map(|name| {
            ctx.alloc_binding(
                Binding {
                    name,
                    // A pattern variable is an ordinary local, mutable unless
                    // it says `final`. JEP 394 (final in Java 16) dropped the
                    // implicit finality earlier previews gave these, so
                    // `if (o instanceof Obj x) { x = other; }` is legal —
                    // jackson-databind reassigns both an `instanceof` and a
                    // `switch` pattern variable.
                    is_mutable: !pattern_is_final(tp),
                    annotations: Box::new([]),
                },
                Some(ptr_of(tp)),
                node_ident_range(tp),
            )
        })
    });
    ctx.pop_scope();
    let negated = false;
    ctx.alloc_expr_with_ptr(
        Expr::TypeCheck {
            expr,
            target_type,
            negated,
            binding,
            pattern: None,
        },
        node,
    )
}

fn lower_call_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    // CALL_EXPR has structure: receiver.method(args) or method(args).
    //
    // A qualified call `obj.method(...)` nests its callee as a FIELD_ACCESS_EXPR
    // (`CallExpr = receiver:Expr ArgList`): children are `FIELD_ACCESS_EXPR`,
    // `ARG_LIST` — see the FIELD_ACCESS_EXPR branch below. A bare `method(...)`
    // call has children `method` (NAME_EXPR) and `ARG_LIST`.
    //
    // Two qualified forms stay *flat* (a direct DOT token child of CALL_EXPR):
    // an explicit method type-arg list `obj.<T>method(...)` and qualified
    // outer-class `obj.super(...)`/`obj.this(...)` constructor calls. The
    // presence of a direct DOT token child discriminates those flat forms; in
    // them the method name is never itself a child node.
    let mut children = node.children();
    let first = children.next();

    let has_dot = node
        .children_with_tokens()
        .any(|it| matches!(&it, rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::DOT));
    // A bare `this(...)`/`super(...)` constructor-delegation call parses its
    // keyword as a `THIS_EXPR`/`SUPER_EXPR` *node* (`CALL_EXPR { THIS_EXPR {
    // THIS_KW }, ARG_LIST }`), one level deeper than `CALL_EXPR`'s own direct
    // children — so a bare `SUPER_KW`/`THIS_KW` token scan over
    // `children_with_tokens()` never matches it; only the qualified
    // `obj.this(...)`/`obj.super(...)` form keeps the keyword as CALL_EXPR's
    // own direct token (after the `DOT`). Check both shapes.
    let has_super = node
        .children_with_tokens()
        .any(|it| matches!(&it, rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::SUPER_KW))
        || first
            .as_ref()
            .is_some_and(|f| f.kind() == SyntaxKind::SUPER_EXPR);
    let has_this = node
        .children_with_tokens()
        .any(|it| matches!(&it, rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::THIS_KW))
        || first
            .as_ref()
            .is_some_and(|f| f.kind() == SyntaxKind::THIS_EXPR);

    // Detect the method name from `super`/`this` tokens when there's no
    // receiver-qualified method name to extract.
    let super_or_this_name = || {
        if has_super {
            SmolStr::new_inline("super")
        } else if has_this {
            SmolStr::new_inline("this")
        } else {
            SmolStr::new_inline("call")
        }
    };

    // The token naming the method, where a diagnostic about the callee goes.
    let name_range = if has_dot {
        super::super::util::node_ident_range(node)
    } else {
        first.as_ref().and_then(|f| match f.kind() {
            SyntaxKind::FIELD_ACCESS_EXPR | SyntaxKind::NAME_EXPR => {
                super::super::util::node_ident_range(f)
            }
            SyntaxKind::TYPE_ARG_LIST => super::super::util::node_ident_range(node),
            _ => None,
        })
    };
    // The `.` that selects the method: the call's own, or that of the field
    // access the parser nests the callee in.
    let selection = if has_dot {
        Some(node)
    } else {
        first
            .as_ref()
            .filter(|f| f.kind() == SyntaxKind::FIELD_ACCESS_EXPR)
    };
    let selection_dot = selection.and_then(|n| {
        n.children_with_tokens()
            .filter_map(|e| e.into_token())
            .filter(|t| t.kind() == SyntaxKind::DOT)
            .last()
            .map(|dot| dot.text_range())
    });
    // `outer.<T>super(...)`, a qualified superclass constructor invocation
    // with type arguments, parses flat with no method name. It invokes a
    // constructor like `outer.super(...)`, which parses as a `SUPER_EXPR`
    // callee, so both lower as the constructor delegation `super(...)`
    // (JLS 8.8.7.1), not as a method named `super` of the outer instance.
    let qualified_constructor_call =
        has_dot && (has_super || has_this) && node_ident_text(node).is_none();
    // The outer instance of `outer.super(...)` is the flat form's first node,
    // or the qualifier inside the `SUPER_EXPR` callee; it is lowered before
    // the arguments, which it is evaluated before.
    let outer = if qualified_constructor_call && has_super {
        first.as_ref().map(|f| lower_expr(ctx, f))
    } else if has_super && !has_dot {
        first
            .as_ref()
            .filter(|f| f.kind() == SyntaxKind::SUPER_EXPR)
            .and_then(|f| f.children().next())
            .map(|qualifier| lower_expr(ctx, &qualifier))
    } else {
        None
    };
    let (receiver, method_name) = if has_dot && !qualified_constructor_call {
        // Qualified call: `obj.method(...)` or `obj.<T>method(...)`. The
        // receiver is always the first child node (before the DOT).
        let recv = first
            .as_ref()
            .map(|f| lower_expr(ctx, f))
            .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));
        let name = node_ident_text(node).unwrap_or_else(super_or_this_name);
        (Some(recv), name)
    } else if has_super || has_this {
        // Bare constructor-delegation call `this(...)`/`super(...)` — no
        // receiver, regardless of whatever node (an `ARG_LIST`, or a
        // `TYPE_ARG_LIST` for `<T>this(...)`) happens to be CALL_EXPR's
        // first *node* child, since `THIS_KW`/`SUPER_KW` is a bare token, not
        // itself a node. Without this branch, the generic
        // "unrecognized-shape → receiver.invoke()" fallback below mistook
        // the `ARG_LIST` itself for a receiver expression and lowered every
        // bare `this()`/`super()` delegation call as a synthetic
        // `<ARG_LIST>.invoke()` — misreporting every one as an unresolved
        // `invoke` method (J06005), since Java has no `invoke` convention.
        (None, super_or_this_name())
    } else if let Some(first) = first {
        if first.kind() == SyntaxKind::FIELD_ACCESS_EXPR {
            // Primary qualified-call path: `obj.method(...)` nests the callee in a
            // FIELD_ACCESS_EXPR. The receiver is the FA's first child; the method
            // name is the FA's own IDENT.
            let mut fa_children = first.children();
            let recv = fa_children
                .next()
                .map(|c| lower_expr(ctx, &c))
                .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));
            let name = node_ident_text(&first).unwrap_or_else(|| SmolStr::new_inline("call"));
            (Some(recv), name)
        } else if first.kind() == SyntaxKind::TYPE_ARG_LIST {
            // `<T>method(...)` — no receiver; discard the type args and use
            // the call's own identifier, which follows them, as the callee
            // name. (`<T>this(...)`/`<T>super(...)` are already handled by
            // the `has_super || has_this` branch above.)
            let name = node_ident_text(node).unwrap_or_else(|| SmolStr::new_inline("call"));
            (None, name)
        } else if first.kind() == SyntaxKind::NAME_EXPR {
            let name = node_ident_text(&first).unwrap_or_else(|| SmolStr::new_inline("call"));
            (None, name)
        } else {
            let recv = lower_expr(ctx, &first);
            (Some(recv), SmolStr::new_inline("invoke"))
        }
    } else {
        (None, super_or_this_name())
    };

    let args: Vec<ExprId<'db>> = CallExpr::cast(node.clone())
        .and_then(|c| c.arg_list())
        // ArgList has no typed expr iterator; iterate raw children so ERROR
        // recovery children are still lowered (preserving source pointers).
        .map(|al| {
            al.syntax()
                .children()
                .map(|c| lower_expr(ctx, &c))
                .collect()
        })
        .unwrap_or_default();

    let arg_names = vec![None; args.len()].into_boxed_slice();
    let id = ctx.alloc_expr_with_ptr(
        Expr::Call {
            receiver,
            method_name,
            args: args.into_boxed_slice(),
            arg_names,
            type_args: call_type_args(node),
            outer,
        },
        node,
    );
    if let Some(range) = name_range {
        ctx.source_map.member_names.insert(id, range);
    }
    if let Some(open) = node
        .children()
        .find(|c| c.kind() == SyntaxKind::ARG_LIST)
        .and_then(|list| {
            list.children_with_tokens()
                .filter_map(|e| e.into_token())
                .find(|t| t.kind() == SyntaxKind::L_PAREN)
        })
    {
        ctx.source_map
            .invocation_sites
            .insert(id, open.text_range());
    }
    if let Some(dot) = selection_dot {
        ctx.source_map.method_selection_sites.insert(id, dot);
    }
    id
}

/// Extract explicit type arguments of a call (`obj.<String>m(...)`) from the
/// `TYPE_ARG_LIST` the parser leaves as a flat child of the `CALL_EXPR`. Empty
/// when the call has no witness type arguments. Mirrors the collector's
/// `java_type_arg_list`: each argument is wrapped in a `TYPE_ARG` node.
fn call_type_args(node: &SyntaxNode) -> Box<[TypeRef]> {
    fn is_arg_type(kind: SyntaxKind) -> bool {
        matches!(
            kind,
            SyntaxKind::CLASS_TYPE
                | SyntaxKind::PRIMITIVE_TYPE
                | SyntaxKind::ARRAY_TYPE
                | SyntaxKind::WILDCARD_TYPE
                | SyntaxKind::VAR_TYPE
        )
    }
    let Some(list) = node
        .children()
        .find(|c| c.kind() == SyntaxKind::TYPE_ARG_LIST)
    else {
        return Box::new([]);
    };
    list.children()
        .filter_map(|c| match c.kind() {
            // In a call's `TYPE_ARG_LIST` the argument is a `TYPE_ARG` wrapping
            // either a full type node or (the common shape for `<String>`) a bare
            // `NAME_REF`.
            SyntaxKind::TYPE_ARG => c.children().find_map(|g| match g.kind() {
                k if is_arg_type(k) => Some(java_type_ref(&g)),
                SyntaxKind::NAME_REF => Some(named_type_ref(&g)),
                _ => None,
            }),
            SyntaxKind::NAME_REF => Some(named_type_ref(&c)),
            k if is_arg_type(k) => Some(java_type_ref(&c)),
            _ => None,
        })
        .collect()
}

/// Build a simple `TypeRef::Named` from a bare `NAME_REF` type-argument node.
fn named_type_ref(node: &SyntaxNode) -> TypeRef {
    TypeRef::named(
        [],
        vlie_def::Name::new(node_ident_text(node).unwrap_or_else(|| SmolStr::new_inline("_"))),
    )
}

fn lower_field_access_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    // In a field-initialization body, `this.x` names a tracked blank `final`
    // field whatever a local named `x` shadows (JLS 16).
    if !ctx.this_fields.is_empty()
        && let Some(first) = node.children().next()
        && first.kind() == SyntaxKind::THIS_EXPR
        && first.children().next().is_none()
        && let Some(name) = node_ident_text(node)
        && let Some(&binding) = ctx.this_fields.get(&name)
    {
        let id = ctx.alloc_expr_with_ptr(Expr::LocalRef(binding), node);
        record_selection_site(ctx, id, node, SyntaxKind::DOT);
        return id;
    }
    let mut children = node.children();
    let receiver = children
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));
    let name = node_ident_text(node).unwrap_or_else(|| SmolStr::new_static(crate::MISSING_NAME));
    let id = ctx.alloc_expr_with_ptr(Expr::FieldAccess { receiver, name }, node);
    if let Some(range) = super::super::util::node_ident_range(node) {
        ctx.source_map.member_names.insert(id, range);
    }
    record_selection_site(ctx, id, node, SyntaxKind::DOT);
    id
}

/// Records the last `token` among `node`'s own tokens as the selection site
/// javac reports a diagnostic about `id`'s value at: a field access's `.`
/// before the selected name, or an array access's `[`.
fn record_selection_site<'db>(
    ctx: &mut LoweringCtx<'db>,
    id: ExprId<'db>,
    node: &SyntaxNode,
    token: SyntaxKind,
) {
    if let Some(site) = node
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| t.kind() == token)
        .last()
    {
        ctx.source_map.selection_sites.insert(id, site.text_range());
    }
}

fn lower_array_access_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let mut children = node.children();
    let base = children
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));
    let index = children
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));
    let id = ctx.alloc_expr_with_ptr(Expr::Index { base, index }, node);
    record_selection_site(ctx, id, node, SyntaxKind::L_BRACKET);
    id
}

fn lower_new_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let new_expr = NewExpr::cast(node.clone());
    // A *qualified* creation (`outer.new Inner()`, JLS §15.9) parses with the
    // outer instance as the node's first child, ahead of the `new` keyword. It
    // is lowered like any other operand: it is evaluated, and `Inner` is a
    // member type of *its* type, not of whatever is in lexical scope here.
    let outer = node
        .children_with_tokens()
        .take_while(|e| e.kind() != SyntaxKind::NEW_KW)
        .filter_map(|e| e.into_node())
        .last()
        .map(|q| lower_expr(ctx, &q));
    // Type lookup stays raw: is_java_type covers more kinds than NewExpr::type_().
    let type_ref = node
        .children()
        .find(|c| is_java_type(c.kind()))
        .map(|t| java_type_ref(&t))
        .unwrap_or(TypeRef::Error);
    let args: Vec<ExprId<'db>> = new_expr
        .as_ref()
        .and_then(|n| n.arg_list())
        // ArgList has no typed expr iterator; iterate raw children so ERROR
        // recovery children are still lowered (preserving source pointers).
        .map(|al| {
            al.syntax()
                .children()
                .map(|c| lower_expr(ctx, &c))
                .collect()
        })
        .unwrap_or_default();
    let class_body = new_expr.as_ref().and_then(|n| n.class_body());
    // The constructor type arguments, `new <String>C(..)`, stand after the
    // `new` as the creation's own child; the created class's arguments are
    // its `CLASS_TYPE`'s (JLS 15.9).
    let type_args = call_type_args(node);

    let id = if let Some(class_body) = class_body.as_ref() {
        let anon_type_id = alloc_anonymous_creation(
            ctx,
            node,
            class_body.syntax(),
            type_ref.clone(),
            has_diamond(node),
            outer.is_some(),
        );
        ctx.alloc_expr_with_ptr(
            Expr::NewAnonymous {
                base_type: type_ref,
                args: args.into_boxed_slice(),
                type_args,
                anonymous_type_id: anon_type_id,
                outer,
            },
            node,
        )
    } else {
        ctx.alloc_expr_with_ptr(
            Expr::New {
                type_ref,
                args: args.into_boxed_slice(),
                type_args,
                outer,
                diamond: has_diamond(node),
            },
            node,
        )
    };
    if let Some(new_kw) = node
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| t.kind() == SyntaxKind::NEW_KW)
    {
        ctx.source_map
            .invocation_sites
            .insert(id, new_kw.text_range());
    }
    id
}

/// Record the anonymous class `class_body` declares, created by `node`, a
/// `NEW_EXPR` or an `ENUM_CONSTANT`, as a subclass of `base_type`, and
/// return its type. Its methods, fields and initializer blocks are each
/// lowered as a body of its own, through a `FunctionLoc` whose path ends in
/// this class and the member. `qualified` says the creation names an outer
/// instance, `outer.new Inner() {}`.
fn alloc_anonymous_creation<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
    class_body: &SyntaxNode,
    base_type: TypeRef,
    diamond: bool,
    qualified: bool,
) -> vlie_salsa::TypeId<'db> {
    let methods: Box<[AnonMethodInfo]> = class_body
        .children()
        .filter(|c| c.kind() == SyntaxKind::METHOD_DECL)
        .map(|m| AnonMethodInfo {
            name: node_ident_text(&m).unwrap_or_else(|| SmolStr::new_inline("_")),
            cst_ptr: ptr_of(&m),
            has_expression_body: false, // Java methods always use block bodies
        })
        .collect();
    let bodies = super::inner_bodies(class_body);
    ctx.record_unlowered_capture_names(class_body);
    let anon_type_id =
        ctx.alloc_anonymous_class(base_type, Box::new([]), diamond, node, methods, bodies);
    let anon_index = ctx.anonymous_classes.len() as u32 - 1;
    ctx.anonymous_classes[anon_index as usize].qualified = qualified;
    super::register_anonymous_member_types(ctx, class_body, anon_index);
    anon_type_id
}

/// Lower the enum constant `node` of the enum `enum_name` as the class
/// instance creation that initializes it, `new E(args)`, or `new E(args) {
/// ... }` for a constant with a class body, as javac attributes it
/// (`JavacParser.enumeratorDeclaration`, `Attr.visitNewClass`): its
/// arguments select a constructor of the enum, and its class body is an
/// anonymous class extending the enum (JLS 8.9.1). javac's tree of the
/// creation starts at the `(` that opens the arguments, or at the constant's
/// name when there are none, and reports a diagnostic about the creation
/// there, so the creation maps to its argument list or its name.
pub(crate) fn lower_enum_constant<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
    enum_name: &str,
) -> ExprId<'db> {
    let type_ref = TypeRef::Named {
        qualifier: Box::new([]),
        name: vlie_def::Name::new(enum_name),
        type_args: Box::new([]),
        qualifier_args: Box::new([]),
        nullable: vlie_types::Nullability::NotNull,
    };
    let arg_list = node.children().find(|c| c.kind() == SyntaxKind::ARG_LIST);
    let args: Box<[ExprId<'db>]> = arg_list
        .iter()
        .flat_map(|al| al.children())
        .map(|c| lower_expr(ctx, &c))
        .collect();
    let site = arg_list
        .clone()
        .or_else(|| node.children().find(|c| c.kind() == SyntaxKind::NAME))
        .unwrap_or_else(|| node.clone());
    let class_body = node.children().find(|c| c.kind() == SyntaxKind::CLASS_BODY);
    let id = match class_body {
        Some(class_body) => {
            let anonymous_type_id =
                alloc_anonymous_creation(ctx, node, &class_body, type_ref.clone(), false, false);
            ctx.alloc_expr_with_ptr(
                Expr::NewAnonymous {
                    base_type: type_ref,
                    args,
                    type_args: Box::new([]),
                    anonymous_type_id,
                    outer: None,
                },
                &site,
            )
        }
        None => ctx.alloc_expr_with_ptr(
            Expr::New {
                type_ref,
                args,
                type_args: Box::new([]),
                outer: None,
                diamond: false,
            },
            &site,
        ),
    };
    let invocation = arg_list
        .as_ref()
        .and_then(|al| al.first_token())
        .filter(|t| t.kind() == SyntaxKind::L_PAREN)
        .map(|t| t.text_range())
        .or_else(|| node_ident_range(node));
    if let Some(invocation) = invocation {
        ctx.source_map.invocation_sites.insert(id, invocation);
    }
    id
}

/// Whether a class instance creation's type arguments are a diamond, `<>`: a
/// type argument list on the created type, a child of its `CLASS_TYPE`, that
/// holds no type. A `TYPE_ARG_LIST` deeper in the creation, such as one on a
/// nested `new` in the arguments, is some other expression's.
fn has_diamond(node: &SyntaxNode) -> bool {
    node.children()
        .filter(|c| c.kind() == SyntaxKind::CLASS_TYPE)
        .flat_map(|t| t.children())
        .filter(|c| c.kind() == SyntaxKind::TYPE_ARG_LIST)
        .any(|list| {
            !list.children().any(|c| {
                matches!(
                    c.kind(),
                    SyntaxKind::TYPE_ARG
                        | SyntaxKind::CLASS_TYPE
                        | SyntaxKind::PRIMITIVE_TYPE
                        | SyntaxKind::ARRAY_TYPE
                        | SyntaxKind::WILDCARD_TYPE
                )
            })
        })
}

fn lower_new_array_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let mut element_type = node
        .children()
        .find(|c| is_java_type(c.kind()))
        .map(|t| java_type_ref(&t))
        .unwrap_or(TypeRef::Error);
    let mut dimensions: Vec<ExprId<'db>> = Vec::new();
    let mut initializer = None;
    for c in node.children() {
        if matches!(
            c.kind(),
            SyntaxKind::ANNOTATION | SyntaxKind::DIMENSIONS | SyntaxKind::TYPE_ARG_LIST
        ) || is_java_type(c.kind())
        {
            continue;
        }
        let lowered = lower_expr(ctx, &c);
        if c.kind() == SyntaxKind::ARRAY_INIT_EXPR && initializer.is_none() {
            initializer = Some(lowered);
        } else {
            dimensions.push(lowered);
        }
    }
    // `new String[n][]` (JLS §15.10.1) declares a rank-2 array from a single
    // *sized* dimension: the trailing `[]` pairs carry no expression, so they
    // are invisible among the child nodes above and the whole creation used to
    // type as `String[]`. The parser emits every bracket flat into
    // `NEW_ARRAY_EXPR`, so counting `[` tokens gives the real rank; the unsized
    // pairs belong to the element type, leaving inference to wrap once per
    // sized dimension.
    let rank = node
        .children_with_tokens()
        .filter(|c| c.kind() == SyntaxKind::L_BRACKET)
        .count();
    // A creation with neither a size nor an initializer, `new int[]`, is a
    // syntax error whose tree javac types as its element type, one array layer
    // short of its brackets, so `int[] a = new int[];` also reports `int` is
    // not `int[]`.
    let unsized_layers = if dimensions.is_empty() && initializer.is_none() {
        rank.saturating_sub(1)
    } else {
        rank
    };
    for _ in dimensions.len()..unsized_layers {
        element_type = TypeRef::Array {
            element: Box::new(element_type),
        };
    }
    ctx.alloc_expr_with_ptr(
        Expr::ArrayNew {
            element_type,
            dimensions: dimensions.into_boxed_slice(),
            initializer,
        },
        node,
    )
}

fn lower_array_init_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let elements: Vec<ExprId<'db>> = node.children().map(|c| lower_expr(ctx, &c)).collect();
    ctx.alloc_expr_with_ptr(
        Expr::ArrayInit {
            element_type: None,
            elements: elements.into_boxed_slice(),
        },
        node,
    )
}

/// Whether a lambda parameter writes a type: a type node, or `var`.
fn lambda_param_has_type(param: &SyntaxNode) -> bool {
    param
        .children()
        .any(|c| is_java_type(c.kind()) || c.kind() == SyntaxKind::VAR_TYPE)
}

/// Whether a lambda's parameters mix a style: `var`, an explicit type and
/// none, as `(int x, y)` and `(x, var y)` do.
fn lambda_params_are_mixed(params: &[SyntaxNode]) -> bool {
    let style = |p: &SyntaxNode| {
        if p.children().any(|c| c.kind() == SyntaxKind::VAR_TYPE) {
            1
        } else if p.children().any(|c| is_java_type(c.kind())) {
            2
        } else {
            3
        }
    };
    params
        .split_first()
        .is_some_and(|(first, rest)| rest.iter().any(|p| style(p) != style(first)))
}

fn lower_lambda_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    ctx.push_scope(ScopeKind::Lambda);
    let param_nodes: Vec<SyntaxNode> = LambdaExpr::cast(node.clone())
        .and_then(|l| l.param_list())
        .map(|pl| pl.params().map(|p| p.syntax().clone()).collect())
        .unwrap_or_default();
    // A parameter with no name is one the parser couldn't read, as in
    // `(++) -> {}`: it lowers as missing, not as the unnamed `_`, so its
    // lambda's arity counts as unknown (ADR-0530).
    // javac reads a name with no type in a list that mixes typed and untyped
    // parameters, `(int x, y)`, as a type `y` with no name (J01066), so no
    // parameter `y` exists for the body to find.
    let mixed = lambda_params_are_mixed(&param_nodes);
    let params: Vec<PatId<'db>> = param_nodes
        .iter()
        .map(|p| match node_ident_text(p) {
            Some(_) if !(mixed && !lambda_param_has_type(p)) => lower_param(ctx, p),
            _ => ctx.alloc_pat_with_ptr(crate::Pat::Missing, p),
        })
        .collect();
    // `(Constructor<?> c) -> ...` (explicit-type params) carries a real type
    // node per param; `c -> ...`/`(c) -> ...` (the common implicit-type
    // shape, whose type must come from context — a functional-interface
    // parameter or return type) has none, so its entry stays `None`, not a
    // synthesized error type — that distinction is exactly what
    // `schedule_lambda`'s Case A/B split needs to decide whether it already
    // knows every parameter's type or must infer one from the surrounding
    // expected type.
    let param_types: Vec<Option<TypeRef>> = param_nodes
        .iter()
        .map(|p| {
            let declared = java_type_ref(&p.children().find(|c| is_java_type(c.kind()))?);
            // A variable-arity parameter `T... xs` has the type `T[]` (JLS 15.27.1).
            let vararg = p
                .children_with_tokens()
                .any(|c| c.kind() == SyntaxKind::ELLIPSIS);
            Some(if vararg {
                TypeRef::Array {
                    element: Box::new(declared),
                }
            } else {
                declared
            })
        })
        .collect();

    let body = node
        .children()
        .find(|c| !matches!(c.kind(), SyntaxKind::PARAM_LIST | SyntaxKind::PARAM))
        .map(|c| lower_expr_or_block(ctx, &c))
        .unwrap_or_else(|| ctx.alloc_expr_with_ptr(Expr::Missing, node));

    let result = ctx.alloc_expr_with_ptr(
        Expr::Lambda {
            params: params.into_boxed_slice(),
            param_types: param_types.into_boxed_slice(),
            return_type: None,
            body,
        },
        node,
    );
    ctx.pop_scope(); // Lambda scope
    result
}

/// Whether `node` is a pure qualified name chain (`Foo`, `a.b.Foo`) with no
/// non-name primary expression such as `this`, `super`, or a call.
fn is_pure_name_chain(node: &SyntaxNode) -> bool {
    match node.kind() {
        SyntaxKind::NAME_EXPR => node
            .children()
            .all(|c| matches!(c.kind(), SyntaxKind::NAME_REF | SyntaxKind::ANNOTATION)),
        SyntaxKind::FIELD_ACCESS_EXPR => node
            .children()
            .find(|c| !matches!(c.kind(), SyntaxKind::NAME_REF | SyntaxKind::ANNOTATION))
            .is_some_and(|qual| is_pure_name_chain(&qual)),
        _ => false,
    }
}

/// The `TypeRef` for a method-reference qualifier that JLS 15.13 fixes in the
/// type namespace:
///
/// - Any constructor reference (`ClassType :: [TypeArguments] new`) whose
///   qualifier is a pure name chain (`Document::new`, `pkg.Outer.Inner::new`),
///   which is always a `ClassType` and never a value expression.
/// - Any method or constructor reference carrying explicit qualifier type
///   arguments before `::` (`ArrayList<Double>::new`, `Foo<Integer>::valueOf`,
///   `Class<?>[]::new`).
///
/// Returns `None` for an unparameterized non-constructor reference
/// (`expr::method`), where JLS 6.5.2 resolves an ambiguous name in the value
/// namespace before the type namespace, or for an invalid non-name receiver
/// before `::new` (`this::new`, `getObj()::new`).
fn qualifier_type_ref(node: &SyntaxNode, first: &SyntaxNode, is_ctor: bool) -> Option<TypeRef> {
    if !is_pure_name_chain(first) {
        return None;
    }
    // The qualifier's own type arguments stand before the `::`; those after
    // it are the method's or constructor's (JLS 15.13).
    let type_args = node
        .children_with_tokens()
        .take_while(|c| c.kind() != SyntaxKind::COLON_COLON)
        .filter_map(|c| c.into_node())
        .find(|c| c.kind() == SyntaxKind::TYPE_ARG_LIST)
        .map(|l| vlie_def::java_type_arg_list(&l))
        .unwrap_or_default();
    if !is_ctor && type_args.is_empty() {
        return None;
    }
    // `Class<?>[]::new` is an array constructor reference to the array of a
    // parameterized class (JLS 15.13), one dimension per `[` before the `::`.
    let dims = node
        .children_with_tokens()
        .take_while(|c| c.kind() != SyntaxKind::COLON_COLON)
        .filter(|c| c.kind() == SyntaxKind::L_BRACKET)
        .count();
    let mut segments: Vec<SmolStr> = first
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| t.kind() == SyntaxKind::IDENT)
        .map(|t| SmolStr::new(t.text()))
        .collect();
    let name = segments.pop()?;
    let named = TypeRef::Named {
        qualifier: segments
            .into_iter()
            .map(|s| vlie_def::Name::new(s.as_str()))
            .collect(),
        name: vlie_def::Name::new(name.as_str()),
        type_args: type_args.into_boxed_slice(),
        qualifier_args: Box::default(),
        nullable: vlie_types::Nullability::NotNull,
    };
    Some((0..dims).fold(named, |element, _| TypeRef::Array {
        element: Box::new(element),
    }))
}

fn primitive_name_expr_type_ref(node: &SyntaxNode) -> Option<TypeRef> {
    use vlie_def::PrimitiveType;
    if node.kind() != SyntaxKind::NAME_EXPR {
        return None;
    }
    let prim = node
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .find_map(|t| match t.kind() {
            SyntaxKind::BOOLEAN_KW => Some(PrimitiveType::Boolean),
            SyntaxKind::BYTE_KW => Some(PrimitiveType::Byte),
            SyntaxKind::SHORT_KW => Some(PrimitiveType::Short),
            SyntaxKind::INT_KW => Some(PrimitiveType::Int),
            SyntaxKind::LONG_KW => Some(PrimitiveType::Long),
            SyntaxKind::FLOAT_KW => Some(PrimitiveType::Float),
            SyntaxKind::DOUBLE_KW => Some(PrimitiveType::Double),
            SyntaxKind::CHAR_KW => Some(PrimitiveType::Char),
            SyntaxKind::VOID_KW => Some(PrimitiveType::Void),
            _ => None,
        })?;
    let dims = node
        .descendants_with_tokens()
        .filter(|e| e.kind() == SyntaxKind::L_BRACKET)
        .count();
    Some(
        (0..dims).fold(TypeRef::Primitive(prim), |element, _| TypeRef::Array {
            element: Box::new(element),
        }),
    )
}

fn lower_method_ref_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let first = node.children().find(|c| c.kind() != SyntaxKind::ANNOTATION);
    let is_ctor = node
        .children_with_tokens()
        .skip_while(|c| c.kind() != SyntaxKind::COLON_COLON)
        .any(|c| c.kind() == SyntaxKind::NEW_KW);
    // A type-annotated qualifier, `@A T::new`, parses as a NAME_EXPR wrapping
    // the annotated type node; JLS 15.13 makes it a type, never a name.
    let annotated_type = first.as_ref().and_then(|first| {
        (first.kind() == SyntaxKind::NAME_EXPR)
            .then(|| first.children().find(|c| is_java_type(c.kind())))
            .flatten()
    });
    let (receiver, type_ref) = if let Some(qualifier) = annotated_type {
        (None, Some(java_type_ref(&qualifier)))
    } else if let Some(first) = first {
        if is_java_type(first.kind()) {
            (None, Some(java_type_ref(&first)))
        } else if let Some(prim) = primitive_name_expr_type_ref(&first) {
            (None, Some(prim))
        } else if let Some(type_ref) = qualifier_type_ref(node, &first, is_ctor) {
            (None, Some(type_ref))
        } else {
            (Some(lower_expr(ctx, &first)), None)
        }
    } else {
        (None, None)
    };
    let method_name = node_ident_text(node).unwrap_or_else(|| SmolStr::new_inline("new"));
    // The type arguments after the `::` are the method's (JLS 15.13).
    let type_args = node
        .children_with_tokens()
        .skip_while(|c| c.kind() != SyntaxKind::COLON_COLON)
        .filter_map(|c| c.into_node())
        .find(|c| c.kind() == SyntaxKind::TYPE_ARG_LIST)
        .map(|l| vlie_def::java_type_arg_list(&l).into_boxed_slice())
        .unwrap_or_default();
    ctx.alloc_expr_with_ptr(
        Expr::MethodRef {
            receiver,
            type_ref,
            method_name,
            type_args,
        },
        node,
    )
}
