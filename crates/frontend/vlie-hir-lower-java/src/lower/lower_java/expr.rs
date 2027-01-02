// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java expression entry point and non-recursive leaf/helper functions.
//!
//! Recursive expression lowering runs on the explicit heap stack in
//! `super::driver`.

use smol_str::SmolStr;
use vlie_item_tree::TypeRef;
use vlie_parse_queries::SyntaxNode;
use vlie_parse_queries::lexer::float_literal::{double_literal_value, float_literal_value};
use vlie_parse_queries::lexer::java_cursor::translated_token_text;
use vlie_parse_queries::lexer::java_literal::{java_char_value, java_string_value};
use vlie_syntax_kind::SyntaxKind;

use super::LoweringCtx;
use super::binary_op_from_kind;
use super::is_java_type;
use super::java_type_ref;
use super::node_ident_range;
use super::node_ident_text;
use super::ptr_of;
use crate::lower::parse_java_int_literal;
use crate::{AnonMethodInfo, BinaryOp, Expr, ExprId, Literal, LiteralKind, Path};

/// Lower one Java expression using the explicit heap-backed lowering stack
/// (`REQ-9889`).
pub(in crate::lower) fn lower_expr<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
) -> ExprId<'db> {
    super::driver::run_expr(ctx, node)
}

/// The class name before `.this` or `.super` (`Outer.this`, `Seq.super`),
/// the keyword node's only child, with the trivia left out.
pub(super) fn keyword_qualifier(node: &SyntaxNode) -> Option<SmolStr> {
    node.first_child().map(|q| {
        let mut text = String::new();
        for token in q
            .descendants_with_tokens()
            .filter_map(|e| e.into_token())
            .filter(|t| !t.kind().is_trivia())
        {
            text.push_str(token.text());
        }
        SmolStr::new(text)
    })
}

pub(super) fn lower_literal_expr<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
) -> ExprId<'db> {
    let kind = node.children_with_tokens().find_map(|it| match it {
        rowan::NodeOrToken::Token(t) => {
            let text = t.text();
            match t.kind() {
                SyntaxKind::INT_LITERAL | SyntaxKind::BIG_INT_LITERAL => Some(LiteralKind::Int(
                    parse_java_int_literal(&translated_token_text(text)),
                )),
                SyntaxKind::LONG_LITERAL => Some(LiteralKind::Long(parse_java_int_literal(
                    &translated_token_text(text),
                ))),
                SyntaxKind::FLOAT_LITERAL => Some(LiteralKind::Float(
                    float_literal_value(&translated_token_text(text)).unwrap_or(0.0),
                )),
                SyntaxKind::DOUBLE_LITERAL => Some(LiteralKind::Double(
                    double_literal_value(&translated_token_text(text)).unwrap_or(0.0),
                )),
                SyntaxKind::CHAR_LITERAL => Some(LiteralKind::Char(java_char_value(text))),
                SyntaxKind::STRING_LITERAL | SyntaxKind::TEXT_BLOCK => {
                    Some(LiteralKind::String(java_string_value(t.kind(), text)))
                }
                SyntaxKind::BOOL_LITERAL => {
                    Some(LiteralKind::Bool(translated_token_text(text) == "true"))
                }
                SyntaxKind::NULL_LITERAL => Some(LiteralKind::Null),
                _ => None,
            }
        }
        _ => None,
    });
    let expr = match kind {
        Some(kind) => Expr::Literal(Literal { kind }),
        None => Expr::Missing,
    };
    ctx.alloc_expr_with_ptr(expr, node)
}

pub(super) fn lower_name_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    if let Some(class_type) = node.children().find(|c| c.kind() == SyntaxKind::CLASS_TYPE)
        && let Some(expr) = lower_class_type_as_name(ctx, node, &class_type)
    {
        return expr;
    }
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
        if let Some(range) = node_ident_range(&segment) {
            ctx.source_map.member_names.insert(expr, range);
        }
        if let Some(dot) = std::iter::successors(segment.prev_sibling_or_token(), |e| {
            e.prev_sibling_or_token()
        })
        .take_while(|e| e.kind() != SyntaxKind::NAME_REF)
        .find_map(|e| e.into_token().filter(|t| t.kind() == SyntaxKind::DOT))
        {
            ctx.source_map
                .selection_sites
                .insert(expr, dot.text_range());
        }
    }
    Some(expr)
}

/// The operator of a `BINARY_EXPR`, or `None` when error recovery left none.
pub(super) fn binary_operator(node: &SyntaxNode) -> Option<(BinaryOp, rowan::TextRange)> {
    node.children_with_tokens().find_map(|element| {
        let token = element.into_token()?;
        let op = binary_op_from_kind(token.kind())?;
        Some((op, token.text_range()))
    })
}

/// Extract explicit type arguments of a call (`obj.<String>m(...)`) from the
/// `TYPE_ARG_LIST` the parser leaves as a flat child of the `CALL_EXPR`.
pub(super) fn call_type_args(node: &SyntaxNode) -> Box<[TypeRef]> {
    let Some(list) = node
        .children()
        .find(|c| c.kind() == SyntaxKind::TYPE_ARG_LIST)
    else {
        return Box::new([]);
    };
    list.children()
        .filter_map(|c| match c.kind() {
            SyntaxKind::TYPE_ARG => c.children().find_map(|g| match g.kind() {
                k if is_java_type(k) => Some(java_type_ref(&g)),
                SyntaxKind::NAME_REF => Some(named_type_ref(&g)),
                _ => None,
            }),
            SyntaxKind::NAME_REF => Some(named_type_ref(&c)),
            k if is_java_type(k) => Some(java_type_ref(&c)),
            _ => None,
        })
        .collect()
}

fn named_type_ref(node: &SyntaxNode) -> TypeRef {
    TypeRef::named(
        [],
        vlie_item_tree::Name::new(
            node_ident_text(node).unwrap_or_else(|| SmolStr::new_inline("_")),
        ),
    )
}

/// Records the last `token` among `node`'s own tokens as the selection site
/// javac reports a diagnostic about `id`'s value at: a field access's `.`
/// before the selected name, or an array access's `[`.
pub(super) fn record_selection_site<'db>(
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

/// Record the anonymous class `class_body` declares, created by `node`, a
/// `NEW_EXPR` or an `ENUM_CONSTANT`, as a subclass of `base_type`, and
/// return its type along with any member-type annotation value expressions for
/// the active lowering driver to lower.
pub(super) fn alloc_anonymous_creation_with_anns<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
    class_body: &SyntaxNode,
    base_type: TypeRef,
    diamond: bool,
    qualified: bool,
) -> (vlie_salsa::TypeId<'db>, Vec<SyntaxNode>) {
    let methods: Box<[AnonMethodInfo]> = class_body
        .children()
        .filter(|c| c.kind() == SyntaxKind::METHOD_DECL)
        .map(|m| AnonMethodInfo {
            name: node_ident_text(&m).unwrap_or_else(|| SmolStr::new_inline("_")),
            cst_ptr: ptr_of(&m),
            has_expression_body: false,
        })
        .collect();
    let bodies = super::inner_bodies(class_body, Some(class_body));
    ctx.record_unlowered_capture_names(class_body);
    let anon_type_id =
        ctx.alloc_anonymous_class(base_type, Box::new([]), diamond, node, methods, bodies);
    let anon_index = ctx.anonymous_classes.len() as u32 - 1;
    ctx.anonymous_classes[anon_index as usize].qualified = qualified;
    let ann_exprs = super::register_anonymous_member_types(ctx, class_body, anon_index);
    (anon_type_id, ann_exprs)
}

pub(super) fn alloc_anonymous_creation<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
    class_body: &SyntaxNode,
    base_type: TypeRef,
    diamond: bool,
    qualified: bool,
) -> vlie_salsa::TypeId<'db> {
    let (anon_type_id, ann_exprs) =
        alloc_anonymous_creation_with_anns(ctx, node, class_body, base_type, diamond, qualified);
    if !ann_exprs.is_empty() {
        let values = super::driver::run_annotation_exprs(ctx, ann_exprs);
        ctx.annotation_values.extend(values);
    }
    anon_type_id
}

/// Lower the enum constant `node` of the enum `enum_name` as the class
/// instance creation that initializes it.
pub fn lower_enum_constant<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
    enum_name: &str,
) -> ExprId<'db> {
    let type_ref = TypeRef::Named {
        qualifier: Box::new([]),
        name: vlie_item_tree::Name::new(enum_name),
        type_args: Box::new([]),
        qualifier_args: Box::new([]),
        nullable: vlie_type_model::Nullability::NotNull,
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

/// The qualifier before a selection operator. The name or type arguments
/// after the operator cannot substitute for an absent qualifier.
pub(super) fn selection_qualifier(node: &SyntaxNode, operator: SyntaxKind) -> Option<SyntaxNode> {
    node.children_with_tokens()
        .take_while(|element| element.kind() != operator)
        .filter_map(|element| element.into_node())
        .find(|child| child.kind() != SyntaxKind::ANNOTATION)
}

/// Whether a class instance creation's type arguments are a diamond, `<>`.
pub(super) fn has_diamond(node: &SyntaxNode) -> bool {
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

/// Whether a lambda parameter writes a type: a type node, or `var`.
pub(super) fn lambda_param_has_type(param: &SyntaxNode) -> bool {
    param.children().any(|c| is_java_type(c.kind()))
}

/// Whether a lambda's parameters mix a style: `var`, an explicit type and
/// none, as `(int x, y)` and `(x, var y)` do.
pub(super) fn lambda_params_are_mixed(params: &[SyntaxNode]) -> bool {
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

/// Whether `node` is a pure qualified name chain (`Foo`, `a.b.Foo`) with no
/// non-name primary expression such as `this`, `super`, or a call.
pub(super) fn is_pure_name_chain(node: &SyntaxNode) -> bool {
    let mut cur = node.clone();
    loop {
        match cur.kind() {
            SyntaxKind::NAME_EXPR => {
                return cur
                    .children()
                    .all(|c| matches!(c.kind(), SyntaxKind::NAME_REF | SyntaxKind::ANNOTATION));
            }
            SyntaxKind::FIELD_ACCESS_EXPR => {
                let Some(qual) = selection_qualifier(&cur, SyntaxKind::DOT) else {
                    return false;
                };
                cur = qual;
            }
            _ => return false,
        }
    }
}

pub(super) fn primitive_name_expr_type_ref(node: &SyntaxNode) -> Option<TypeRef> {
    use vlie_item_tree::PrimitiveType;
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
            nullable: vlie_type_model::Nullability::Unknown,
            element: Box::new(element),
        }),
    )
}
