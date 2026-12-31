// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The element values of annotations. Those on a declaration the item tree
//! holds are a body of their own ([`crate::BodyOwner::Annotations`]); those
//! on a declaration a body makes are part of that body
//! ([`crate::Body::annotation_values`]), whose scopes they resolve in.

use vlie_common::SyntaxKind;
use vlie_parser::ast::java::{self, modifier_annotations};
use vlie_parser::ast::kotlin::KtExpr;
use vlie_parser::{AstNode, SyntaxNode};

use super::ctx::LoweringCtx;
use super::{lower_java, lower_kotlin};
use crate::{Expr, ExprId, Stmt};

/// The annotations the header of the Kotlin declaration `decl` writes, in
/// source order: its own, and those on its parameters, type parameters,
/// types, supertypes and accessors. What it encloses isn't its header: the
/// members of a class, its primary constructor, a body and an expression.
fn in_kotlin_header(decl: &SyntaxNode) -> Vec<SyntaxNode> {
    let mut out = Vec::new();
    let mut pending: Vec<SyntaxNode> = decl.children().collect();
    pending.reverse();
    while let Some(node) = pending.pop() {
        match node.kind() {
            SyntaxKind::KT_ANNOTATION => out.push(node),
            SyntaxKind::KT_CLASS_BODY
            | SyntaxKind::KT_PRIMARY_CONSTRUCTOR
            | SyntaxKind::KT_BLOCK
            | SyntaxKind::KT_VALUE_ARG_LIST
            | SyntaxKind::EXPRESSION_BODY_STUB => {}
            _ if KtExpr::cast(node.clone()).is_some() => {}
            _ => {
                let from = pending.len();
                pending.extend(node.children());
                pending[from..].reverse();
            }
        }
    }
    out
}

/// The annotations the Kotlin declaration `node` writes, or those on the
/// file whose tree it is.
pub(crate) fn on_kotlin(node: &SyntaxNode) -> Vec<SyntaxNode> {
    if node.kind() != SyntaxKind::KT_SOURCE_FILE {
        return in_kotlin_header(node);
    }
    node.children()
        .filter(|c| c.kind() == SyntaxKind::KT_ANNOTATION)
        .collect()
}

/// Whether an annotation among `annotations`, Kotlin ones, gives a value.
pub(crate) fn kotlin_gives_values(annotations: &[SyntaxNode]) -> bool {
    annotations
        .iter()
        .flat_map(SyntaxNode::descendants)
        .any(|n| n.kind() == SyntaxKind::KT_VALUE_ARG)
}

/// The annotations the Java declaration `node` writes, directly, in its
/// modifier list or between a method's type parameters and its result, in
/// source order. An annotation after `default` is an element's default value,
/// which isn't written on the element.
pub(super) fn on_java(node: &SyntaxNode) -> Vec<SyntaxNode> {
    node.children_with_tokens()
        .take_while(|e| e.kind() != SyntaxKind::DEFAULT_KW)
        .filter_map(|e| e.into_node())
        .filter(|c| c.kind() == SyntaxKind::ANNOTATION)
        .chain(modifier_annotations(node).map(|a| a.syntax().clone()))
        .collect()
}

/// The annotations on the Java method or constructor `node` and on its
/// parameters.
pub(super) fn on_java_method(node: &SyntaxNode) -> Vec<SyntaxNode> {
    let mut out = on_java(node);
    out.extend(
        node.children()
            .filter(|c| c.kind() == SyntaxKind::PARAM_LIST)
            .flat_map(|list| list.children())
            .filter(|p| p.kind() == SyntaxKind::PARAM)
            .flat_map(|p| on_java(&p)),
    );
    out
}

/// Lower the values of the annotations on `decl`, a Java declaration in
/// an inner class member body. Active lowering drivers push annotations onto
/// their own worklist instead via [`java_exprs_on`].
pub(super) fn lower_on_java(ctx: &mut LoweringCtx<'_>, decl: &SyntaxNode) {
    let exprs = java_exprs_on(decl);
    if !exprs.is_empty() {
        let values = lower_java::driver::run_annotation_exprs(ctx, exprs);
        ctx.annotation_values.extend(values);
    }
}

/// [`lower_on_java`] for a Kotlin declaration outside an active driver.
pub(super) fn lower_on_kotlin(ctx: &mut LoweringCtx<'_>, decl: &SyntaxNode) {
    let args = kotlin_args_on(decl);
    if !args.is_empty() {
        let values = lower_kotlin::driver::run_annotation_args(ctx, args);
        ctx.annotation_values.extend(values);
    }
}

/// Collect the Java element-value expression nodes of the annotations on
/// `decl`, iteratively expanding nested annotations without recursion.
pub(super) fn java_exprs_on(decl: &SyntaxNode) -> Vec<SyntaxNode> {
    let method = matches!(
        decl.kind(),
        SyntaxKind::METHOD_DECL | SyntaxKind::CONSTRUCTOR_DECL
    );
    let annotations = if method {
        on_java_method(decl)
    } else {
        on_java(decl)
    };
    collect_java_exprs(&annotations, &[])
}

/// Collect the Kotlin annotation argument `(expr, arg_node)` pairs on the
/// header of `decl`, iteratively without recursion.
pub(super) fn kotlin_args_on(decl: &SyntaxNode) -> Vec<(Option<SyntaxNode>, SyntaxNode)> {
    collect_kotlin_args(&in_kotlin_header(decl))
}

/// Collect Java element-value expression nodes from `annotations` and
/// `defaults` in source order, iteratively expanding nested annotations.
pub(super) fn collect_java_exprs(
    annotations: &[SyntaxNode],
    defaults: &[SyntaxNode],
) -> Vec<SyntaxNode> {
    enum Work {
        Annotation(SyntaxNode),
        ElementValue(SyntaxNode),
    }

    let mut exprs = Vec::new();
    let mut stack: Vec<Work> = Vec::with_capacity(annotations.len() + defaults.len());
    for value in defaults.iter().rev() {
        stack.push(Work::ElementValue(value.clone()));
    }
    for annotation in annotations.iter().rev() {
        if annotation.kind() != SyntaxKind::KT_ANNOTATION {
            stack.push(Work::Annotation(annotation.clone()));
        }
    }

    while let Some(item) = stack.pop() {
        match item {
            Work::Annotation(node) => {
                let start = stack.len();
                for element in node
                    .children()
                    .filter(|c| c.kind() == SyntaxKind::ANNOTATION_ELEM)
                {
                    let keyed = element
                        .children_with_tokens()
                        .any(|e| e.kind() == SyntaxKind::EQ);
                    for (i, value) in element.children().enumerate() {
                        if keyed && i == 0 && value.kind() == SyntaxKind::NAME_REF {
                            continue;
                        }
                        stack.push(Work::ElementValue(value));
                    }
                }
                stack[start..].reverse();
            }
            Work::ElementValue(node) => match node.kind() {
                SyntaxKind::ANNOTATION => stack.push(Work::Annotation(node)),
                kind if java::Stmt::can_cast(kind) => {}
                _ => exprs.push(node),
            },
        }
    }
    exprs
}

/// Collect Kotlin annotation value arguments as `(expr, arg_node)` pairs in
/// source order, iteratively without recursion.
pub(super) fn collect_kotlin_args(
    annotations: &[SyntaxNode],
) -> Vec<(Option<SyntaxNode>, SyntaxNode)> {
    let mut args = Vec::new();
    let push_arg = |args: &mut Vec<(Option<SyntaxNode>, SyntaxNode)>, arg: SyntaxNode| {
        if let Some(expr) = super::kt_value_arg_expr(&arg) {
            args.push((Some(expr), arg));
        } else if let Some(error) = arg.children().find(|c| c.kind() == SyntaxKind::ERROR) {
            args.push((Some(error), arg));
        }
    };
    for annotation in annotations {
        if annotation.kind() != SyntaxKind::KT_ANNOTATION {
            continue;
        }
        for child in annotation.children() {
            match child.kind() {
                SyntaxKind::KT_VALUE_ARG_LIST => {
                    for arg in child
                        .children()
                        .filter(|c| c.kind() == SyntaxKind::KT_VALUE_ARG)
                    {
                        push_arg(&mut args, arg);
                    }
                }
                SyntaxKind::KT_ANNOTATION_ENTRY => {
                    for list in child
                        .children()
                        .filter(|c| c.kind() == SyntaxKind::KT_VALUE_ARG_LIST)
                    {
                        for arg in list
                            .children()
                            .filter(|c| c.kind() == SyntaxKind::KT_VALUE_ARG)
                        {
                            push_arg(&mut args, arg);
                        }
                    }
                }
                _ => {}
            }
        }
    }
    args
}

/// The annotations with values on the declarations of the class `class`,
/// declared inside a body, that are no body of their own: a Kotlin primary
/// constructor and property, a Java record component and enum constant.
pub(super) fn on_inner_class_parts(class: &SyntaxNode) -> Vec<SyntaxNode> {
    let mut annotations = Vec::new();
    for list in class.children() {
        match list.kind() {
            SyntaxKind::KT_PRIMARY_CONSTRUCTOR => annotations.extend(in_kotlin_header(&list)),
            SyntaxKind::KT_CLASS_BODY => annotations.extend(
                list.children()
                    .filter(|c| c.kind() == SyntaxKind::KT_PROPERTY_DECL)
                    .flat_map(|property| in_kotlin_header(&property)),
            ),
            _ => annotations.extend(
                list.children()
                    .filter(|c| {
                        matches!(
                            c.kind(),
                            SyntaxKind::RECORD_COMPONENT | SyntaxKind::ENUM_CONSTANT
                        )
                    })
                    .flat_map(|part| on_java(&part)),
            ),
        }
    }
    annotations.retain(|annotation| {
        annotation.descendants().any(|n| {
            matches!(
                n.kind(),
                SyntaxKind::ANNOTATION_ELEM | SyntaxKind::KT_VALUE_ARG_LIST
            )
        })
    });
    annotations
}

/// Whether the annotations on the Java field declaration `node` belong to
/// the body of its variable `name`: the first one's, of several.
pub(super) fn owns_field_annotations(node: &SyntaxNode, name: &str) -> bool {
    node.children()
        .find(|c| c.kind() == SyntaxKind::DECLARATOR)
        .and_then(|d| super::node_ident_text(&d))
        .is_none_or(|first| first == name)
}

/// Lower the element values of `annotations` and the element values
/// `defaults` holds, a Java annotation interface element's default after its
/// `default`, into one block of expression statements (ADR-0766), or `None`
/// when they give no value.
pub(super) fn lower_annotation_values<'db>(
    ctx: &mut LoweringCtx<'db>,
    annotations: &[SyntaxNode],
    defaults: &[SyntaxNode],
) -> Option<ExprId<'db>> {
    let values = lower_values(ctx, annotations, defaults);
    if values.is_empty() {
        return None;
    }
    let stmts = values
        .into_iter()
        .map(|value| ctx.alloc_stmt(Stmt::Expr(value), None))
        .collect();
    Some(ctx.alloc_expr(
        Expr::Block {
            stmts,
            tail: None,
            label: None,
        },
        None,
    ))
}

/// The values, each lowered as an expression. An element's key isn't one, and
/// an annotation's name isn't one either: navigation resolves both from the
/// header.
fn lower_values<'db>(
    ctx: &mut LoweringCtx<'db>,
    annotations: &[SyntaxNode],
    defaults: &[SyntaxNode],
) -> Vec<ExprId<'db>> {
    let kt_args = collect_kotlin_args(annotations);
    let java_exprs = collect_java_exprs(annotations, defaults);
    let mut values = Vec::with_capacity(kt_args.len() + java_exprs.len());
    if !kt_args.is_empty() {
        values.extend(lower_kotlin::driver::run_annotation_args(ctx, kt_args));
    }
    if !java_exprs.is_empty() {
        values.extend(lower_java::driver::run_annotation_exprs(ctx, java_exprs));
    }
    values
}

#[cfg(test)]
mod tests {
    use rowan::GreenNodeBuilder;
    use vlie_common::SyntaxKind;
    use vlie_parser::SyntaxNode;

    use super::{collect_java_exprs, lower_annotation_values};
    use crate::lower::test_support::{raw, with_ctx};
    use crate::{Expr, Stmt};

    #[test]
    fn malformed_java_annotation_keeps_error_node_and_skips_statement_child() {
        // Synthetic CST: `@A(<ERROR>, return 1;)` containing both an `ERROR`
        // child and a `RETURN_STMT` child inside `ANNOTATION_ELEM`.
        let mut b = GreenNodeBuilder::new();
        b.start_node(raw(SyntaxKind::ANNOTATION));
        b.token(raw(SyntaxKind::AT), "@");
        b.start_node(raw(SyntaxKind::NAME_REF));
        b.token(raw(SyntaxKind::IDENT), "A");
        b.finish_node();
        b.token(raw(SyntaxKind::L_PAREN), "(");
        b.start_node(raw(SyntaxKind::ANNOTATION_ELEM));
        b.start_node(raw(SyntaxKind::ERROR));
        b.token(raw(SyntaxKind::COMMA), ",");
        b.finish_node();
        b.start_node(raw(SyntaxKind::RETURN_STMT));
        b.token(raw(SyntaxKind::RETURN_KW), "return");
        b.start_node(raw(SyntaxKind::LITERAL_EXPR));
        b.token(raw(SyntaxKind::INT_LITERAL), "1");
        b.finish_node();
        b.token(raw(SyntaxKind::SEMICOLON), ";");
        b.finish_node();
        b.finish_node(); // ANNOTATION_ELEM
        b.token(raw(SyntaxKind::R_PAREN), ")");
        b.finish_node(); // ANNOTATION
        let annotation = SyntaxNode::new_root(b.finish());

        let collected = collect_java_exprs(std::slice::from_ref(&annotation), &[]);
        assert_eq!(
            collected.len(),
            1,
            "must keep ERROR element value and skip RETURN_STMT"
        );
        assert_eq!(collected[0].kind(), SyntaxKind::ERROR);

        with_ctx(|ctx| {
            let block = lower_annotation_values(ctx, std::slice::from_ref(&annotation), &[])
                .expect("ERROR annotation value must lower to a block");
            let Expr::Block { ref stmts, .. } = ctx.exprs[block] else {
                panic!("expected block");
            };
            assert_eq!(stmts.len(), 1);
            let Stmt::Expr(expr) = ctx.stmts[stmts[0]] else {
                panic!("expected expr stmt");
            };
            assert!(matches!(ctx.exprs[expr], Expr::Missing));
            let kind = ctx
                .source_map
                .expr_source(expr)
                .and_then(Option::as_ref)
                .map(|ptr| ptr.kind());
            assert_eq!(kind, Some(SyntaxKind::ERROR));
        });
    }
}
