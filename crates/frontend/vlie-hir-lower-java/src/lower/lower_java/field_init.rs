// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The flow body of a Java class's field initialization (JLS 8.3.1.2, 16.9).
//!
//! A blank `final` field must be definitely assigned once its class or its
//! instance is initialized, and assigned only where it is definitely
//! unassigned. Its initialization runs across several declarations: a
//! constructor's body, with the field initializers and initializer blocks in
//! source order run at its superclass constructor invocation. This module
//! lowers that sequence as one body in which
//! each blank `final` field is a local declared without a value, so the
//! ordinary definite-assignment engine decides every rule.

use rowan::TextRange;
use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use vlie_parse_queries::AstNode;
use vlie_parse_queries::ast::java::{Block, ParamList, RecordDecl};

use super::{
    LoweringCtx, child_node, declarator_initializer, lower_block, lower_block_inserting,
    lower_expr, lower_param, node_ident_range, node_ident_text, ptr_of,
};
use crate::scopes::ScopeKind;
use crate::{Binding, BindingId, Expr, ExprId, Pat, Stmt, StmtId};

/// What a field-initialization body models.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum FieldInit {
    /// The static field initializers and static initializer blocks.
    Static,
    /// The instance initializers run by a class with no declared constructor.
    DefaultConstructor,
    /// The instance initializers and the body of the constructor with this
    /// member index.
    Constructor(u32),
    /// The instance initializers and the field assignments of the
    /// constructor a plugin added at this member index of the class's
    /// declarations (ADR-0694).
    PluginConstructor(u32),
}

/// A constructor a plugin added, as its field initialization reads it: the
/// fields it assigns, and the node its assignments are reported at.
pub(crate) struct PluginConstructorBody<'a> {
    pub(crate) assigns: &'a [SmolStr],
    pub(crate) site: SyntaxNode,
}

/// The lowered parts of a field-initialization body.
pub(crate) struct LoweredFieldInit<'db> {
    pub(crate) body: Option<ExprId<'db>>,
    pub(crate) fields: Vec<(BindingId<'db>, TextRange)>,
    pub(crate) delegates: bool,
    /// Whether the constructor is a record's compact one, which assigns each
    /// component's field its body leaves unassigned.
    pub(crate) compact: bool,
    pub(crate) end: Option<TextRange>,
    /// The constructor's early construction context (JLS 8.8.7.1): its body
    /// from the opening brace to the end of its explicit invocation.
    pub(crate) early: Option<TextRange>,
    /// The ranges of the initializer blocks the body runs, whose own
    /// reachability is checked here (JLS 14.22): no other body holds them.
    pub(crate) initializers: Vec<TextRange>,
}

fn has_modifier(node: &SyntaxNode, kw: SyntaxKind) -> bool {
    child_node(node, SyntaxKind::MODIFIER_LIST).is_some_and(|ml| {
        ml.children_with_tokens()
            .filter_map(|c| c.into_token())
            .any(|t| t.kind() == kw)
    })
}

fn has_token(node: &SyntaxNode, kw: SyntaxKind) -> bool {
    node.children_with_tokens()
        .filter_map(|c| c.into_token())
        .any(|t| t.kind() == kw)
}

/// The field declarations of `class_body` whose `static` modifier matches.
fn fields_of(class_body: &SyntaxNode, is_static: bool) -> impl Iterator<Item = SyntaxNode> + '_ {
    class_body.children().filter(move |c| {
        c.kind() == SyntaxKind::FIELD_DECL && has_modifier(c, SyntaxKind::STATIC_KW) == is_static
    })
}

/// What a class's plugins change about its field initialization, by field
/// name: the fields a plugin makes final (`@Value`, `@FieldDefaults`), and
/// the fields whose written initializer a plugin moves out of construction
/// (`@Getter(lazy = true)`), which construction then doesn't run.
pub(crate) struct FieldInitOverrides<'a> {
    pub(crate) made_final: &'a FxHashSet<SmolStr>,
    pub(crate) skipped_initializers: &'a FxHashSet<SmolStr>,
}

/// Declares the blank `final` field `name` of the declarator or record
/// component `decl` as a local without a value.
fn declare_field<'db>(
    ctx: &mut LoweringCtx<'db>,
    decl: &SyntaxNode,
    name: SmolStr,
    stmts: &mut Vec<StmtId<'db>>,
) -> (BindingId<'db>, TextRange) {
    let name_range = node_ident_range(decl);
    let binding = ctx.alloc_binding(
        Binding {
            name: name.clone(),
            is_mutable: false,
            annotations: Box::new([]),
        },
        Some(ptr_of(decl)),
        name_range,
    );
    let pat = ctx.alloc_pat_with_ptr(
        Pat::Bind {
            binding,
            subpat: None,
        },
        decl,
    );
    stmts.push(ctx.alloc_stmt_with_ptr(
        Stmt::Let {
            pat,
            type_ref: None,
            initializer: None,
            delegate: None,
            is_mutable: false,
        },
        decl,
    ));
    ctx.this_fields.insert(name, binding);
    (binding, name_range.unwrap_or_else(|| decl.text_range()))
}

/// Lower the initialization `kind` of the class whose body is `class_body`,
/// `ctor` being the constructor's declaration for [`FieldInit::Constructor`]
/// and `plugin` the added constructor for [`FieldInit::PluginConstructor`].
///
/// Each blank `final` field is declared first, without a value, in the
/// outermost scope: a field is in scope in the whole class, and an
/// initializer may assign a field declared after it. The constructor's
/// parameters follow in a scope of their own, so a parameter shadows a field
/// as it does in Java, then its body.
///
/// The initializers run where the constructor's superclass constructor
/// returns (JLS 12.5): at its explicit `super(...)`, after any prologue of
/// statements before it, and otherwise before the body. A constructor that
/// invokes `this(...)` runs no initializers of its own; the constructor it
/// calls assigns every field, which the body records as one assignment of
/// each at that invocation (JLS 16.9), so a prologue that assigns a field
/// assigns it twice. The initializers are lowered in the fields' scope
/// wherever they run, because a constructor's parameters and locals never
/// shadow a name an initializer uses.
///
/// A field is blank `final` when the source writes `final`, or when its name
/// is in `overrides.made_final`, the fields a plugin makes final
/// (ADR-0694). A field in `overrides.skipped_initializers` runs no
/// initializer here.
///
/// A constructor a plugin added has no body: after the initializers, it
/// assigns each field it names once, each assignment reported at its site,
/// and its end is that site, where javac reports for the constructor a
/// processor writes.
pub(crate) fn lower_field_init<'db>(
    ctx: &mut LoweringCtx<'db>,
    class_body: &SyntaxNode,
    kind: FieldInit,
    ctor: Option<&SyntaxNode>,
    plugin: Option<&PluginConstructorBody<'_>>,
    overrides: &FieldInitOverrides<'_>,
) -> LoweredFieldInit<'db> {
    let is_static = kind == FieldInit::Static;
    let ctor_block = ctor.and_then(|c| child_node(c, SyntaxKind::BLOCK));
    let invocation = ctor_block
        .clone()
        .and_then(Block::cast)
        .and_then(|b| b.explicit_constructor_invocation());
    let invocation_call = invocation.as_ref().and_then(|s| s.constructor_invocation());
    let delegates = invocation_call
        .as_ref()
        .and_then(|call| call.constructor_invocation_keyword())
        .is_some_and(|keyword| keyword.kind() == SyntaxKind::THIS_KW);
    let early = ctor_block
        .as_ref()
        .zip(invocation.as_ref())
        .map(|(block, stmt)| {
            TextRange::new(block.text_range().start(), stmt.syntax().text_range().end())
        });

    // A record's fields are its components', blank and `final` (JLS 8.10.3).
    // Only a constructor the source declares can leave one unassigned.
    let components: Vec<SyntaxNode> = class_body
        .parent()
        .filter(|_| ctor.is_some())
        .and_then(RecordDecl::cast)
        .map(|record| record.components().collect())
        .unwrap_or_default();
    let ctor_params = ctor
        .and_then(|c| child_node(c, SyntaxKind::PARAM_LIST))
        .and_then(ParamList::cast);
    let compact = ctor_params.is_none() && !components.is_empty();

    ctx.push_scope(ScopeKind::Block);
    let mut stmts: Vec<StmtId<'db>> = Vec::new();
    let mut fields: Vec<(BindingId<'db>, TextRange)> = Vec::new();

    for component in &components {
        if let Some(name) = node_ident_text(component) {
            fields.push(declare_field(ctx, component, name, &mut stmts));
        }
    }
    for field in fields_of(class_body, is_static) {
        let written_final = has_modifier(&field, SyntaxKind::FINAL_KW);
        for decl in field
            .children()
            .filter(|c| c.kind() == SyntaxKind::DECLARATOR)
        {
            if declarator_initializer(&decl).is_some() {
                continue;
            }
            let Some(name) = node_ident_text(&decl) else {
                continue;
            };
            if !written_final && !overrides.made_final.contains(&name) {
                continue;
            }
            fields.push(declare_field(ctx, &decl, name, &mut stmts));
        }
    }

    // The initializer blocks of this kind, which a constructor that calls
    // `this(...)` doesn't run.
    let initializers: Vec<TextRange> = if delegates {
        Vec::new()
    } else {
        class_body
            .children()
            .filter(|m| {
                m.kind() == SyntaxKind::INITIALIZER_BLOCK
                    && has_token(m, SyntaxKind::STATIC_KW) == is_static
            })
            .map(|m| m.text_range())
            .collect()
    };
    if fields.is_empty() && initializers.is_empty() {
        ctx.pop_scope();
        return LoweredFieldInit {
            body: None,
            fields,
            delegates,
            compact,
            end: None,
            early,
            initializers,
        };
    }

    // What the explicit or implicit constructor invocation does to the
    // fields: the delegated constructor's assignments, or the initializers.
    let mut effect: Vec<StmtId<'db>> = Vec::new();
    if let (true, Some(call)) = (delegates, invocation_call.as_ref()) {
        for &(binding, _) in &fields {
            let target = ctx.alloc_expr(Expr::LocalRef(binding), None);
            let value = ctx.absent_expr(call.syntax());
            // javac reports a field the prologue already assigned at the
            // invocation.
            let assign = ctx.alloc_expr_reported_at(Expr::Assign { target, value }, call.syntax());
            effect.push(ctx.alloc_stmt(Stmt::Expr(assign), None));
        }
    } else {
        for member in class_body.children() {
            match member.kind() {
                SyntaxKind::FIELD_DECL
                    if has_modifier(&member, SyntaxKind::STATIC_KW) == is_static =>
                {
                    for decl in member
                        .children()
                        .filter(|c| c.kind() == SyntaxKind::DECLARATOR)
                    {
                        if let Some(init) = declarator_initializer(&decl) {
                            if node_ident_text(&decl)
                                .is_some_and(|n| overrides.skipped_initializers.contains(&n))
                            {
                                continue;
                            }
                            let e = lower_expr(ctx, &init);
                            effect.push(ctx.alloc_stmt(Stmt::Expr(e), None));
                        }
                    }
                }
                SyntaxKind::INITIALIZER_BLOCK
                    if has_token(&member, SyntaxKind::STATIC_KW) == is_static =>
                {
                    if let Some(block) = child_node(&member, SyntaxKind::BLOCK) {
                        let e = lower_block(ctx, &block);
                        effect.push(ctx.alloc_stmt(Stmt::Expr(e), None));
                    }
                }
                _ => {}
            }
        }
    }

    // After an explicit invocation the effect runs at that statement, and
    // before the body otherwise.
    let mut at_invocation = None;
    if let Some(stmt) = invocation.as_ref() {
        let block = ctx.alloc_expr(
            Expr::Block {
                stmts: effect.into_boxed_slice(),
                tail: None,
                label: None,
            },
            None,
        );
        at_invocation = Some((
            stmt.syntax().clone(),
            ctx.alloc_stmt(Stmt::Expr(block), None),
        ));
    } else {
        stmts.extend(effect);
    }

    let mut end = None;
    if let Some(plugin) = plugin {
        for name in plugin.assigns {
            let Some(&binding) = ctx.this_fields.get(name) else {
                continue;
            };
            let target = ctx.alloc_expr(Expr::LocalRef(binding), None);
            let value = ctx.absent_expr(&plugin.site);
            let assign = ctx.alloc_expr_reported_at(Expr::Assign { target, value }, &plugin.site);
            stmts.push(ctx.alloc_stmt(Stmt::Expr(assign), None));
        }
        end = Some(plugin.site.text_range());
    }
    if let Some(block) = ctor_block.as_ref() {
        ctx.push_scope(ScopeKind::Block);
        let mut inner: Vec<StmtId<'db>> = Vec::new();
        // A compact constructor's parameters are the record's components
        // (JLS 8.10.4.2).
        let params = match ctor_params {
            Some(params) => params
                .params()
                .map(|p| p.syntax().clone())
                .filter(|p| !vlie_item_tree::decl_syntax::is_receiver_parameter(p))
                .collect(),
            None => components,
        };
        for param in &params {
            let pat = lower_param(ctx, param);
            let value = ctx.absent_expr(param);
            inner.push(ctx.alloc_stmt(
                Stmt::Let {
                    pat,
                    type_ref: None,
                    initializer: Some(value),
                    delegate: None,
                    is_mutable: true,
                },
                None,
            ));
        }
        let body = lower_block_inserting(ctx, block, at_invocation.as_ref());
        inner.push(ctx.alloc_stmt(Stmt::Expr(body), None));
        let params_block = ctx.alloc_expr(
            Expr::Block {
                stmts: inner.into_boxed_slice(),
                tail: None,
                label: None,
            },
            None,
        );
        ctx.pop_scope();
        stmts.push(ctx.alloc_stmt(Stmt::Expr(params_block), None));
        end = block
            .children_with_tokens()
            .filter_map(|e| e.into_token())
            .filter(|t| t.kind() == SyntaxKind::R_BRACE)
            .last()
            .map(|t| t.text_range())
            .or_else(|| {
                let r = block.text_range();
                let start = r
                    .end()
                    .checked_sub(rowan::TextSize::from(1))
                    .map_or(r.start(), |s| s.max(r.start()));
                Some(TextRange::new(start, r.end()))
            });
    }

    let body = ctx.alloc_expr(
        Expr::Block {
            stmts: stmts.into_boxed_slice(),
            tail: None,
            label: None,
        },
        None,
    );
    ctx.pop_scope();
    LoweredFieldInit {
        body: Some(body),
        fields,
        delegates,
        compact,
        end,
        early,
        initializers,
    }
}

#[cfg(test)]
mod tests {
    use rowan::{GreenNodeBuilder, TextRange, TextSize};
    use rustc_hash::FxHashSet;
    use vlie_parse_queries::SyntaxNode;
    use vlie_syntax_kind::SyntaxKind;

    use super::{FieldInit, FieldInitOverrides, lower_field_init};
    use crate::lower::test_support::{raw, with_ctx};

    #[test]
    fn empty_constructor_block_at_offset_zero_does_not_underflow() {
        let mut builder = GreenNodeBuilder::new();
        builder.start_node(raw(SyntaxKind::CLASS_BODY));
        builder.start_node(raw(SyntaxKind::CONSTRUCTOR_DECL));
        builder.start_node(raw(SyntaxKind::BLOCK));
        builder.finish_node();
        builder.finish_node();
        builder.start_node(raw(SyntaxKind::FIELD_DECL));
        builder.start_node(raw(SyntaxKind::MODIFIER_LIST));
        builder.token(raw(SyntaxKind::FINAL_KW), "final");
        builder.finish_node();
        builder.start_node(raw(SyntaxKind::PRIMITIVE_TYPE));
        builder.token(raw(SyntaxKind::INT_KW), "int");
        builder.finish_node();
        builder.start_node(raw(SyntaxKind::DECLARATOR));
        builder.start_node(raw(SyntaxKind::NAME));
        builder.token(raw(SyntaxKind::IDENT), "x");
        builder.finish_node();
        builder.finish_node();
        builder.finish_node();
        builder.finish_node();

        let class_body = SyntaxNode::new_root(builder.finish());
        let ctor = class_body
            .children()
            .find(|c| c.kind() == SyntaxKind::CONSTRUCTOR_DECL)
            .expect("constructor node");
        let empty_set = FxHashSet::default();
        let overrides = FieldInitOverrides {
            made_final: &empty_set,
            skipped_initializers: &empty_set,
        };
        with_ctx(|ctx| {
            let lowered = lower_field_init(
                ctx,
                &class_body,
                FieldInit::Constructor(0),
                Some(&ctor),
                None,
                &overrides,
            );
            assert!(lowered.body.is_some());
            assert_eq!(lowered.end, Some(TextRange::empty(TextSize::from(0))));
        });
    }
}
