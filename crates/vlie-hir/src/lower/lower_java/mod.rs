// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java CST → HIR lowering.

#[cfg(test)]
mod absent_operator_tests;
mod expr;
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
use vlie_parser::ast::java::{HasDeclarators, HasModifierList};
use vlie_parser::{AstNode, SyntaxNode};

pub(super) use super::{
    LoweringCtx, child_node, child_nodes, node_ident_range, node_ident_text, ptr_of,
};
use crate::scopes::ScopeKind;
use crate::{AnonMethodInfo, Binding, Expr, ExprId, LocalClassInfo, Pat, PatId, Stmt, StmtId};

// Private glob imports bring submodule items into `lower_java` namespace,
// visible to all descendant submodules via `super::`.
use expr::*;
use introduction::{introduced_when, record_conflicts};
use kind::*;
use stmt::*;

// Re-exported for `ast_id::count_java_field_names`, which must mirror the def
// collector's field-name scan and therefore needs the same type-kind predicate.
use crate::lower::util::pattern_is_final;
pub(crate) use kind::is_java_type;
use switch::*;

// ── Entry points ──────────────────────────────────────────────────────────────

/// Lower function/constructor parameters to HIR PatId list.
pub(crate) fn lower_params<'db>(
    ctx: &mut LoweringCtx<'db>,
    func_node: &SyntaxNode,
) -> Box<[PatId<'db>]> {
    let Some(param_list) =
        child_node(func_node, SyntaxKind::PARAM_LIST).and_then(java::ParamList::cast)
    else {
        return Box::new([]);
    };
    param_list
        .params()
        .map(|p| lower_param(ctx, p.syntax()))
        .collect::<Vec<_>>()
        .into_boxed_slice()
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

/// Lower the element values of `annotations` and the element values
/// `defaults` holds, an annotation interface element's default after its
/// `default`, into one block of expression statements (ADR-0766), or `None`
/// when they give no value. An element's key isn't an expression, and an
/// annotation's name isn't one either: navigation resolves both from the
/// header.
pub(crate) fn lower_annotation_values<'db>(
    ctx: &mut LoweringCtx<'db>,
    annotations: &[SyntaxNode],
    defaults: &[SyntaxNode],
) -> Option<ExprId<'db>> {
    let mut stmts = Vec::new();
    for annotation in annotations {
        lower_annotation(ctx, annotation, &mut stmts);
    }
    for value in defaults {
        lower_element_value(ctx, value, &mut stmts);
    }
    if stmts.is_empty() {
        return None;
    }
    Some(ctx.alloc_expr(
        Expr::Block {
            stmts: stmts.into_boxed_slice(),
            tail: None,
            label: None,
        },
        None,
    ))
}

/// Lower the element values of the annotation `node` into `stmts`.
fn lower_annotation<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
    stmts: &mut Vec<StmtId<'db>>,
) {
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
            lower_element_value(ctx, &value, stmts);
        }
    }
}

/// Lower the element value `node` into `stmts`: a nested annotation's own
/// values, or an expression. The elements of an array of values are each a
/// node of their own.
fn lower_element_value<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
    stmts: &mut Vec<StmtId<'db>>,
) {
    match node.kind() {
        SyntaxKind::ANNOTATION => lower_annotation(ctx, node, stmts),
        // A body or a statement after a value is a recovery the parser
        // made, which holds no value.
        SyntaxKind::BLOCK | SyntaxKind::IF_STMT | SyntaxKind::ERROR => {}
        _ => {
            let expr = lower_expr(ctx, node);
            stmts.push(ctx.alloc_stmt(Stmt::Expr(expr), None));
        }
    }
}

/// The field initializers and initializer blocks a Java anonymous or local
/// class body declares, each a body of its own (JLS 8.3.2, 8.6, 8.7).
pub(crate) fn inner_bodies(class_body: &SyntaxNode) -> crate::InnerBodies {
    let fields = class_body
        .children()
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
        .collect();
    let initializers = class_body
        .children()
        .filter(|c| c.kind() == SyntaxKind::INITIALIZER_BLOCK)
        .map(|c| ptr_of(&c))
        .collect();
    crate::InnerBodies {
        fields,
        initializers,
    }
}

// ── Block ─────────────────────────────────────────────────────────────────────

/// Register a local class declaration (`class Foo { ... }` inside a method body)
/// in `ctx.local_classes`. No statement is emitted — class declarations are items.
/// Type inference reads `body.local_classes` to resolve `new Foo()` to this type.
fn register_local_class<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) {
    ctx.record_unlowered_capture_names(node);
    register_local_class_inner(ctx, node, None, None);
}

/// Registers each type the body of the anonymous class at `anon_index`
/// declares as a member, so a method of that class can name it (JLS 8.1.3):
/// `new MapEntry(node)` beside `final class MapEntry` in the same body.
pub(crate) fn register_anonymous_member_types<'db>(
    ctx: &mut LoweringCtx<'db>,
    class_body: &SyntaxNode,
    anon_index: u32,
) {
    for child in class_body.children().filter(|c| {
        matches!(
            c.kind(),
            SyntaxKind::CLASS_DECL
                | SyntaxKind::INTERFACE_DECL
                | SyntaxKind::ENUM_DECL
                | SyntaxKind::RECORD_DECL
        )
    }) {
        register_local_class_inner(ctx, &child, None, Some(anon_index));
    }
}

/// Registers `node` and, recursively, every type it declares as a member.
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
) {
    let name = node_ident_text(node).unwrap_or_else(|| SmolStr::new_inline("_"));
    let declaration_site = ptr_of(node);
    let bodies = child_node(node, SyntaxKind::CLASS_BODY)
        .map(|body| inner_bodies(&body))
        .unwrap_or_default();
    // Its methods and constructors, each a body of its own (JLS 8.8).
    let methods: Box<[AnonMethodInfo]> = child_node(node, SyntaxKind::CLASS_BODY)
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
    let (superclass, interfaces) = local_class_supertypes(node);
    // The class's own `<T>`: reuses `vlie_def`'s own extractor rather than
    // re-deriving type parameters here, so a local declaration and a
    // top-level one agree on what a type parameter is (bounds included).
    let type_params = child_node(node, SyntaxKind::TYPE_PARAM_LIST)
        .map(|n| vlie_def::java_type_params(&n))
        .unwrap_or_default();
    let kind = match node.kind() {
        SyntaxKind::INTERFACE_DECL => vlie_def::ClassKind::Interface,
        SyntaxKind::ENUM_DECL => vlie_def::ClassKind::Enum,
        SyntaxKind::RECORD_DECL => vlie_def::ClassKind::Record,
        SyntaxKind::ANNOTATION_DECL => vlie_def::ClassKind::AnnotationDecl,
        _ => vlie_def::ClassKind::Class,
    };
    let my_index = ctx.local_classes.len() as u32;
    ctx.local_classes.push(LocalClassInfo {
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
    if let Some(body) = child_node(node, SyntaxKind::CLASS_BODY) {
        for child in body.children().filter(|c| {
            matches!(
                c.kind(),
                SyntaxKind::CLASS_DECL
                    | SyntaxKind::INTERFACE_DECL
                    | SyntaxKind::ENUM_DECL
                    | SyntaxKind::RECORD_DECL
            )
        }) {
            register_local_class_inner(ctx, &child, Some(my_index), None);
        }
    }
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
    lower_block_inserting(ctx, node, None)
}

/// Lower the block `node`, placing the already lowered statement of `insert`
/// right after the block's own statement it names.
fn lower_block_inserting<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
    insert: Option<&(SyntaxNode, StmtId<'db>)>,
) -> ExprId<'db> {
    ctx.push_scope(ScopeKind::Block);
    // JLS §6.3: the scope of a local declared in a block is *the rest of* that
    // block, beginning with its own initializer — not the whole block. So each
    // declaration opens a nested scope that the statements after it live in,
    // and a use earlier in the block sees only what was already declared.
    //
    // Registering every local in one flat block scope instead made a name used
    // before its declaration bind to that local rather than to the field it
    // actually names, and definite assignment then read it as a local read
    // before assignment (J21001) on code javac accepts. Pushing before the
    // declaration is lowered, rather than after, is what keeps a self-reference
    // in the initializer (`int x = x;`) resolving to the local it is required
    // to.
    let mut opened_for_locals = 0usize;
    let mut stmts: Vec<StmtId<'db>> = Vec::new();
    for child in node.children() {
        match child.kind() {
            SyntaxKind::LOCAL_VAR_DECL => {
                ctx.push_scope(ScopeKind::Declaration);
                opened_for_locals += 1;
                lower_local_var_decl(ctx, &child, &mut stmts);
            }
            SyntaxKind::EMPTY_STMT => {}
            // A local class declaration registers the class in
            // ctx.local_classes, so type inference resolves `new LocalClass()`
            // to the local type, and keeps an empty statement at its place, so
            // the class's captures have a scope and a point in the flow.
            SyntaxKind::CLASS_DECL
            | SyntaxKind::INTERFACE_DECL
            | SyntaxKind::ENUM_DECL
            | SyntaxKind::RECORD_DECL => {
                let expr = lower_local_type_decl_expr(ctx, &child);
                let stmt = ctx.alloc_stmt_with_ptr(Stmt::Expr(expr), &child);
                stmts.push(stmt);
            }
            _ => {
                let expr = lower_stmt_or_expr(ctx, &child);
                let stmt = ctx.alloc_stmt_with_ptr(Stmt::Expr(expr), &child);
                stmts.push(stmt);
                opened_for_locals += open_introduced_scopes(ctx, expr);
            }
        }
        if let Some((_, stmt)) = insert.filter(|(after, _)| *after == child) {
            stmts.push(*stmt);
        }
    }
    for _ in 0..opened_for_locals {
        ctx.pop_scope();
    }
    // Allocated after the per-declaration scopes are closed, so the block
    // expression itself belongs to the block's own scope rather than to
    // whichever declaration happened to come last.
    let id = ctx.alloc_expr_with_ptr(
        Expr::Block {
            stmts: stmts.into_boxed_slice(),
            tail: None,
            label: None,
        },
        node,
    );
    ctx.pop_scope();
    id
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

fn lower_stmt_or_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    match node.kind() {
        SyntaxKind::IF_STMT => lower_if_stmt(ctx, node),
        SyntaxKind::FOR_STMT => lower_for_stmt(ctx, node),
        SyntaxKind::FOR_EACH_STMT => lower_for_each_stmt(ctx, node),
        SyntaxKind::WHILE_STMT => lower_while_stmt(ctx, node),
        SyntaxKind::DO_WHILE_STMT => lower_do_while_stmt(ctx, node),
        SyntaxKind::RETURN_STMT => lower_return_stmt(ctx, node),
        SyntaxKind::THROW_STMT => lower_throw_stmt(ctx, node),
        SyntaxKind::TRY_STMT => lower_try_stmt(ctx, node),
        SyntaxKind::BREAK_STMT => lower_break_stmt(ctx, node),
        SyntaxKind::CONTINUE_STMT => lower_continue_stmt(ctx, node),
        SyntaxKind::ASSERT_STMT => lower_assert_stmt(ctx, node),
        SyntaxKind::SYNCHRONIZED_STMT => lower_synchronized_stmt(ctx, node),
        SyntaxKind::LABELED_STMT => lower_labeled_stmt(ctx, node),
        SyntaxKind::LOCAL_VAR_DECL => lower_local_var_decl_expr(ctx, node),
        SyntaxKind::CLASS_DECL
        | SyntaxKind::INTERFACE_DECL
        | SyntaxKind::ENUM_DECL
        | SyntaxKind::RECORD_DECL => lower_local_type_decl_expr(ctx, node),
        SyntaxKind::EXPR_STMT => {
            if let Some(inner) = node.children().next() {
                let expr = lower_expr(ctx, &inner);
                ctx.statement_exprs.push(expr);
                expr
            } else {
                ctx.alloc_expr_with_ptr(Expr::Missing, node)
            }
        }
        SyntaxKind::SWITCH_STMT => lower_switch_stmt(ctx, node),
        SyntaxKind::YIELD_STMT => lower_yield_stmt(ctx, node),
        SyntaxKind::EMPTY_STMT => ctx.alloc_expr_with_ptr(
            Expr::Block {
                stmts: Box::new([]),
                tail: None,
                label: None,
            },
            node,
        ),
        SyntaxKind::BLOCK => lower_block(ctx, node),
        _ => lower_expr(ctx, node),
    }
}

// ── Local variable declarations ───────────────────────────────────────────────

fn lower_local_var_decl<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
    stmts: &mut Vec<StmtId<'db>>,
) {
    // `int a = 1, b = 2;` → multiple Stmt::Let entries.
    let lv = java::LocalVarDecl::cast(node.clone());
    let type_ref = extract_java_type_ref(node);
    let is_final = lv
        .as_ref()
        .and_then(|lv| lv.modifier_list())
        .map(|mods| {
            mods.syntax()
                .children_with_tokens()
                .any(|it| matches!(it, rowan::NodeOrToken::Token(t) if t.text() == "final"))
        })
        .unwrap_or(false);

    let declarators: Vec<java::Declarator> = lv
        .as_ref()
        .map(|lv| lv.declarators().collect())
        .unwrap_or_default();

    for decl in &declarators {
        let decl = decl.syntax();
        let name = node_ident_text(decl).unwrap_or_else(|| SmolStr::new_inline("_"));
        // The initializer is the node following the `=` token. We can't just take
        // the first child node: annotated C-style dims (`x @TA [] = e`) put ANNOTATION
        // nodes before the initializer, which would otherwise lower to Expr::Missing.
        let initializer = declarator_initializer(decl).map(|init| lower_expr(ctx, &init));

        let binding = ctx.alloc_binding(
            Binding {
                name,
                is_mutable: !is_final,
                annotations: Box::new([]),
            },
            Some(ptr_of(decl)),
            node_ident_range(decl),
        );
        let pat = ctx.alloc_pat_with_ptr(
            Pat::Bind {
                binding,
                subpat: None,
            },
            decl,
        );
        let stmt = ctx.alloc_stmt_with_ptr(
            Stmt::Let {
                pat,
                type_ref: with_declarator_dims(type_ref.clone(), decl),
                initializer,
                delegate: None,
                is_mutable: !is_final,
            },
            decl,
        );
        stmts.push(stmt);
    }

    // If there are no DECLARATOR children, the parser used the flat
    // single-declarator layout: a type node, bare IDENT/EQ tokens, an
    // optional initializer expression node, and a SEMICOLON token — not
    // wrapped in DECLARATOR. DECLARATOR only appears for comma-separated
    // multi-declarator lists (`int a = 1, b = 2;`).
    if declarators.is_empty() {
        let name = node_ident_text(node).unwrap_or_else(|| SmolStr::new_inline("_"));
        let initializer = node
            .children()
            .find(|c| {
                c.kind() != SyntaxKind::MODIFIER_LIST
                    && c.kind() != SyntaxKind::ANNOTATION
                    && !is_java_type(c.kind())
            })
            .map(|init| lower_expr(ctx, &init));
        let binding = ctx.alloc_binding(
            Binding {
                name,
                is_mutable: !is_final,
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
        let stmt = ctx.alloc_stmt_with_ptr(
            Stmt::Let {
                pat,
                type_ref: with_declarator_dims(type_ref, node),
                initializer,
                delegate: None,
                is_mutable: !is_final,
            },
            node,
        );
        stmts.push(stmt);
    }
}

/// The declared type of one declarator: the declaration's shared type with
/// one array layer per `[]` in the declarator's own `DIMENSIONS`, because
/// JLS 10.2 gives each declarator of `T a[], b;` its own dimensions. A `var`
/// declaration has no shared type and keeps none.
fn with_declarator_dims(type_ref: Option<TypeRef>, declarator: &SyntaxNode) -> Option<TypeRef> {
    let dims = declarator
        .children()
        .find(|c| c.kind() == SyntaxKind::DIMENSIONS)
        .map(|d| {
            d.children_with_tokens()
                .filter(|t| t.kind() == SyntaxKind::R_BRACKET)
                .count()
        })
        .unwrap_or(0);
    let mut type_ref = type_ref?;
    for _ in 0..dims {
        type_ref = TypeRef::Array {
            element: Box::new(type_ref),
        };
    }
    Some(type_ref)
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

fn lower_local_var_decl_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let mut stmts = Vec::new();
    lower_local_var_decl(ctx, node, &mut stmts);
    ctx.alloc_expr_with_ptr(
        Expr::Block {
            stmts: stmts.into_boxed_slice(),
            tail: None,
            label: None,
        },
        node,
    )
}

fn lower_local_type_decl_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    register_local_class(ctx, node);
    ctx.alloc_expr_with_ptr(
        Expr::Block {
            stmts: Box::new([]),
            tail: None,
            label: None,
        },
        node,
    )
}

// ── Pattern ───────────────────────────────────────────────────────────────────

pub(super) fn lower_pattern_node<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> PatId<'db> {
    match node.kind() {
        SyntaxKind::TYPE_PATTERN => {
            if let Some(inner) = node.children().find(|c| {
                matches!(
                    c.kind(),
                    SyntaxKind::TYPE_PATTERN
                        | SyntaxKind::RECORD_PATTERN
                        | SyntaxKind::UNNAMED_PATTERN
                )
            }) {
                return lower_pattern_node(ctx, &inner);
            }
            // A `var` component keeps the type name `var`, and takes the
            // record component's type (JLS 14.30.1).
            let type_ref = node
                .children()
                .find(|c| is_java_type(c.kind()))
                .map(|t| java_type_ref(&t))
                .unwrap_or(TypeRef::Error);
            let binding = node_ident_text(node).map(|name| {
                ctx.alloc_binding(
                    Binding {
                        name,
                        // Mutable unless declared `final` — see
                        // `pattern_is_final`.
                        is_mutable: !pattern_is_final(node),
                        annotations: Box::new([]),
                    },
                    Some(ptr_of(node)),
                    node_ident_range(node),
                )
            });
            ctx.alloc_pat_with_ptr(
                Pat::TypeTest {
                    type_ref,
                    binding,
                    negated: false,
                },
                node,
            )
        }
        SyntaxKind::RECORD_PATTERN => {
            let mut children = node.children();
            let type_ref = children
                .next()
                .filter(|c| is_java_type(c.kind()))
                .map(|t| java_type_ref(&t))
                .unwrap_or(TypeRef::Error);
            let fields: Vec<PatId<'db>> = children
                .filter(|c| {
                    matches!(
                        c.kind(),
                        SyntaxKind::TYPE_PATTERN
                            | SyntaxKind::RECORD_PATTERN
                            | SyntaxKind::UNNAMED_PATTERN
                    )
                })
                .map(|c| lower_pattern_node(ctx, &c))
                .collect();
            ctx.alloc_pat_with_ptr(
                Pat::Destructure {
                    type_ref: Some(type_ref),
                    fields: fields.into_boxed_slice(),
                },
                node,
            )
        }
        SyntaxKind::UNNAMED_PATTERN => ctx.alloc_pat_with_ptr(Pat::Wild, node),
        _ => ctx.alloc_pat_with_ptr(Pat::Wild, node),
    }
}

// ── Expr-or-block ─────────────────────────────────────────────────────────────

fn lower_expr_or_block<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    match node.kind() {
        SyntaxKind::BLOCK => lower_block(ctx, node),
        SyntaxKind::THROW_STMT => lower_throw_stmt(ctx, node),
        _ => lower_expr(ctx, node),
    }
}

// ── Yield ─────────────────────────────────────────────────────────────────────

fn lower_yield_stmt<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    // yield-outside-switch (J19005) and missing-value (J01064) are caught by the
    // parser/syntax analysis; the parser always inserts an ERROR node for a missing
    // value, so `node.children().next()` is never absent here.
    let value = node
        .children()
        .next()
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.absent_expr(node));
    ctx.alloc_expr_with_ptr(Expr::Yield { value }, node)
}
