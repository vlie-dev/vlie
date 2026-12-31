// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin bodies that belong to a class or a property rather than to a
//! function: a class's initialization, a property's value and accessors, an
//! enum entry's creation, and the constructor a secondary one delegates to.

use smol_str::SmolStr;
use vlie_common::SyntaxKind;
use vlie_def::TypeRef;
use vlie_parser::SyntaxNode;

use super::{
    LoweringCtx, child_node, delegate_expr_node, expr, kind, lower_function_body, lower_kt_block,
    lower_kt_block_contents, lower_kt_property_decl, lower_param, lower_params, node_ident_range,
    node_ident_text, property_initializer_node, ptr_of,
};
use crate::lower::annotations;
use crate::lower::class_init::class_init_parts;
use crate::{Binding, Expr, ExprId, LocalClassInfo, Pat, PatId, Stmt, StmtId};

/// The parameters of the primary constructor of the class `class_node`,
/// lowered as the parameters of the body under lowering. Empty for a class
/// that has none.
pub(crate) fn lower_primary_constructor_params<'db>(
    ctx: &mut LoweringCtx<'db>,
    class_node: &SyntaxNode,
) -> Box<[PatId<'db>]> {
    child_node(class_node, SyntaxKind::KT_PRIMARY_CONSTRUCTOR)
        .as_ref()
        .and_then(|constructor| child_node(constructor, SyntaxKind::KT_CLASS_PARAM_LIST))
        .into_iter()
        .flat_map(|list| list.children())
        .filter(|c| c.kind() == SyntaxKind::KT_CLASS_PARAM)
        .map(|param| {
            let pat = lower_param(ctx, &param);
            let declares_property = param
                .children_with_tokens()
                .any(|child| matches!(child.kind(), SyntaxKind::KT_VAL_KW | SyntaxKind::KT_VAR_KW));
            if declares_property && let Pat::Bind { binding, .. } = ctx.pats[pat] {
                ctx.constructor_properties.push(binding);
            }
            pat
        })
        .collect()
}

/// Lower what creating an instance of the class or object `class_node` runs
/// after its primary constructor's parameters are bound, in the order it
/// runs: the superclass constructor, the interface delegates, then the
/// property initializers and `init` blocks of its body.
///
/// `None` when nothing runs.
pub(crate) fn lower_class_init<'db>(
    ctx: &mut LoweringCtx<'db>,
    class_node: &SyntaxNode,
) -> Option<ExprId<'db>> {
    let parts = class_init_parts(class_node);
    if parts.is_empty() {
        return None;
    }
    ctx.initialized_class = node_ident_text(class_node);
    let mut stmts: Vec<StmtId<'db>> = Vec::new();
    for part in &parts {
        match part.kind() {
            SyntaxKind::KT_DELEGATION_SPECIFIER => {
                stmts.extend(lower_supertype_initializer(ctx, part));
            }
            // A property is a member, which name lookup finds in the class,
            // so no scope publishes the binding it is given here:
            // `Body::property_named` does, for the analysis of what the
            // initialization assigns.
            SyntaxKind::KT_PROPERTY_DECL => {
                ctx.declares_members = true;
                let binding = lower_kt_property_decl(ctx, part, &mut stmts);
                ctx.properties.push(binding);
            }
            SyntaxKind::KT_INIT_BLOCK => {
                if let Some(block) = child_node(part, SyntaxKind::KT_BLOCK) {
                    let run = lower_kt_block(ctx, &block);
                    stmts.push(ctx.alloc_stmt_with_ptr(Stmt::Expr(run), part));
                }
            }
            // A parameter's default value is lowered with the parameter.
            _ => {}
        }
    }
    Some(ctx.alloc_expr_with_ptr(
        Expr::Block {
            stmts: stmts.into_boxed_slice(),
            tail: None,
            label: None,
        },
        class_node,
    ))
}

/// Lower what the supertype `specifier` runs: the call of its constructor,
/// or the storing of the object it delegates to. As in `kotlinc`, that object
/// is the value of an unnamed field of the interface's type, which the
/// expression is inferred for and checked against.
fn lower_supertype_initializer<'db>(
    ctx: &mut LoweringCtx<'db>,
    specifier: &SyntaxNode,
) -> Option<StmtId<'db>> {
    let supertype = specifier
        .children()
        .find(|c| kind::is_kt_type(c.kind()))
        .map(|supertype| kind::kt_type_ref(&supertype));
    let Some(args) = child_node(specifier, SyntaxKind::KT_VALUE_ARG_LIST) else {
        let has_by = specifier.children_with_tokens().any(|c| {
            matches!(
                c,
                rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::IDENT && t.text() == "by"
            )
        });
        if !has_by {
            return None;
        }
        let delegate = specifier
            .children_with_tokens()
            .skip_while(|c| {
                !matches!(
                    c,
                    rowan::NodeOrToken::Token(t)
                        if t.kind() == SyntaxKind::IDENT && t.text() == "by"
                )
            })
            .find_map(|c| c.into_node());
        let initializer = Some(match delegate {
            Some(delegate) => expr::lower_expr(ctx, &delegate),
            None => ctx.absent_expr(specifier),
        });
        let pat = ctx.alloc_pat(Pat::Wild, None);
        let store = Stmt::Let {
            pat,
            type_ref: supertype,
            initializer,
            delegate: None,
            is_mutable: false,
        };
        return Some(ctx.alloc_stmt_with_ptr(store, specifier));
    };
    let call = constructor_delegation(ctx, &supertype?, Some(&args), specifier);
    expr::record_supertype_name(ctx, call, specifier);
    Some(ctx.alloc_stmt_with_ptr(Stmt::Expr(call), specifier))
}

/// Whether creating an instance has to give the member property `decl` a
/// value: it has an initializer or a delegate, or a backing field that
/// nothing but an `init` block can fill. An abstract or `lateinit` property
/// has none to fill, and neither does one whose accessors compute its value.
pub(crate) fn initialized_by_class(decl: &SyntaxNode) -> bool {
    if child_node(decl, SyntaxKind::KT_DESTRUCTURING_DECL).is_some() {
        return false;
    }
    if property_initializer_node(decl).is_some()
        || child_node(decl, SyntaxKind::KT_PROPERTY_DELEGATE).is_some()
    {
        return true;
    }
    let deferred = child_node(decl, SyntaxKind::KT_MODIFIER_LIST).is_some_and(|modifiers| {
        modifiers
            .children_with_tokens()
            .filter_map(|c| c.into_token())
            .any(|t| {
                matches!(
                    t.text(),
                    "abstract" | "lateinit" | "expect" | "external" | "const"
                )
            })
    });
    if deferred || child_node(decl, SyntaxKind::KT_RECEIVER_TYPE).is_some() {
        return false;
    }
    has_backing_field(decl)
}

/// Whether the property `decl` has a backing field: an accessor of it is the
/// default one or reads `field`.
fn has_backing_field(decl: &SyntaxNode) -> bool {
    let is_var = decl
        .children_with_tokens()
        .any(|c| c.kind() == SyntaxKind::KT_VAR_KW);
    let stores = |accessor| match child_node(decl, accessor) {
        None => true,
        Some(accessor) => !has_accessor_body(&accessor) || names_field(&accessor),
    };
    stores(SyntaxKind::KT_GETTER) || (is_var && stores(SyntaxKind::KT_SETTER))
}

/// Whether `accessor` writes an implementation, `get() = 1` or `get() { }`.
pub(crate) fn has_accessor_body(accessor: &SyntaxNode) -> bool {
    child_node(accessor, SyntaxKind::KT_BLOCK).is_some()
        || accessor
            .children_with_tokens()
            .any(|c| c.kind() == SyntaxKind::EQ)
}

fn names_field(accessor: &SyntaxNode) -> bool {
    accessor.descendants().any(|n| {
        n.kind() == SyntaxKind::KT_NAME_EXPR && node_ident_text(&n).as_deref() == Some("field")
    })
}

/// Lower what gives the property `decl` its value: its initializer, or for a
/// delegated one `{ val name by delegate; name }`, whose value is what the
/// delegate's `getValue` returns.
pub(crate) fn lower_property_value<'db>(
    ctx: &mut LoweringCtx<'db>,
    decl: &SyntaxNode,
) -> Option<ExprId<'db>> {
    if let Some(initializer) = property_initializer_node(decl) {
        ctx.source_map.implicit_property_name = implicit_property_name(decl);
        return Some(expr::lower_expr(ctx, &initializer));
    }
    let delegate = child_node(decl, SyntaxKind::KT_PROPERTY_DELEGATE)?;
    delegate_expr_node(&delegate)?;
    ctx.source_map.implicit_property_name = implicit_property_name(decl);
    let mut stmts = Vec::new();
    ctx.declares_members = true;
    let binding = lower_kt_property_decl(ctx, decl, &mut stmts);
    ctx.properties.push(binding);
    let value = ctx.alloc_expr(Expr::LocalRef(binding), None);
    Some(ctx.alloc_expr_with_ptr(
        Expr::Block {
            stmts: stmts.into_boxed_slice(),
            tail: Some(value),
            label: None,
        },
        &delegate,
    ))
}

/// Lower the accessor `accessor` of the property `decl`, a `KT_GETTER` or a
/// `KT_SETTER`: its parameters, with `field` in scope when the property has
/// a backing field, and its body.
pub(crate) fn lower_accessor<'db>(
    ctx: &mut LoweringCtx<'db>,
    decl: &SyntaxNode,
    accessor: &SyntaxNode,
) -> (Box<[PatId<'db>]>, Option<ExprId<'db>>) {
    if child_node(decl, SyntaxKind::KT_RECEIVER_TYPE).is_none() && names_field(accessor) {
        ctx.backing_field = Some(
            ctx.alloc_binding(
                Binding {
                    name: SmolStr::new_inline("field"),
                    is_mutable: decl
                        .children_with_tokens()
                        .any(|c| c.kind() == SyntaxKind::KT_VAR_KW),
                    annotations: Box::new([]),
                },
                None,
                None,
            ),
        );
    }
    let params = lower_params(ctx, accessor);
    let has_expression_body = accessor
        .children_with_tokens()
        .any(|c| c.kind() == SyntaxKind::EQ);
    let body = lower_function_body(ctx, accessor, has_expression_body);
    if has_expression_body
        && accessor.kind() == SyntaxKind::KT_GETTER
        && kind::kt_type_after_colon(accessor).is_none()
        && property_initializer_node(decl).is_none()
        && child_node(decl, SyntaxKind::KT_PROPERTY_DELEGATE).is_none()
    {
        ctx.source_map.implicit_property_name = implicit_property_name(decl);
    }
    (params, body)
}

/// The name whose type is supplied by the value or getter rather than written
/// on the property.
fn implicit_property_name(decl: &SyntaxNode) -> Option<rowan::TextRange> {
    if kind::kt_type_after_colon(decl).is_some()
        || child_node(decl, SyntaxKind::KT_BACKING_FIELD).is_some()
    {
        return None;
    }
    node_ident_range(decl)
}

/// Lower the creation of the enum entry `entry` of the enum `enum_name`: the
/// call of the enum's constructor, or for an entry with a body the anonymous
/// class it is an instance of.
pub(crate) fn lower_enum_entry<'db>(
    ctx: &mut LoweringCtx<'db>,
    entry: &SyntaxNode,
    enum_name: &str,
) -> ExprId<'db> {
    let args = child_node(entry, SyntaxKind::KT_VALUE_ARG_LIST);
    let class = class_named(enum_name);
    if let Some(class_body) = child_node(entry, SyntaxKind::KT_CLASS_BODY) {
        return expr::lower_anonymous_class(
            ctx,
            entry,
            Some(&class_body),
            class,
            Box::new([]),
            args.as_ref(),
        );
    }
    constructor_delegation(ctx, &class, args.as_ref(), args.as_ref().unwrap_or(entry))
}

/// Lower the body of the secondary constructor `constructor` of a class
/// named `class_name` with the superclass `superclass`: the call of the
/// constructor it delegates to, then its block.
pub(crate) fn lower_secondary_constructor<'db>(
    ctx: &mut LoweringCtx<'db>,
    constructor: &SyntaxNode,
    class_name: Option<&str>,
    superclass: Option<&TypeRef>,
) -> Option<ExprId<'db>> {
    let delegation =
        child_node(constructor, SyntaxKind::KT_CONSTRUCTOR_DELEGATION_CALL).and_then(|call| {
            let args = child_node(&call, SyntaxKind::KT_VALUE_ARG_LIST)?;
            let to_this = call
                .children_with_tokens()
                .any(|c| c.kind() == SyntaxKind::KT_THIS_KW);
            let own = class_name.map(class_named);
            let target = if to_this { own.as_ref() } else { superclass };
            let run = constructor_delegation(ctx, target?, Some(&args), &call);
            Some(ctx.alloc_stmt_with_ptr(Stmt::Expr(run), &call))
        });
    let block = child_node(constructor, SyntaxKind::KT_BLOCK);
    if delegation.is_none() && block.is_none() {
        return None;
    }
    let mut stmts: Vec<StmtId<'db>> = delegation.into_iter().collect();
    let mut tail = None;
    if let Some(block) = &block {
        let (rest, last) = lower_kt_block_contents(ctx, block);
        stmts.extend(rest);
        tail = last;
    }
    Some(ctx.alloc_expr_with_ptr(
        Expr::Block {
            stmts: stmts.into_boxed_slice(),
            tail,
            label: None,
        },
        block.as_ref().unwrap_or(constructor),
    ))
}

/// The type a class named `name` has where it is in scope.
fn class_named(name: &str) -> TypeRef {
    TypeRef::Named {
        qualifier: Box::new([]),
        name: vlie_def::Name::new(name),
        type_args: Box::new([]),
        qualifier_args: Box::new([]),
        nullable: vlie_types::Nullability::NotNull,
    }
}

/// The call of a constructor of `class` with `args` that initializes the
/// instance under construction, written at `site`.
fn constructor_delegation<'db>(
    ctx: &mut LoweringCtx<'db>,
    class: &TypeRef,
    args: Option<&SyntaxNode>,
    site: &SyntaxNode,
) -> ExprId<'db> {
    let (method_name, type_args) = match class {
        TypeRef::Named {
            name, type_args, ..
        } => (SmolStr::new(name.as_str()), type_args.clone()),
        _ => (SmolStr::new_inline(crate::MISSING_NAME), Box::default()),
    };
    let (args, arg_names) = expr::lower_value_args(ctx, args);
    let call = ctx.alloc_expr_with_ptr(
        Expr::Call {
            receiver: None,
            method_name,
            args: args.into_boxed_slice(),
            arg_names: arg_names.into_boxed_slice(),
            type_args,
            outer: None,
        },
        site,
    );
    ctx.constructor_delegations.push((call, class.clone()));
    call
}

/// The methods and other bodies `class_body`, the body of the Kotlin class
/// `class_node` declared inside a body, declares.
pub(super) fn inner_bodies(
    class_node: &SyntaxNode,
    class_body: Option<&SyntaxNode>,
) -> (Box<[crate::AnonMethodInfo]>, crate::InnerBodies) {
    let members = || class_body.into_iter().flat_map(|body| body.children());
    let methods = members()
        .filter(|c| {
            matches!(
                c.kind(),
                SyntaxKind::KT_FUN_DECL | SyntaxKind::KT_SECONDARY_CONSTRUCTOR
            )
        })
        .map(|f| crate::AnonMethodInfo {
            name: match f.kind() {
                SyntaxKind::KT_SECONDARY_CONSTRUCTOR => {
                    SmolStr::new_static(vlie_def::CONSTRUCTOR_NAME)
                }
                _ => node_ident_text(&f).unwrap_or_else(|| SmolStr::new_inline("_")),
            },
            cst_ptr: ptr_of(&f),
            // A `= expr` body has an EQ token as a direct child of the function.
            has_expression_body: f.children_with_tokens().any(|c| c.kind() == SyntaxKind::EQ),
        })
        .collect();
    let implemented = |decl: &SyntaxNode, kind| {
        child_node(decl, kind)
            .filter(has_accessor_body)
            .map(|accessor| accessor.text_range())
    };
    let properties = members()
        .filter(|c| c.kind() == SyntaxKind::KT_PROPERTY_DECL)
        .map(|decl| crate::InnerPropertyInfo {
            name: node_ident_text(&decl).unwrap_or_else(|| SmolStr::new_inline("_")),
            cst_ptr: ptr_of(&decl),
            implicit_value: implicit_property_name(&decl).is_some()
                && (property_initializer_node(&decl).is_some()
                    || child_node(&decl, SyntaxKind::KT_PROPERTY_DELEGATE).is_some()),
            getter: implemented(&decl, SyntaxKind::KT_GETTER),
            setter: implemented(&decl, SyntaxKind::KT_SETTER),
        })
        .collect();
    let bodies = crate::InnerBodies {
        properties,
        class_init: class_init_parts(class_node)
            .iter()
            .map(SyntaxNode::text_range)
            .collect(),
        annotations: annotations::on_inner_class_parts(class_node)
            .iter()
            .map(SyntaxNode::text_range)
            .collect(),
        ..Default::default()
    };
    (methods, bodies)
}

/// Record the class or object `node` declares in the scope being lowered, and
/// iteratively every type it declares as a member, each of which is a class of
/// its own with `parent` as the one around it ([`LocalClassInfo::parent_local_index`]).
/// `anonymous` is the anonymous class whose body declares it.
pub(super) fn register_local_class(
    ctx: &mut LoweringCtx<'_>,
    node: &SyntaxNode,
    parent: Option<u32>,
    anonymous: Option<u32>,
) -> Vec<(Option<SyntaxNode>, SyntaxNode)> {
    let mut ann_args = Vec::new();
    let mut stack = vec![(node.clone(), parent, anonymous)];
    while let Some((node, parent, anonymous)) = stack.pop() {
        ann_args.extend(annotations::kotlin_args_on(&node));
        let file = ctx.func.file(ctx.db);
        let Some(item) = vlie_def::class_item_from_node(file, &node, vlie_common::Language::Kotlin)
        else {
            continue;
        };
        let class_body = child_node(&node, SyntaxKind::KT_CLASS_BODY);
        let (methods, bodies) = inner_bodies(&node, class_body.as_ref());
        let index = ctx.alloc_local_class(LocalClassInfo {
            name: item.name.map_or_else(
                || SmolStr::new_inline("_"),
                |name| SmolStr::new(name.as_str()),
            ),
            declaration_site: ptr_of(&node),
            methods,
            bodies,
            parent_local_index: parent,
            parent_anonymous_index: anonymous,
            type_params: item.type_params,
            superclass: item.superclass,
            interfaces: item.interfaces,
            kind: item.kind,
        });
        if let Some(class_body) = &class_body {
            let start = stack.len();
            for member in class_body.children().filter(|c| {
                matches!(
                    c.kind(),
                    SyntaxKind::KT_CLASS_DECL | SyntaxKind::KT_OBJECT_DECL
                )
            }) {
                stack.push((member, Some(index), None));
            }
            stack[start..].reverse();
        }
    }
    ann_args
}

/// Record each type `class_body` declares as a member of the local class
/// `parent` or the anonymous class `anonymous`, returning all collected
/// annotation arguments for the active lowering driver to lower.
pub(super) fn register_member_types(
    ctx: &mut LoweringCtx<'_>,
    class_body: &SyntaxNode,
    parent: Option<u32>,
    anonymous: Option<u32>,
) -> Vec<(Option<SyntaxNode>, SyntaxNode)> {
    let mut ann_args = Vec::new();
    for member in class_body.children().filter(|c| {
        matches!(
            c.kind(),
            SyntaxKind::KT_CLASS_DECL | SyntaxKind::KT_OBJECT_DECL
        )
    }) {
        ann_args.extend(register_local_class(ctx, &member, parent, anonymous));
    }
    ann_args
}
