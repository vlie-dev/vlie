// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Lambda, object-literal, and other complex Kotlin expression lowering.

use smol_str::SmolStr;
use vlie_common::SyntaxKind;
use vlie_def::TypeRef;
use vlie_parser::SyntaxNode;
use vlie_types::Nullability;

use super::super::super::{
    LoweringCtx, child_node, child_nodes, node_ident_range, node_ident_text, ptr_of,
};
use super::super::kind::{is_kt_type, kt_type_args, kt_type_ref};
use super::super::{Destructured, destructured_component, lower_kt_block, lower_kt_block_contents};
use super::{lower_expr, lower_value_args};
use crate::source_map::CstPtr;
use crate::{
    AnnotationRef, Binding, ClassRefTarget, Expr, ExprId, Literal, LiteralKind, Pat, PatId, Stmt,
    StmtId,
};

pub(super) fn lower_kt_lambda_expr<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
) -> ExprId<'db> {
    let label = ctx.pending_label.take();
    ctx.push_scope(crate::scopes::ScopeKind::Lambda);
    let mut destructure_stmts: Vec<StmtId<'db>> = Vec::new();
    let lowered_params: Vec<(PatId<'db>, Option<TypeRef>)> =
        child_node(node, SyntaxKind::KT_LAMBDA_PARAM_LIST)
            .map(|pl| {
                pl.children()
                    .filter(|c| c.kind() == SyntaxKind::KT_LAMBDA_PARAM)
                    .enumerate()
                    .map(|(i, p)| lower_kt_lambda_param(ctx, &p, i, &mut destructure_stmts))
                    .collect()
            })
            .unwrap_or_default();
    let params: Vec<PatId<'db>> = lowered_params.iter().map(|(pat, _)| *pat).collect();
    let param_types: Vec<Option<TypeRef>> = lowered_params.into_iter().map(|(_, ty)| ty).collect();

    let body_block = child_node(node, SyntaxKind::KT_BLOCK);
    let body = if destructure_stmts.is_empty() {
        body_block
            .map(|b| lower_kt_block(ctx, &b))
            .unwrap_or_else(|| ctx.absent_expr(node))
    } else {
        match body_block {
            Some(b) => {
                let (mut stmts, tail) = lower_kt_block_contents(ctx, &b);
                destructure_stmts.append(&mut stmts);
                ctx.alloc_expr_with_ptr(
                    Expr::Block {
                        stmts: destructure_stmts.into_boxed_slice(),
                        tail,
                        label: None,
                    },
                    &b,
                )
            }
            None => ctx.alloc_expr_with_ptr(Expr::Missing, node),
        }
    };

    let id = ctx.alloc_expr_with_ptr(
        Expr::Lambda {
            params: params.into_boxed_slice(),
            param_types: param_types.into_boxed_slice(),
            return_type: None,
            body,
            label,
            signature: None,
        },
        node,
    );
    ctx.pop_scope(); // Lambda scope
    id
}

/// Lower one `KT_LAMBDA_PARAM`. A destructuring lambda parameter (`(a, b)`, `[a, b]`,
/// or name-based forms) binds a synthetic anonymous parameter and pushes one `Stmt::Let`
/// per component into `pre_stmts`; those statements are prepended to the lambda body.
/// Returns the parameter's pattern and its declared type, if any (`x: Type`) — a
/// destructuring parameter never carries one (its per-component types, if any, feed
/// the synthesized `component1()`/`component2()` calls instead, not the parameter
/// itself).
///
/// Like `KT_DESTRUCTURING_DECL` in local/`for` contexts, each entry is wrapped in
/// `KT_DESTRUCTURING_COMPONENT`.
fn lower_kt_lambda_param<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
    index: usize,
    pre_stmts: &mut Vec<StmtId<'db>>,
) -> (PatId<'db>, Option<TypeRef>) {
    let Some(destr) = child_node(node, SyntaxKind::KT_DESTRUCTURING_DECL) else {
        let name = node_ident_text(node).unwrap_or_else(|| SmolStr::new_inline("_"));
        let binding = ctx.alloc_binding(
            Binding {
                name,
                is_mutable: false,
                annotations: Box::new([]),
            },
            Some(ptr_of(node)),
            node_ident_range(node),
        );
        let pat = ctx.alloc_pat_with_ptr(
            Pat::Bind {
                binding,
                subpat: None,
            },
            node,
        );
        // The optional `: Type` annotation is a direct child type node after
        // the name (and after the destructuring check above ruled out the
        // parenthesized/bracketed form).
        let type_ref = node
            .children()
            .find(|c| is_kt_type(c.kind()))
            .map(|t| kt_type_ref(&t));
        return (pat, type_ref);
    };

    let binding = ctx.alloc_binding(
        Binding {
            name: SmolStr::new(format!("$destructured{index}")),
            is_mutable: false,
            annotations: Box::new([]),
        },
        Some(ptr_of(&destr)),
        None,
    );
    let pat = ctx.alloc_pat_with_ptr(
        Pat::Bind {
            binding,
            subpat: None,
        },
        &destr,
    );
    // A direct reference to the binding just synthesized above, not a `Path`
    // name lookup — the binding is already known statically, and `LocalRef`
    // is the established pattern for this (mirrors Java's try-with-resources
    // synthesized `close()` receiver in `lower_java/stmt/exception.rs`). This
    // also gives the receiver a real range to fall back to via
    // `InferenceContext::expr_diagnostic_range` when a diagnostic must be
    // reported against a synthesized component-access built on it.
    let value = Destructured {
        binding,
        site: None,
    };
    lower_kt_lambda_destructuring_components(ctx, &destr, &value, pre_stmts);
    (pat, None)
}

/// Lower the `KT_DESTRUCTURING_COMPONENT` entries of a lambda-parameter `KT_DESTRUCTURING_DECL`
/// in source order. Each entry is `[KT_MODIFIER_LIST]? [KT_VAL_KW|KT_VAR_KW]? KT_NAME
/// [COLON Type]? [EQ KT_NAME_REF]?`.
fn lower_kt_lambda_destructuring_components<'db>(
    ctx: &mut LoweringCtx<'db>,
    destr: &SyntaxNode,
    value: &Destructured<'db>,
    stmts: &mut Vec<StmtId<'db>>,
) {
    let mut components = destr
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_DESTRUCTURING_COMPONENT)
        .peekable();
    if components.peek().is_none() {
        // A recovery tree can leave entry tokens directly in the pattern.
        let tokens: Vec<_> = destr
            .children_with_tokens()
            .filter(|element| {
                !matches!(
                    element.kind(),
                    SyntaxKind::WHITESPACE
                        | SyntaxKind::L_PAREN
                        | SyntaxKind::L_BRACKET
                        | SyntaxKind::R_PAREN
                        | SyntaxKind::R_BRACKET
                )
            })
            .collect();
        for (index, group) in tokens
            .split(|element| element.kind() == SyntaxKind::COMMA)
            .filter(|group| !group.is_empty())
            .enumerate()
        {
            lower_lambda_destructuring_component(ctx, group, index, value, stmts);
        }
        return;
    }
    for (index, component) in components.enumerate() {
        let group: Vec<_> = component
            .children_with_tokens()
            .filter(|c| c.kind() != SyntaxKind::WHITESPACE)
            .collect();
        lower_lambda_destructuring_component(ctx, &group, index, value, stmts);
    }
}

fn lower_lambda_destructuring_component<'db>(
    ctx: &mut LoweringCtx<'db>,
    group: &[rowan::NodeOrToken<SyntaxNode, vlie_parser::SyntaxToken>],
    index: usize,
    value: &Destructured<'db>,
    stmts: &mut Vec<StmtId<'db>>,
) {
    // The binding name is a KT_NAME node and the optional rename a KT_NAME_REF node;
    // fall back to bare IDENT tokens for recovery shapes.
    let mut idents = group.iter().filter_map(|e| match e {
        rowan::NodeOrToken::Node(n)
            if matches!(n.kind(), SyntaxKind::KT_NAME | SyntaxKind::KT_NAME_REF) =>
        {
            n.children_with_tokens()
                .filter_map(|c| c.into_token())
                .find(|t| t.kind() == SyntaxKind::IDENT)
                .map(|t| {
                    (
                        SmolStr::new(vlie_parser::identifier_name(t.text())),
                        t.text_range(),
                    )
                })
        }
        rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::IDENT => Some((
            SmolStr::new(vlie_parser::identifier_name(t.text())),
            t.text_range(),
        )),
        _ => None,
    });
    let Some((binding_name, binding_range)) = idents.next() else {
        return;
    };

    // `_` suppresses both the binding and the corresponding component access.
    if binding_name == "_" {
        return;
    }

    let selected_name = idents.next().map(|(name, _)| name);
    let is_mutable = group.iter().any(|e| match e {
        rowan::NodeOrToken::Token(t) => t.kind() == SyntaxKind::KT_VAR_KW,
        rowan::NodeOrToken::Node(n) if n.kind() == SyntaxKind::KT_MODIFIER_LIST => n
            .children_with_tokens()
            .any(|c| c.kind() == SyntaxKind::KT_VAR_KW),
        rowan::NodeOrToken::Node(_) => false,
    });
    let type_ref = group.iter().enumerate().find_map(|(i, e)| {
        if !matches!(e, rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::COLON) {
            return None;
        }
        match group.get(i + 1) {
            Some(rowan::NodeOrToken::Node(n)) if is_kt_type(n.kind()) => Some(kt_type_ref(n)),
            _ => None,
        }
    });

    let binding_ptr = CstPtr::new(binding_range, SyntaxKind::IDENT);
    let binding = ctx.alloc_binding(
        Binding {
            name: binding_name,
            is_mutable,
            annotations: Box::new([]),
        },
        Some(binding_ptr.clone()),
        Some(binding_range),
    );
    let pat = ctx.alloc_pat(
        Pat::Bind {
            binding,
            subpat: None,
        },
        Some(binding_ptr.clone()),
    );
    let access = destructured_component(ctx, value, index, selected_name);
    stmts.push(ctx.alloc_stmt(
        Stmt::Let {
            pat,
            type_ref,
            initializer: Some(access),
            delegate: None,
            is_mutable,
        },
        Some(binding_ptr),
    ));
}

pub(super) fn lower_kt_object_literal<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
) -> ExprId<'db> {
    // `object : A(1), B {}` lists its supertypes as delegation specifiers:
    // the one with constructor arguments is the superclass, and the others
    // are interfaces. With no class among them the first one leads.
    let specifiers: Vec<SyntaxNode> = child_node(node, SyntaxKind::KT_SUPER_TYPE_LIST)
        .map(|list| {
            list.children()
                .filter(|c| c.kind() == SyntaxKind::KT_DELEGATION_SPECIFIER)
                .collect()
        })
        .unwrap_or_default();
    let class_at = specifiers
        .iter()
        .position(|s| child_node(s, SyntaxKind::KT_VALUE_ARG_LIST).is_some())
        .unwrap_or(0);
    let type_of = |spec: &SyntaxNode| {
        spec.children()
            .find(|c| is_kt_type(c.kind()))
            .map(|t| kt_type_ref(&t))
            .unwrap_or(TypeRef::Error)
    };
    let base_type = specifiers
        .get(class_at)
        .map(type_of)
        .unwrap_or(TypeRef::Error);
    let other_supertypes: Box<[TypeRef]> = specifiers
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != class_at)
        .map(|(_, spec)| type_of(spec))
        .collect();
    let args = specifiers
        .get(class_at)
        .and_then(|spec| child_node(spec, SyntaxKind::KT_VALUE_ARG_LIST));
    let class_body = child_node(node, SyntaxKind::KT_CLASS_BODY);
    let creation = lower_anonymous_class(
        ctx,
        node,
        class_body.as_ref(),
        base_type,
        other_supertypes,
        args.as_ref(),
    );
    if let Some(superclass) = specifiers.get(class_at) {
        super::record_supertype_name(ctx, creation, superclass);
    }
    creation
}

/// Lower the creation at `node` of an instance of an anonymous class with
/// the body `class_body`: an object literal, or an enum entry with a body.
/// Its members are bodies of their own, which a `FunctionLoc` reaches
/// through this class.
pub(crate) fn lower_anonymous_class<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
    class_body: Option<&SyntaxNode>,
    base_type: TypeRef,
    other_supertypes: Box<[TypeRef]>,
    args: Option<&SyntaxNode>,
) -> ExprId<'db> {
    let (args, _) = super::lower_value_args(ctx, args);
    if let Some(class_body) = class_body {
        ctx.record_unlowered_capture_names(class_body);
    }
    let (methods, bodies) = super::super::members::inner_bodies(node, class_body);
    let anon_index = ctx.anonymous_classes.len() as u32;
    let anonymous_type_id = ctx.alloc_anonymous_class(
        base_type.clone(),
        other_supertypes,
        false,
        node,
        methods,
        bodies,
    );
    if let Some(class_body) = class_body {
        super::super::members::register_member_types(ctx, class_body, None, Some(anon_index));
    }
    ctx.alloc_expr_with_ptr(
        Expr::NewAnonymous {
            base_type,
            args: args.into_boxed_slice(),
            type_args: Box::new([]),
            anonymous_type_id,
            outer: None,
        },
        node,
    )
}

/// The type `Array<Int>` names in `Array<Int>::class` or `Array<Int>::size`.
/// The parser reads the operand as an expression, where a name with type
/// arguments and no call's parentheses is a call node, and a qualified one
/// is a call node around another.
fn generic_type_operand(node: &SyntaxNode) -> Option<TypeRef> {
    let is_call = child_node(node, SyntaxKind::KT_VALUE_ARG_LIST).is_some()
        || child_node(node, SyntaxKind::KT_LAMBDA_EXPR).is_some();
    if node.kind() != SyntaxKind::KT_CALL_EXPR || is_call {
        return None;
    }
    let callee = node.children().next()?;
    if callee.kind() == SyntaxKind::KT_CALL_EXPR {
        return generic_type_operand(&callee);
    }
    let mut named = named_type_operand(&callee)?;
    if let TypeRef::Named { type_args, .. } = &mut named {
        *type_args = kt_type_args(node).into_boxed_slice();
    }
    Some(named)
}

/// A name or qualified name in an expression-shaped type operand.
fn named_type_operand(node: &SyntaxNode) -> Option<TypeRef> {
    let mut path = Vec::new();
    let mut callee = node.clone();
    while callee.kind() == SyntaxKind::KT_DOT_EXPR {
        path.push(node_ident_text(&callee)?);
        callee = callee.children().next()?;
    }
    if callee.kind() != SyntaxKind::KT_NAME_EXPR {
        return None;
    }
    path.push(node_ident_text(&callee)?);
    let mut path = path.iter().rev().map(|n| vlie_def::Name::new(n.as_str()));
    let name = path.next_back()?;
    Some(TypeRef::named(path.collect::<Box<[_]>>(), name))
}

pub(super) fn lower_kt_callable_ref<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
) -> ExprId<'db> {
    let is_class_ref = node
        .children_with_tokens()
        .any(|c| c.kind() == SyntaxKind::KT_CLASS_KW);
    if is_class_ref {
        let target = match node.children().next() {
            Some(of) if is_kt_type(of.kind()) => ClassRefTarget::Type(kt_type_ref(&of)),
            Some(of) => match generic_type_operand(&of) {
                Some(type_ref) => ClassRefTarget::Type(type_ref),
                None => ClassRefTarget::Expr(lower_expr(ctx, &of)),
            },
            None => ClassRefTarget::Expr(ctx.absent_expr(node)),
        };
        return ctx.alloc_expr_with_ptr(Expr::ClassRef(target), node);
    }
    let mut children = node.children();
    // The referenced member is a KT_NAME_REF node — skip it when locating the
    // receiver/type qualifier (`Foo::bar` has a receiver; `::bar` does not).
    let first = children
        .next()
        .filter(|c| !matches!(c.kind(), SyntaxKind::KT_NAME | SyntaxKind::KT_NAME_REF));
    let (receiver, type_ref) = if let Some(first) = first {
        // A question mark before `::` makes the qualifier a type even
        // when its name also denotes a singleton object or other value.
        let nullable = node
            .children_with_tokens()
            .any(|child| child.kind() == SyntaxKind::QUESTION);
        if nullable {
            let ty = if is_kt_type(first.kind()) {
                kt_type_ref(&first)
            } else {
                generic_type_operand(&first)
                    .or_else(|| named_type_operand(&first))
                    .unwrap_or(TypeRef::Error)
            };
            (None, Some(ty.or_nullable(Nullability::Nullable)))
        } else if is_kt_type(first.kind()) {
            (None, Some(kt_type_ref(&first)))
        } else if let Some(type_ref) = generic_type_operand(&first) {
            (None, Some(type_ref))
        } else {
            (Some(lower_expr(ctx, &first)), None)
        }
    } else {
        (None, None)
    };
    let method_name = node_ident_text(node).unwrap_or_else(|| SmolStr::new_inline("ref"));
    let expression = ctx.alloc_expr_with_ptr(
        Expr::MethodRef {
            receiver,
            type_ref,
            method_name,
            type_args: Box::default(),
        },
        node,
    );
    if let Some(name) = node_ident_range(node) {
        ctx.source_map.member_names.insert(expression, name);
    }
    expression
}

pub(super) fn lower_kt_string_template<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
) -> ExprId<'db> {
    use vlie_parser::lexer::kotlin_literal::{
        kotlin_string_ref_name, kotlin_template_is_raw, kotlin_template_part_value,
    };
    // Each literal part denotes its characters once its escapes are read,
    // and each `$name` reads the variable it names (Kotlin specification,
    // string interpolation), so the template's value is their concatenation.
    let raw = node
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| t.kind() == SyntaxKind::STRING_TEMPLATE_START)
        .is_some_and(|t| kotlin_template_is_raw(t.text()));
    let mut all_parts: Vec<ExprId<'db>> = Vec::new();
    for child in node.children_with_tokens() {
        match child {
            rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::STRING_TEMPLATE_PART => {
                let value = kotlin_template_part_value(t.text(), raw);
                let lit = ctx.alloc_expr(
                    Expr::Literal(Literal {
                        kind: LiteralKind::String(value),
                    }),
                    None,
                );
                all_parts.push(lit);
            }
            rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::STRING_REF => {
                let name = SmolStr::new(kotlin_string_ref_name(t.text()));
                // The reference is the name past its `$`s, where kotlinc
                // reports an unresolved one.
                let dollars = t.text().len() - t.text().trim_start_matches('$').len();
                let range = rowan::TextRange::new(
                    t.text_range().start() + rowan::TextSize::from(dollars as u32),
                    t.text_range().end(),
                );
                let read = if name == "this" {
                    Expr::This { qualifier: None }
                } else {
                    Expr::Path(crate::Path {
                        segments: Box::new([name]),
                    })
                };
                let reference =
                    ctx.alloc_expr(read, Some(CstPtr::new(range, SyntaxKind::STRING_REF)));
                all_parts.push(reference);
            }
            rowan::NodeOrToken::Node(n) => {
                let expr = lower_expr(ctx, &n);
                all_parts.push(expr);
            }
            _ => {}
        }
    }

    if all_parts.is_empty() {
        let empty = ctx.alloc_expr(
            Expr::Literal(Literal {
                kind: LiteralKind::String("".into()),
            }),
            None,
        );
        ctx.alloc_expr_with_ptr(Expr::StringConcat(Box::new([empty])), node)
    } else {
        ctx.alloc_expr_with_ptr(Expr::StringConcat(all_parts.into_boxed_slice()), node)
    }
}

pub(super) fn lower_kt_annotated_expr<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
) -> ExprId<'db> {
    // Use lower_stmt_or_expr so that statement-kind nodes (KT_DO_WHILE_STMT, KT_FOR_STMT, etc.)
    // inside annotated expressions are handled correctly.
    let inner = node
        .children()
        .find(|c| c.kind() != SyntaxKind::KT_ANNOTATION)
        .map(|c| super::super::lower_stmt_or_expr(ctx, &c))
        .unwrap_or_else(|| ctx.absent_expr(node));
    let annotations: Vec<AnnotationRef<'db>> = node
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_ANNOTATION)
        // `@[A B(x)]` has an entry for each annotation.
        .flat_map(|a| child_nodes(&a, SyntaxKind::KT_ANNOTATION_ENTRY))
        .map(|entry| lower_kt_annotation(ctx, &entry))
        .collect();
    if annotations.is_empty() {
        inner
    } else {
        ctx.alloc_expr_with_ptr(
            Expr::Annotated {
                expr: inner,
                annotations: annotations.into_boxed_slice(),
            },
            node,
        )
    }
}

fn lower_kt_annotation<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> AnnotationRef<'db> {
    let args = child_node(node, SyntaxKind::KT_VALUE_ARG_LIST);
    AnnotationRef {
        name: node_ident_text(node).unwrap_or_else(|| SmolStr::new_inline("Annotation")),
        qualifier: None,
        arguments: lower_value_args(ctx, args.as_ref()).0.into_boxed_slice(),
    }
}

pub(super) fn lower_kt_spread_expr<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
) -> ExprId<'db> {
    let inner = node
        .children()
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.absent_expr(node));
    ctx.alloc_expr_with_ptr(Expr::Spread(inner), node)
}

/// Lower a Kotlin 2.x collection literal `[e1, e2, ...]` to `Expr::ArrayInit`.
/// The specific collection type (IntArray, List, etc.) is determined by type inference;
/// HIR represents only the element expressions.
pub(super) fn lower_kt_collection_literal<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
) -> ExprId<'db> {
    let elements: Vec<ExprId<'db>> = node.children().map(|c| lower_expr(ctx, &c)).collect();
    ctx.alloc_expr_with_ptr(
        Expr::ArrayInit {
            element_type: None,
            elements: elements.into_boxed_slice(),
        },
        node,
    )
}

pub(super) fn lower_kt_range_expr<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
) -> ExprId<'db> {
    let mut children = node.children();
    let lhs = children
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.absent_expr(node));
    let rhs = children
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.absent_expr(node));
    let excludes_end = node
        .children_with_tokens()
        .any(|c| c.kind() == SyntaxKind::RANGE_UNTIL);
    let operator = if excludes_end {
        "rangeUntil"
    } else {
        "rangeTo"
    };
    ctx.alloc_expr_with_ptr(
        Expr::Call {
            receiver: Some(lhs),
            method_name: SmolStr::new_static(operator),
            args: Box::new([rhs]),
            arg_names: Box::new([None]),
            type_args: Box::new([]),
            outer: None,
        },
        node,
    )
}
