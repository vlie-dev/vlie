// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java CST → HIR lowering.

#[cfg(test)]
mod absent_operator_tests;
pub(super) mod driver;
pub(super) mod expr;
mod field_init;
mod introduction;
mod kind;
pub(crate) mod sites;
mod stmt;
mod switch;

pub(crate) use expr::lower_enum_constant;
pub use field_init::FieldInit;
pub(crate) use field_init::FieldInitOverrides;
pub(crate) use field_init::{PluginConstructorBody, lower_field_init};

use smol_str::SmolStr;
use vlie_common::SyntaxKind;
use vlie_def::TypeRef;
use vlie_parser::ast::java;
use vlie_parser::{AstNode, SyntaxNode};

pub(super) use super::{
    LoweringCtx, child_node, child_nodes, node_ident_range, node_ident_text, ptr_of,
};
use crate::lower::annotations;
use crate::{AnonMethodInfo, Binding, Expr, ExprId, LocalClassInfo, Pat, PatId, Stmt, StmtId};

// Private glob imports bring submodule items into `lower_java` namespace,
// visible to all descendant submodules via `super::`.
use expr::lower_expr;
use introduction::{introduced_when, record_conflicts};
use kind::*;

// Re-exported for `ast_id::count_java_field_names`, which must mirror the def
// collector's field-name scan and therefore needs the same type-kind predicate.
use crate::lower::util::pattern_is_final;
pub(crate) use kind::is_java_type;

// ── Entry points ──────────────────────────────────────────────────────────────

/// Lower function/constructor parameters to HIR PatId list. A compact
/// constructor's are its record's components (JLS 8.10.4.2).
pub(crate) fn lower_params<'db>(
    ctx: &mut LoweringCtx<'db>,
    func_node: &SyntaxNode,
) -> Box<[PatId<'db>]> {
    let Some(param_list) =
        child_node(func_node, SyntaxKind::PARAM_LIST).and_then(java::ParamList::cast)
    else {
        return compact_constructor_components(func_node)
            .map(|component| lower_param(ctx, &component))
            .collect();
    };
    param_list
        .params()
        .filter(|p| !vlie_def::decl_syntax::is_receiver_parameter(p.syntax()))
        .map(|p| lower_param(ctx, p.syntax()))
        .collect::<Vec<_>>()
        .into_boxed_slice()
}

/// The components of the record whose compact constructor `node` is, or none
/// for another declaration.
fn compact_constructor_components(node: &SyntaxNode) -> impl Iterator<Item = SyntaxNode> {
    Some(node)
        .filter(|node| {
            node.kind() == SyntaxKind::CONSTRUCTOR_DECL
                && child_node(node, SyntaxKind::PARAM_LIST).is_none()
        })
        .and_then(|node| java::RecordDecl::cast(node.parent()?.parent()?))
        .into_iter()
        .flat_map(|record| record.components().collect::<Vec<_>>())
}

fn lower_param<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> PatId<'db> {
    let name = node_ident_text(node).unwrap_or_else(|| SmolStr::new_inline("_"));
    // A Java parameter is single-assignment only when declared `final`; a plain
    // parameter may be freely reassigned in the body. Mark mutability from the
    // modifier so finality analysis can flag writes to `final` parameters.
    let is_final = child_node(node, SyntaxKind::MODIFIER_LIST)
        .map(|ml| {
            ml.children_with_tokens()
                .any(|it| matches!(it, rowan::NodeOrToken::Token(t) if t.text() == "final"))
        })
        .unwrap_or(false);
    let binding = ctx.alloc_binding(
        Binding {
            name,
            is_mutable: !is_final,
            annotations: Box::new([]),
        },
        Some(ptr_of(node)),
        node_ident_range(node),
    );
    ctx.alloc_pat_with_ptr(
        Pat::Bind {
            binding,
            subpat: None,
        },
        node,
    )
}

/// Lower the body block of a Java method/constructor.
/// Returns `Some(id)` when a `BLOCK` body was found and lowered. Returns `None`
/// for declaration-only methods and methods whose missing body is already diagnosed
/// by the syntax analysis.
pub(crate) fn lower_function_body<'db>(
    ctx: &mut LoweringCtx<'db>,
    func_node: &SyntaxNode,
) -> Option<ExprId<'db>> {
    let block = child_node(func_node, SyntaxKind::BLOCK)?;
    let body = lower_block(ctx, &block);
    if func_node.kind() == SyntaxKind::CONSTRUCTOR_DECL {
        insert_implicit_super_call(ctx, body, &block);
    }
    Some(body)
}

/// The body of the default constructor of the class `class_node` declares
/// (JLS 8.8.9): `super()`, as javac's `TypeEnter` builds it at the class's
/// position, its `class` keyword, where a diagnostic about the call reports.
pub(crate) fn lower_default_constructor<'db>(
    ctx: &mut LoweringCtx<'db>,
    class_node: &SyntaxNode,
) -> Option<ExprId<'db>> {
    let keyword = class_node
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| t.kind() == SyntaxKind::CLASS_KW)?;
    let call = implicit_super_call(ctx, &keyword);
    let stmt = ctx.alloc_stmt(Stmt::Expr(call), None);
    Some(ctx.alloc_expr(
        Expr::Block {
            stmts: Box::new([stmt]),
            tail: None,
            label: None,
        },
        None,
    ))
}

/// A `super()` call with no arguments that lowering adds for no source text
/// of its own, reported at `at`.
fn implicit_super_call<'db>(
    ctx: &mut LoweringCtx<'db>,
    at: &vlie_parser::SyntaxToken,
) -> ExprId<'db> {
    let call = ctx.alloc_expr(
        Expr::Call {
            receiver: None,
            method_name: SmolStr::new_inline("super"),
            args: Box::new([]),
            arg_names: Box::new([]),
            type_args: Box::new([]),
            outer: None,
        },
        None,
    );
    ctx.source_map.report_sites.insert(
        call,
        crate::source_map::CstPtr::new(at.text_range(), at.kind()),
    );
    call
}

/// Starts the constructor body `body`, lowered from `block`, with the
/// `super()` call JLS 8.8.7 makes implicit when no statement of the body is
/// an explicit constructor invocation, as javac's `Attr.visitMethodDef`
/// prepends one at the body's `{` (`TreeInfo.hasAnyConstructorCall`), so the
/// superclass constructor it selects is resolved, checked for access and
/// deprecation, and its exceptions are thrown, like a written one's. A
/// diagnostic about the call reports at the `{`. Inference resolves none
/// for an enum's constructor, whose superclass constructor javac calls in
/// its own way, nor for `java.lang.Object`'s.
fn insert_implicit_super_call<'db>(
    ctx: &mut LoweringCtx<'db>,
    body: ExprId<'db>,
    block: &SyntaxNode,
) {
    let Expr::Block { stmts, tail, label } = &ctx.exprs[body] else {
        return;
    };
    let explicit = stmts.iter().any(|&stmt| {
        matches!(ctx.stmts[stmt], Stmt::Expr(e) if matches!(
            &ctx.exprs[e],
            Expr::Call { method_name, .. } if method_name == "this" || method_name == "super"
        ))
    });
    let Some(brace) = block
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| t.kind() == SyntaxKind::L_BRACE)
    else {
        return;
    };
    if explicit {
        return;
    }
    let (stmts, tail, label) = (stmts.clone(), *tail, *label);
    let call = implicit_super_call(ctx, &brace);
    let stmt = ctx.alloc_stmt(Stmt::Expr(call), None);
    let stmts: Box<[StmtId<'db>]> = std::iter::once(stmt).chain(stmts.iter().copied()).collect();
    ctx.exprs[body] = Expr::Block { stmts, tail, label };
}

/// The initializer of the declarator named `name` in the `FIELD_DECL`
/// `field_node`, lowered as the field's body, or `None` when it has none.
/// One `FIELD_DECL` holds every declarator of `int a = 1, b = a + 1;`, each
/// a `DECLARATOR` with its own name and initializer.
pub(crate) fn lower_field_initializer<'db>(
    ctx: &mut LoweringCtx<'db>,
    field_node: &SyntaxNode,
    name: &str,
) -> Option<ExprId<'db>> {
    let declarator = field_node
        .children()
        .filter(|c| c.kind() == SyntaxKind::DECLARATOR)
        .find(|d| {
            child_node(d, SyntaxKind::NAME)
                .and_then(|n| {
                    n.children_with_tokens()
                        .filter_map(|t| t.into_token())
                        .find(|t| t.kind() == SyntaxKind::IDENT)
                })
                .is_some_and(|ident| ident.text() == name)
        })?;
    let init = declarator_initializer(&declarator)?;
    Some(lower_expr(ctx, &init))
}

/// The field initializers and initializer blocks a Java anonymous or local
/// class body declares, each a body of its own (JLS 8.3.2, 8.6, 8.7).
pub(crate) fn inner_bodies(
    class: &SyntaxNode,
    class_body: Option<&SyntaxNode>,
) -> crate::InnerBodies {
    let members = || class_body.into_iter().flat_map(|body| body.children());
    let fields = members()
        .filter(|c| c.kind() == SyntaxKind::FIELD_DECL)
        .flat_map(|field| {
            let cst_ptr = ptr_of(&field);
            field
                .children()
                .filter(|d| d.kind() == SyntaxKind::DECLARATOR)
                .filter_map(|d| node_ident_text(&d))
                .map(move |name| crate::InnerFieldInfo {
                    name,
                    cst_ptr: cst_ptr.clone(),
                })
                .collect::<Vec<_>>()
        })
        .chain(
            members()
                .filter(|c| c.kind() == SyntaxKind::ENUM_CONSTANT)
                .filter_map(|constant| {
                    Some(crate::InnerFieldInfo {
                        name: node_ident_text(&constant)?,
                        cst_ptr: ptr_of(&constant),
                    })
                }),
        )
        .collect();
    let initializers = members()
        .filter(|c| c.kind() == SyntaxKind::INITIALIZER_BLOCK)
        .map(|c| ptr_of(&c))
        .collect();
    crate::InnerBodies {
        properties: Box::new([]),
        class_init: Box::default(),
        annotations: annotations::on_inner_class_parts(class)
            .iter()
            .map(SyntaxNode::text_range)
            .collect(),
        fields,
        initializers,
    }
}

// ── Block ─────────────────────────────────────────────────────────────────────

/// Register a local class declaration (`class Foo { ... }` inside a method body)
/// in `ctx.local_classes`. No statement is emitted — class declarations are items.
/// Type inference reads `body.local_classes` to resolve `new Foo()` to this type.
fn register_local_class<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> Vec<SyntaxNode> {
    ctx.record_unlowered_capture_names(node);
    register_local_class_inner(ctx, node, None, None)
}

/// Registers each type the body of the anonymous class at `anon_index`
/// declares as a member, so a method of that class can name it (JLS 8.1.3):
/// `new MapEntry(node)` beside `final class MapEntry` in the same body.
/// Returns all annotation element-value expression nodes collected from the
/// registered declarations for the active lowering driver to lower.
pub(crate) fn register_anonymous_member_types<'db>(
    ctx: &mut LoweringCtx<'db>,
    class_body: &SyntaxNode,
    anon_index: u32,
) -> Vec<SyntaxNode> {
    let mut ann_exprs = Vec::new();
    for child in class_body.children().filter(|c| {
        matches!(
            c.kind(),
            SyntaxKind::CLASS_DECL
                | SyntaxKind::INTERFACE_DECL
                | SyntaxKind::ENUM_DECL
                | SyntaxKind::RECORD_DECL
        )
    }) {
        ann_exprs.extend(register_local_class_inner(
            ctx,
            &child,
            None,
            Some(anon_index),
        ));
    }
    ann_exprs
}

/// Registers `node` and, iteratively, every type it declares as a member.
///
/// A member type of a local class becomes its own sibling entry carrying
/// `parent_local_index`, so the whole existing local-class machinery
/// (`CstPtr` re-parse, member lookup, supertype resolution) reaches it
/// unchanged — see `LocalClassInfo::parent_local_index`.
fn register_local_class_inner<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
    parent_local_index: Option<u32>,
    parent_anonymous_index: Option<u32>,
) -> Vec<SyntaxNode> {
    let mut ann_exprs = Vec::new();
    let mut stack = vec![(node.clone(), parent_local_index, parent_anonymous_index)];
    while let Some((node, parent_local_index, parent_anonymous_index)) = stack.pop() {
        ann_exprs.extend(annotations::java_exprs_on(&node));
        let name = node_ident_text(&node).unwrap_or_else(|| SmolStr::new_inline("_"));
        let declaration_site = ptr_of(&node);
        let class_body = node
            .children()
            .find(|c| matches!(c.kind(), SyntaxKind::CLASS_BODY | SyntaxKind::ENUM_BODY));
        let bodies = inner_bodies(&node, class_body.as_ref());
        // Its methods and constructors, each a body of its own (JLS 8.8).
        let methods: Box<[AnonMethodInfo]> = class_body
            .as_ref()
            .map(|body| {
                body.children()
                    .filter(|c| {
                        matches!(
                            c.kind(),
                            SyntaxKind::METHOD_DECL | SyntaxKind::CONSTRUCTOR_DECL
                        )
                    })
                    .map(|m| AnonMethodInfo {
                        name: node_ident_text(&m).unwrap_or_else(|| SmolStr::new_inline("_")),
                        cst_ptr: ptr_of(&m),
                        has_expression_body: false,
                    })
                    .collect::<Vec<_>>()
                    .into_boxed_slice()
            })
            .unwrap_or_default();
        let (superclass, interfaces) = local_class_supertypes(&node);
        // The class's own `<T>`: reuses `vlie_def`'s own extractor rather than
        // re-deriving type parameters here, so a local declaration and a
        // top-level one agree on what a type parameter is (bounds included).
        let type_params = child_node(&node, SyntaxKind::TYPE_PARAM_LIST)
            .map(|n| vlie_def::java_type_params(&n))
            .unwrap_or_default();
        let kind = match node.kind() {
            SyntaxKind::INTERFACE_DECL => vlie_def::ClassKind::Interface,
            SyntaxKind::ENUM_DECL => vlie_def::ClassKind::Enum,
            SyntaxKind::RECORD_DECL => vlie_def::ClassKind::Record,
            SyntaxKind::ANNOTATION_DECL => vlie_def::ClassKind::AnnotationDecl,
            _ => vlie_def::ClassKind::Class,
        };
        let my_index = ctx.alloc_local_class(LocalClassInfo {
            kind,
            name,
            declaration_site,
            methods,
            bodies,
            type_params,
            superclass,
            interfaces,
            parent_local_index,
            parent_anonymous_index,
        });

        // Member types, registered after the owner so `my_index` is stable.
        if let Some(body) = class_body {
            let start = stack.len();
            for child in body.children().filter(|c| {
                matches!(
                    c.kind(),
                    SyntaxKind::CLASS_DECL
                        | SyntaxKind::INTERFACE_DECL
                        | SyntaxKind::ENUM_DECL
                        | SyntaxKind::RECORD_DECL
                )
            }) {
                stack.push((child, Some(my_index), None));
            }
            stack[start..].reverse();
        }
    }
    ann_exprs
}

/// A local class/interface/enum/record declaration's own `extends`/
/// `implements` clause(s) — mirrors `vlie_def`'s top-level item-tree
/// collector (`collect_class`'s `superclass`/`interfaces` handling), which a
/// local declaration cannot reuse directly (it lives one crate layer above,
/// in the semantic-facing HIR lowering rather than the parse-only item tree).
fn local_class_supertypes(node: &SyntaxNode) -> (Option<TypeRef>, Box<[TypeRef]>) {
    let superclass = java::ClassDecl::cast(node.clone())
        .and_then(|c| c.super_class())
        .and_then(|sc| sc.syntax().children().find(|n| is_java_type(n.kind())))
        .map(|n| vlie_def::java_type_ref(&n));

    let mut interfaces: Vec<TypeRef> = child_node(node, SyntaxKind::IMPLEMENTS_LIST)
        .map(|n| {
            n.children()
                .filter(|c| is_java_type(c.kind()))
                .map(|c| vlie_def::java_type_ref(&c))
                .collect()
        })
        .unwrap_or_default();
    if node.kind() == SyntaxKind::INTERFACE_DECL {
        interfaces.extend(
            child_node(node, SyntaxKind::EXTENDS_LIST)
                .into_iter()
                .flat_map(|n| {
                    n.children()
                        .filter(|c| is_java_type(c.kind()))
                        .map(|c| vlie_def::java_type_ref(&c))
                        .collect::<Vec<_>>()
                }),
        );
    }
    (superclass, interfaces.into_boxed_slice())
}

pub(crate) fn lower_block<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    driver::run_block_inserting(ctx, node, None)
}

/// Lower the block `node`, placing the already lowered statement of `insert`
/// right after the block's own statement it names.
fn lower_block_inserting<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
    insert: Option<&(SyntaxNode, StmtId<'db>)>,
) -> ExprId<'db> {
    driver::run_block_inserting(ctx, node, insert)
}

/// Opens a scope for each set of pattern variables the block statement
/// `stmt` introduces into the statements after it (JLS 6.3.2.1), each one
/// conditional on its JLS 6.3.2 rule, and answers how many it opened. The
/// caller pops them where its block ends. A statement that isn't directly in
/// a block introduces nothing anywhere, so its record is dropped here or
/// never read.
pub(super) fn open_introduced_scopes<'db>(ctx: &mut LoweringCtx<'db>, stmt: ExprId<'db>) -> usize {
    let introduced = ctx
        .statement_introductions
        .remove(&stmt)
        .unwrap_or_default();
    let opened = introduced.len();
    for each in introduced {
        ctx.push_introduced_scope(each);
    }
    opened
}

/// The declared type of one declarator: the declaration's shared type with
/// one array layer per `[]` in the declarator's own `DIMENSIONS`, because
/// JLS 10.2 gives each declarator of `T a[], b;` its own dimensions. A `var`
/// declaration has no shared type and keeps none.
pub(super) fn with_declarator_dims(
    type_ref: Option<TypeRef>,
    declarator: &SyntaxNode,
) -> Option<TypeRef> {
    Some(vlie_def::java_trailing_dimensions(type_ref?, declarator))
}

/// Find the initializer expression inside a DECLARATOR: the first child node that
/// appears after the `=` token. Annotated dims (`x @TA [] = e`) place ANNOTATION
/// nodes before the `=`, so taking the first child node would be wrong.
pub(crate) fn declarator_initializer(decl: &SyntaxNode) -> Option<SyntaxNode> {
    let mut saw_eq = false;
    for child in decl.children_with_tokens() {
        match child {
            rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::EQ => saw_eq = true,
            rowan::NodeOrToken::Node(n) if saw_eq => return Some(n),
            _ => {}
        }
    }
    None
}

pub(super) fn lower_local_type_decl_expr<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
) -> (ExprId<'db>, Vec<SyntaxNode>) {
    let ann_exprs = register_local_class(ctx, node);
    let id = ctx.alloc_expr_with_ptr(
        Expr::Block {
            stmts: Box::new([]),
            tail: None,
            label: None,
        },
        node,
    );
    (id, ann_exprs)
}

// ── Pattern ───────────────────────────────────────────────────────────────────

pub(super) fn lower_pattern_node<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> PatId<'db> {
    enum PatTask {
        Lower(SyntaxNode),
        FinishRecord {
            node: SyntaxNode,
            type_ref: Box<TypeRef>,
            field_count: usize,
        },
    }

    let mut tasks = vec![PatTask::Lower(node.clone())];
    let mut results: Vec<PatId<'db>> = Vec::new();

    while let Some(task) = tasks.pop() {
        match task {
            PatTask::Lower(mut cur) => {
                // Unwrap parenthesized patterns iteratively.
                while cur.kind() == SyntaxKind::TYPE_PATTERN {
                    let Some(inner) = cur.children().find(|c| {
                        matches!(
                            c.kind(),
                            SyntaxKind::TYPE_PATTERN
                                | SyntaxKind::RECORD_PATTERN
                                | SyntaxKind::UNNAMED_PATTERN
                        )
                    }) else {
                        break;
                    };
                    cur = inner;
                }
                match cur.kind() {
                    SyntaxKind::TYPE_PATTERN => {
                        // A `var` component keeps the type name `var`, and takes the
                        // record component's type (JLS 14.30.1).
                        let type_ref = cur
                            .children()
                            .find(|c| is_java_type(c.kind()))
                            .map(|t| java_type_ref(&t))
                            .unwrap_or(TypeRef::Error);
                        let binding = node_ident_text(&cur).map(|name| {
                            ctx.alloc_binding(
                                Binding {
                                    name,
                                    // Mutable unless declared `final` — see
                                    // `pattern_is_final`.
                                    is_mutable: !pattern_is_final(&cur),
                                    annotations: Box::new([]),
                                },
                                Some(ptr_of(&cur)),
                                node_ident_range(&cur),
                            )
                        });
                        results.push(ctx.alloc_pat_with_ptr(
                            Pat::TypeTest {
                                type_ref,
                                binding,
                                negated: false,
                            },
                            &cur,
                        ));
                    }
                    SyntaxKind::RECORD_PATTERN => {
                        let mut children = cur.children();
                        let type_ref = children
                            .next()
                            .filter(|c| is_java_type(c.kind()))
                            .map(|t| java_type_ref(&t))
                            .unwrap_or(TypeRef::Error);
                        let field_nodes: Vec<SyntaxNode> = children
                            .filter(|c| {
                                matches!(
                                    c.kind(),
                                    SyntaxKind::TYPE_PATTERN
                                        | SyntaxKind::RECORD_PATTERN
                                        | SyntaxKind::UNNAMED_PATTERN
                                )
                            })
                            .collect();
                        let field_count = field_nodes.len();
                        tasks.push(PatTask::FinishRecord {
                            node: cur,
                            type_ref: Box::new(type_ref),
                            field_count,
                        });
                        for field in field_nodes.into_iter().rev() {
                            tasks.push(PatTask::Lower(field));
                        }
                    }
                    SyntaxKind::UNNAMED_PATTERN => {
                        results.push(ctx.alloc_pat_with_ptr(Pat::Wild, &cur));
                    }
                    _ => {
                        results.push(ctx.alloc_pat_with_ptr(Pat::Wild, &cur));
                    }
                }
            }
            PatTask::FinishRecord {
                node,
                type_ref,
                field_count,
            } => {
                let start = results.len() - field_count;
                let fields: Box<[PatId<'db>]> = results.drain(start..).collect();
                results.push(ctx.alloc_pat_with_ptr(
                    Pat::Destructure {
                        type_ref: Some(*type_ref),
                        fields,
                    },
                    &node,
                ));
            }
        }
    }

    results
        .pop()
        .expect("invariant: lower_pattern_node always produces one PatId")
}

// ── End of pattern helpers ────────────────────────────────────────────────────
