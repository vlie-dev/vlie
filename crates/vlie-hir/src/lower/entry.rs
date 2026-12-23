// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use la_arena::Arena;
use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_common::{Language, SyntaxKind};
use vlie_def::queries::item_tree;
use vlie_def::{FileAstId, Item, MemberItem};
use vlie_parser::SyntaxNode;
use vlie_parser::queries::full_cst;

use crate::scopes::BodyScopes;
use crate::source_map::CstPtr;
use crate::{Body, BodySites, BodySourceMap, BodyWithSourceMap, FunctionLoc, PatId};

use super::ctx::LoweringCtx;
use super::lower_kotlin::declaration_values::DeclarationValues;
use super::{lower_java, lower_kotlin};
use vlie_def::declaration_node as find_cst_node_by_ast_id;

/// Called from the `function_body` Salsa tracked query in `lib.rs`.
pub fn lower_function_body<'db>(
    db: &'db dyn vlie_salsa::Db,
    func: FunctionLoc<'db>,
) -> Arc<BodyWithSourceMap<'db>> {
    lower_impl(db, func).unwrap_or_else(empty_body_with_source_map)
}

/// The syntax sites inference reads of `lowered`, the body `func` lowers
/// to, read from its file's tree once more (ADR-0862).
///
/// The sites are keyed by the ids of `lowered` itself, so they agree with
/// the body whichever query lowered it, and lowering is deterministic, so a
/// body lowered again after an eviction allocates the same ids.
pub(crate) fn record_sites<'db>(
    db: &'db dyn vlie_salsa::Db,
    func: FunctionLoc<'db>,
    lowered: &BodyWithSourceMap<'db>,
) -> BodySites<'db> {
    let mut sites = BodySites::default();
    // A body with no expression and no pattern, such as an abstract
    // method's, has no site to read, so it needs no tree.
    if lowered.body.exprs.is_empty() && lowered.body.pats.is_empty() {
        return sites;
    }
    let Some(source_file) = db.lookup_file(func.file(db)) else {
        return sites;
    };
    let root = full_cst(db, source_file).cst();
    match source_file.language(db) {
        Language::Java => {
            sites.java = lower_java::sites::record(&lowered.body, &lowered.source_map, &root);
        }
        Language::Kotlin | Language::KotlinScript => {
            sites.kotlin = lower_kotlin::sites::record(&lowered.body, &lowered.source_map, &root);
        }
        _ => {}
    }
    sites
}

fn lower_impl<'db>(
    db: &'db dyn vlie_salsa::Db,
    func: FunctionLoc<'db>,
) -> Option<Arc<BodyWithSourceMap<'db>>> {
    // A member of an anonymous or local class is lowered from its own node.
    if let Some(step) = func.inner_step(db) {
        return lower_inner_member(db, func, step);
    }
    if let Some(annotated) = func.annotated(db) {
        return lower_annotation_body(db, func, annotated);
    }

    let file_id = func.file(db);
    let source_file = db.lookup_file(file_id)?;
    let language = source_file.language(db);

    let cst_root = full_cst(db, source_file).cst();
    let tree = item_tree(db, source_file).clone();

    let item_loc = func.item_loc(db)?;
    let top_item = tree.items.get(item_loc.top_level as usize)?;

    let member_idx = match func.owner(db) {
        crate::BodyOwner::Member(index) => index as usize,
        // An annotation body outside an inner class went to
        // `lower_annotation_body` above, so no such owner reaches here.
        crate::BodyOwner::Annotations(_) => return None,
        crate::BodyOwner::DefaultConstructor => {
            return lower_default_constructor(db, func, source_file, &cst_root, &tree, item_loc);
        }
        crate::BodyOwner::ClassInit => {
            return lower_class_init(db, func, language, &cst_root, &tree, item_loc);
        }
        crate::BodyOwner::ParameterDefaults(index) => {
            return lower_declaration_values(
                db,
                func,
                language,
                (&cst_root, &tree, item_loc),
                index,
                DeclarationValues::ParameterDefaults,
            );
        }
        crate::BodyOwner::Accessors(index) => {
            return lower_declaration_values(
                db,
                func,
                language,
                (&cst_root, &tree, item_loc),
                index,
                DeclarationValues::Accessors,
            );
        }
    };
    let member = if item_loc.nesting.is_empty() {
        match top_item {
            Item::Class(c) => Some(c.members.get(member_idx)?),
            Item::Function(_) | Item::Property(_) => None,
            _ => return None,
        }
    } else {
        Some(
            vlie_def::navigate_class_item(&tree, item_loc)?
                .members
                .get(member_idx)?,
        )
    };
    let (func_ast_id, has_expression_body) = match (member, top_item) {
        (Some(member), _) => member_ast_id(member)?,
        (None, Item::Function(f)) => (f.ast_id, f.has_expression_body),
        (None, Item::Property(p)) if p.has_initializer => (p.ast_id, true),
        (None, _) => return None,
    };

    let func_node = find_cst_node_by_ast_id(&cst_root, func_ast_id, language)?;

    let mut ctx = LoweringCtx::new(db, func);

    // A Java field's body is its initializer, the expression that gives the
    // field its value and, for a `final` one, its constant (JLS 8.3.2).
    let java_field = match member {
        Some(MemberItem::Field(field)) if language == Language::Java => Some(field),
        _ => None,
    };

    // A Java enum constant's body is the creation that initializes it
    // (JLS 8.9.3), `new E(args)`, the anonymous class of its class body
    // included.
    let enum_constant =
        matches!(member, Some(MemberItem::EnumConstant(_))) && language == Language::Java;

    let (params, body_expr) = match language {
        Language::Java if enum_constant => {
            let enum_name = vlie_def::navigate_class_item(&tree, item_loc)
                .and_then(|class| class.name.as_ref())
                .map(|name| name.as_str())
                .unwrap_or_default();
            let b = lower_java::lower_enum_constant(&mut ctx, &func_node, enum_name);
            (Box::new([]) as Box<[PatId<'db>]>, Some(b))
        }
        Language::Java if java_field.is_some() => {
            let name = java_field.map(|f| f.name.as_str()).unwrap_or_default();
            let b = lower_java::lower_field_initializer(&mut ctx, &func_node, name);
            (Box::new([]) as Box<[PatId<'db>]>, b)
        }
        Language::Java => {
            let p = lower_java::lower_params(&mut ctx, &func_node);
            let b = lower_java::lower_function_body(&mut ctx, &func_node);
            (p, b)
        }
        Language::Kotlin | Language::KotlinScript => {
            let p = lower_kotlin::lower_params(&mut ctx, &func_node);
            let b = lower_kotlin::lower_function_body(&mut ctx, &func_node, has_expression_body);
            (p, b)
        }
        _ => (Box::new([]) as Box<[PatId<'db>]>, None),
    };

    let scopes = ctx.take_scopes();
    Some(Arc::new(BodyWithSourceMap {
        body: Body {
            exprs: ctx.exprs,
            pats: ctx.pats,
            stmts: ctx.stmts,
            bindings: ctx.bindings,
            labels: ctx.labels,
            params,
            body_expr,
            anonymous_classes: ctx.anonymous_classes.into_boxed_slice(),
            local_classes: ctx.local_classes.into_boxed_slice(),
            for_update_exprs: ctx.for_update_exprs.into_boxed_slice(),
            loop_condition_tests: ctx.loop_condition_tests.into_boxed_slice(),
            do_while_loops: ctx.do_while_loops.into_boxed_slice(),
            statement_exprs: ctx.statement_exprs.into_boxed_slice(),
        },
        source_map: ctx.source_map,
        scopes,
    }))
}

/// Lower the implicit default constructor of the Java class `item_loc`
/// names (JLS 8.8.9), or `None` when the class has none.
fn lower_default_constructor<'db>(
    db: &'db dyn vlie_salsa::Db,
    func: FunctionLoc<'db>,
    source_file: vlie_salsa::SourceFile,
    cst_root: &SyntaxNode,
    tree: &vlie_def::ItemTree,
    item_loc: &vlie_def::ItemLoc,
) -> Option<Arc<BodyWithSourceMap<'db>>> {
    let language = source_file.language(db);
    if language != Language::Java
        || !vlie_def::extensions::has_default_constructor(db, source_file, item_loc)
    {
        return None;
    }
    let class = vlie_def::navigate_class_item(tree, item_loc)?;
    let class_node = find_cst_node_by_ast_id(cst_root, class.ast_id, language)?;
    let mut ctx = LoweringCtx::new(db, func);
    let body_expr = lower_java::lower_default_constructor(&mut ctx, &class_node);
    let scopes = ctx.take_scopes();
    Some(Arc::new(BodyWithSourceMap {
        body: Body {
            exprs: ctx.exprs,
            pats: ctx.pats,
            stmts: ctx.stmts,
            bindings: ctx.bindings,
            labels: ctx.labels,
            params: Box::new([]),
            body_expr,
            anonymous_classes: ctx.anonymous_classes.into_boxed_slice(),
            local_classes: ctx.local_classes.into_boxed_slice(),
            for_update_exprs: ctx.for_update_exprs.into_boxed_slice(),
            loop_condition_tests: ctx.loop_condition_tests.into_boxed_slice(),
            do_while_loops: ctx.do_while_loops.into_boxed_slice(),
            statement_exprs: ctx.statement_exprs.into_boxed_slice(),
        },
        source_map: ctx.source_map,
        scopes,
    }))
}

/// Lower the element values of the annotations `annotated` writes, in the
/// Java file of `func`, into one block of their own (ADR-0766): each value
/// an expression statement, a nested annotation's values and an array's
/// elements each one too. A field declaration that declares several
/// variables gives its annotations to its first variable's body alone.
fn lower_annotation_body<'db>(
    db: &'db dyn vlie_salsa::Db,
    func: FunctionLoc<'db>,
    annotated: crate::Annotated,
) -> Option<Arc<BodyWithSourceMap<'db>>> {
    let source_file = db.lookup_file(func.file(db))?;
    if source_file.language(db) != Language::Java {
        return None;
    }
    let cst_root = full_cst(db, source_file).cst();
    let tree = item_tree(db, source_file);
    let node_of = |ast_id| find_cst_node_by_ast_id(&cst_root, ast_id, Language::Java);
    let mut annotations: Vec<SyntaxNode> = Vec::new();
    let mut defaults: Vec<SyntaxNode> = Vec::new();
    match annotated {
        crate::Annotated::Package => {
            let package = cst_root
                .children()
                .find(|c| c.kind() == SyntaxKind::PACKAGE_DECL)?;
            annotations.extend(annotations_on(&package));
        }
        crate::Annotated::Member(index) if func.in_file_scope(db) => {
            let Some(Item::Class(class)) = tree.items.get(index as usize) else {
                return None;
            };
            annotations.extend(annotations_on(&node_of(class.ast_id)?));
        }
        crate::Annotated::Member(index) => {
            let class = vlie_def::navigate_class_item(tree, func.item_loc(db)?)?;
            let member = class.members.get(index as usize)?;
            let ast_id = match member {
                MemberItem::Nested(inner) => inner.ast_id,
                other => member_ast_id(other)?.0,
            };
            if ast_id == class.ast_id {
                return None;
            }
            let node = node_of(ast_id)?;
            let first_variable = match member {
                MemberItem::Field(field) => node
                    .children()
                    .find(|c| c.kind() == SyntaxKind::DECLARATOR)
                    .and_then(|d| super::util::node_ident_text(&d))
                    .is_none_or(|first| first == field.name.as_str()),
                _ => true,
            };
            if first_variable {
                annotations.extend(annotations_on(&node));
            }
            if matches!(
                node.kind(),
                SyntaxKind::METHOD_DECL | SyntaxKind::CONSTRUCTOR_DECL
            ) {
                annotations.extend(
                    node.children()
                        .filter(|c| c.kind() == SyntaxKind::PARAM_LIST)
                        .flat_map(|list| list.children())
                        .filter(|p| p.kind() == SyntaxKind::PARAM)
                        .flat_map(|p| annotations_on(&p)),
                );
                defaults.extend(
                    node.children_with_tokens()
                        .skip_while(|e| e.kind() != SyntaxKind::DEFAULT_KW)
                        .filter_map(|e| e.into_node()),
                );
            }
        }
        crate::Annotated::RecordComponents => {
            let class = vlie_def::navigate_class_item(tree, func.item_loc(db)?)?;
            let node = node_of(class.ast_id)?;
            annotations.extend(
                // The header's component list is a child of the record.
                node.children()
                    .flat_map(|list| list.children())
                    .filter(|c| c.kind() == SyntaxKind::RECORD_COMPONENT)
                    .flat_map(|c| annotations_on(&c)),
            );
        }
    }
    let mut ctx = LoweringCtx::new(db, func);
    let body_expr = lower_java::lower_annotation_values(&mut ctx, &annotations, &defaults);
    let scopes = ctx.take_scopes();
    Some(Arc::new(BodyWithSourceMap {
        body: Body {
            exprs: ctx.exprs,
            pats: ctx.pats,
            stmts: ctx.stmts,
            bindings: ctx.bindings,
            labels: ctx.labels,
            params: Box::new([]),
            body_expr,
            anonymous_classes: ctx.anonymous_classes.into_boxed_slice(),
            local_classes: ctx.local_classes.into_boxed_slice(),
            for_update_exprs: ctx.for_update_exprs.into_boxed_slice(),
            loop_condition_tests: ctx.loop_condition_tests.into_boxed_slice(),
            do_while_loops: ctx.do_while_loops.into_boxed_slice(),
            statement_exprs: ctx.statement_exprs.into_boxed_slice(),
        },
        source_map: ctx.source_map,
        scopes,
    }))
}

/// The annotations written on the declaration `node`, directly or in its
/// modifier list, in source order. An annotation after `default` is an
/// element's default value, which isn't written on the element.
fn annotations_on(node: &SyntaxNode) -> Vec<SyntaxNode> {
    node.children_with_tokens()
        .take_while(|e| e.kind() != SyntaxKind::DEFAULT_KW)
        .filter_map(|e| e.into_node())
        .flat_map(|c| match c.kind() {
            SyntaxKind::ANNOTATION => vec![c],
            SyntaxKind::MODIFIER_LIST => c
                .children()
                .filter(|a| a.kind() == SyntaxKind::ANNOTATION)
                .collect(),
            _ => Vec::new(),
        })
        .collect()
}

/// Lower the default values or the accessors a Kotlin declaration writes,
/// the body of a [`crate::BodyOwner::ParameterDefaults`] or
/// [`crate::BodyOwner::Accessors`] address; `None`, for the empty body, in a
/// Java file.
fn lower_declaration_values<'db>(
    db: &'db dyn vlie_salsa::Db,
    func: FunctionLoc<'db>,
    language: Language,
    (cst_root, tree, item_loc): (&SyntaxNode, &vlie_def::ItemTree, &vlie_def::ItemLoc),
    index: u32,
    values: DeclarationValues,
) -> Option<Arc<BodyWithSourceMap<'db>>> {
    if !matches!(language, Language::Kotlin | Language::KotlinScript) {
        return None;
    }
    let ctx = LoweringCtx::new(db, func);
    lower_kotlin::declaration_values::lower(ctx, cst_root, tree, item_loc, index, values)
}

/// Lower the initialization body of a Kotlin class, the body of a
/// [`crate::BodyOwner::ClassInit`] address: its property declarations and
/// `init` blocks, in source order, as a single synthetic block, with the
/// primary-constructor parameters as the body's params so initializers and
/// `init` blocks can reference them.
///
/// `None`, for the empty fallback body, when the class node can't be
/// located, the class has no body, or the file is not Kotlin.
fn lower_class_init<'db>(
    db: &'db dyn vlie_salsa::Db,
    func: FunctionLoc<'db>,
    language: Language,
    cst_root: &SyntaxNode,
    tree: &vlie_def::ItemTree,
    item_loc: &vlie_def::ItemLoc,
) -> Option<Arc<BodyWithSourceMap<'db>>> {
    if !matches!(language, Language::Kotlin | Language::KotlinScript) {
        return None;
    }

    let class_item = if item_loc.nesting.is_empty() {
        match tree.items.get(item_loc.top_level as usize)? {
            Item::Class(c) => c,
            _ => return None,
        }
    } else {
        vlie_def::navigate_class_item(tree, item_loc)?
    };

    let class_node = find_cst_node_by_ast_id(cst_root, class_item.ast_id, language)?;

    let mut ctx = LoweringCtx::new(db, func);

    let params: Box<[PatId<'db>]> = primary_ctor_params(&class_node)
        .iter()
        .map(|p| lower_kotlin::lower_param(&mut ctx, p))
        .collect::<Vec<_>>()
        .into_boxed_slice();

    let body_expr =
        kt_class_body(&class_node).map(|body| lower_kotlin::lower_class_init_body(&mut ctx, &body));

    let scopes = ctx.take_scopes();
    Some(Arc::new(BodyWithSourceMap {
        body: Body {
            exprs: ctx.exprs,
            pats: ctx.pats,
            stmts: ctx.stmts,
            bindings: ctx.bindings,
            labels: ctx.labels,
            params,
            body_expr,
            anonymous_classes: ctx.anonymous_classes.into_boxed_slice(),
            local_classes: ctx.local_classes.into_boxed_slice(),
            for_update_exprs: ctx.for_update_exprs.into_boxed_slice(),
            loop_condition_tests: ctx.loop_condition_tests.into_boxed_slice(),
            do_while_loops: ctx.do_while_loops.into_boxed_slice(),
            statement_exprs: ctx.statement_exprs.into_boxed_slice(),
        },
        source_map: ctx.source_map,
        scopes,
    }))
}

/// A Java class's field-initialization body (JLS 16.9) and the facts its
/// checks read. See `lower_java::field_init`.
pub struct FieldInitBody<'db> {
    pub body: BodyWithSourceMap<'db>,
    /// Each blank `final` field the body tracks, with the range of its name.
    pub fields: Box<[(crate::BindingId<'db>, rowan::TextRange)]>,
    /// Whether the constructor invokes `this(...)`, after any prologue, so
    /// that another constructor initializes the fields.
    pub delegates: bool,
    /// The closing brace of the constructor's body.
    pub end: Option<rowan::TextRange>,
    /// The constructor's early construction context (JLS 8.8.7.1): its body
    /// from the opening brace to the end of its explicit invocation, where
    /// reading a field is an error whatever it holds.
    pub early: Option<rowan::TextRange>,
    /// The ranges of the initializer blocks the body runs.
    pub initializers: Box<[rowan::TextRange]>,
}

/// Lower the field initialization `kind` of the Java class `class`, whose
/// `item_loc` names the class. `None` when the file isn't Java, the class or
/// constructor can't be found, or the class has no blank `final` field of
/// that kind.
pub fn java_field_init_body<'db>(
    db: &'db dyn vlie_salsa::Db,
    class: FunctionLoc<'db>,
    kind: lower_java::FieldInit,
) -> Option<FieldInitBody<'db>> {
    let source_file = db.lookup_file(class.file(db))?;
    if source_file.language(db) != Language::Java {
        return None;
    }
    let cst_root = full_cst(db, source_file).cst();
    let tree = item_tree(db, source_file).clone();
    let item_loc = class.item_loc(db)?;
    let class_item = if item_loc.nesting.is_empty() {
        match tree.items.get(item_loc.top_level as usize)? {
            Item::Class(c) => c,
            _ => return None,
        }
    } else {
        vlie_def::navigate_class_item(&tree, item_loc)?
    };
    let class_node = find_cst_node_by_ast_id(&cst_root, class_item.ast_id, Language::Java)?;
    let class_body = class_node
        .children()
        .find(|c| matches!(c.kind(), SyntaxKind::CLASS_BODY | SyntaxKind::ENUM_BODY))?;
    let ctor = match kind {
        lower_java::FieldInit::Constructor(index) => {
            match class_item.members.get(index as usize)? {
                MemberItem::Constructor(c) => Some(find_cst_node_by_ast_id(
                    &cst_root,
                    c.ast_id,
                    Language::Java,
                )?),
                _ => return None,
            }
        }
        _ => None,
    };
    let plugin = match kind {
        lower_java::FieldInit::PluginConstructor(index) => {
            let added = vlie_def::extensions::java_declarations(db, source_file)
                .synthetic(item_loc, index)?;
            let init = added.constructor_init.as_ref()?;
            let cause = find_cst_node_by_ast_id(&cst_root, added.cause, Language::Java)?;
            let site = match init.origin {
                Some(origin) => annotations_of(&cause).nth(origin as usize)?,
                None => cause,
            };
            Some(lower_java::PluginConstructorBody {
                assigns: &init.assigns,
                site,
            })
        }
        _ => None,
    };
    // The fields a plugin makes final (`@Value`, `@FieldDefaults`), and the
    // fields whose type a plugin rewrote (`@Getter(lazy = true)`, which moves
    // the field's written initializer out of the constructor into the lazy
    // getter method).
    let extended_class = vlie_def::navigate_class_item(
        vlie_def::extensions::source_declarations(db, source_file),
        item_loc,
    );
    let made_final: FxHashSet<SmolStr> = extended_class
        .into_iter()
        .flat_map(|declared| declared.members.iter())
        .filter_map(|m| match m {
            MemberItem::Field(f) if f.modifiers.contains(vlie_def::Modifiers::FINAL) => {
                Some(SmolStr::new(f.name.as_str()))
            }
            _ => None,
        })
        .collect();
    let skipped_initializers: FxHashSet<SmolStr> =
        vlie_def::extensions::java_declarations(db, source_file)
            .facts_of(item_loc)
            .filter_map(|fact| match fact {
                vlie_def::extensions::ClassFact::RetypedField { field_slot } => {
                    match class_item.members.get(*field_slot as usize) {
                        Some(MemberItem::Field(field)) => Some(SmolStr::new(field.name.as_str())),
                        _ => None,
                    }
                }
                _ => None,
            })
            .collect();

    let overrides = lower_java::FieldInitOverrides {
        made_final: &made_final,
        skipped_initializers: &skipped_initializers,
    };
    lower_field_init_body(
        db,
        class,
        &class_body,
        kind,
        ctor.as_ref(),
        plugin.as_ref(),
        &overrides,
    )
}

/// The annotations of the declaration `node`, in source order.
fn annotations_of(node: &SyntaxNode) -> impl Iterator<Item = SyntaxNode> {
    node.children()
        .filter(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
        .flat_map(|m| m.children())
        .filter(|c| c.kind() == SyntaxKind::ANNOTATION)
}

/// The field initializations of every local and anonymous class of the Java
/// `file`, at any depth, each with the top-level class whose scope lowers it
/// and the kind of initialization: the static one, and each constructor's or
/// the default constructor's. A class with no blank `final` field of a kind
/// has no entry for it.
pub fn java_local_class_field_inits<'db>(
    db: &'db dyn vlie_salsa::Db,
    file: vlie_salsa::SourceFile,
) -> Vec<(FunctionLoc<'db>, lower_java::FieldInit, FieldInitBody<'db>)> {
    if file.language(db) != Language::Java {
        return Vec::new();
    }
    let cst_root = full_cst(db, file).cst();
    let tree = item_tree(db, file).clone();
    // No plugin extends a local or anonymous class.
    let no_plugin = FxHashSet::default();
    let mut out = Vec::new();
    for (index, item) in tree.items.iter().enumerate() {
        let Item::Class(class_item) = item else {
            continue;
        };
        let Some(class_node) =
            find_cst_node_by_ast_id(&cst_root, class_item.ast_id, Language::Java)
        else {
            continue;
        };
        let scope = FunctionLoc::of_member(
            db,
            file.file_id(db),
            vlie_def::ItemLoc::top_level(index as u32),
            0,
        );
        for body in class_node.descendants().filter(|n| {
            matches!(n.kind(), SyntaxKind::CLASS_BODY | SyntaxKind::ENUM_BODY)
                && n.parent().is_some_and(|p| {
                    p.kind() == SyntaxKind::NEW_EXPR
                        || p.parent().is_some_and(|b| b.kind() == SyntaxKind::BLOCK)
                })
        }) {
            let ctors: Vec<SyntaxNode> = body
                .children()
                .filter(|c| c.kind() == SyntaxKind::CONSTRUCTOR_DECL)
                .collect();
            let mut kinds = vec![(lower_java::FieldInit::Static, None)];
            if ctors.is_empty() {
                kinds.push((lower_java::FieldInit::DefaultConstructor, None));
            } else {
                kinds.extend(
                    ctors
                        .into_iter()
                        .enumerate()
                        .map(|(i, c)| (lower_java::FieldInit::Constructor(i as u32), Some(c))),
                );
            }
            let no_overrides = lower_java::FieldInitOverrides {
                made_final: &no_plugin,
                skipped_initializers: &no_plugin,
            };
            for (kind, ctor) in kinds {
                if let Some(init) = lower_field_init_body(
                    db,
                    scope,
                    &body,
                    kind,
                    ctor.as_ref(),
                    None,
                    &no_overrides,
                ) {
                    out.push((scope, kind, init));
                }
            }
        }
    }
    out
}

/// Lower the field initialization `kind` of the class body `class_body` in
/// `scope`, `ctor` being the constructor for [`lower_java::FieldInit::Constructor`].
fn lower_field_init_body<'db>(
    db: &'db dyn vlie_salsa::Db,
    scope: FunctionLoc<'db>,
    class_body: &SyntaxNode,
    kind: lower_java::FieldInit,
    ctor: Option<&SyntaxNode>,
    plugin: Option<&lower_java::PluginConstructorBody<'_>>,
    overrides: &lower_java::FieldInitOverrides<'_>,
) -> Option<FieldInitBody<'db>> {
    let mut ctx = LoweringCtx::new(db, scope);
    let lowered = lower_java::lower_field_init(&mut ctx, class_body, kind, ctor, plugin, overrides);
    let body_expr = lowered.body?;
    let scopes = ctx.take_scopes();
    Some(FieldInitBody {
        body: BodyWithSourceMap {
            body: Body {
                exprs: ctx.exprs,
                pats: ctx.pats,
                stmts: ctx.stmts,
                bindings: ctx.bindings,
                labels: ctx.labels,
                params: Box::new([]),
                body_expr: Some(body_expr),
                anonymous_classes: ctx.anonymous_classes.into_boxed_slice(),
                local_classes: ctx.local_classes.into_boxed_slice(),
                for_update_exprs: ctx.for_update_exprs.into_boxed_slice(),
                loop_condition_tests: ctx.loop_condition_tests.into_boxed_slice(),
                do_while_loops: ctx.do_while_loops.into_boxed_slice(),
                statement_exprs: ctx.statement_exprs.into_boxed_slice(),
            },
            source_map: ctx.source_map,
            scopes,
        },
        fields: lowered.fields.into_boxed_slice(),
        delegates: lowered.delegates,
        end: lowered.end,
        early: lowered.early,
        initializers: lowered.initializers.into_boxed_slice(),
    })
}

/// The `KT_CLASS_BODY` of a class declaration node, if present.
fn kt_class_body(class_node: &SyntaxNode) -> Option<SyntaxNode> {
    class_node
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_CLASS_BODY)
}

/// The primary-constructor parameters (`KT_CLASS_PARAM`) of a class node — either
/// a direct `KT_CLASS_PARAM_LIST` child or one nested under a
/// `KT_PRIMARY_CONSTRUCTOR`. Empty when the class has no primary constructor.
fn primary_ctor_params(class_node: &SyntaxNode) -> Vec<SyntaxNode> {
    let param_list = class_node
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_CLASS_PARAM_LIST)
        .or_else(|| {
            class_node
                .children()
                .find(|c| c.kind() == SyntaxKind::KT_PRIMARY_CONSTRUCTOR)
                .and_then(|pc| {
                    pc.children()
                        .find(|c| c.kind() == SyntaxKind::KT_CLASS_PARAM_LIST)
                })
        });
    param_list
        .map(|pl| {
            pl.children()
                .filter(|c| c.kind() == SyntaxKind::KT_CLASS_PARAM)
                .collect()
        })
        .unwrap_or_default()
}

fn empty_body_with_source_map<'db>() -> Arc<BodyWithSourceMap<'db>> {
    // Produced when the function node can't be located in the full-parse CST
    // (e.g., diet/full CST mismatch caused by a parser bug).
    // body_expr = None signals no body could be produced.
    Arc::new(BodyWithSourceMap {
        body: Body {
            exprs: Arena::new(),
            pats: Arena::new(),
            stmts: Arena::new(),
            bindings: Arena::new(),
            labels: Arena::new(),
            params: Box::new([]),
            body_expr: None,
            anonymous_classes: Box::new([]),
            local_classes: Box::new([]),
            for_update_exprs: Box::new([]),
            loop_condition_tests: Box::new([]),
            do_while_loops: Box::new([]),
            statement_exprs: Box::new([]),
        },
        source_map: BodySourceMap::default(),
        scopes: BodyScopes::empty(),
    })
}

/// The function whose body declares the class `func` is a member of: `func`
/// without the last step of its path.
pub fn declaring_function<'db>(
    db: &'db dyn vlie_salsa::Db,
    func: FunctionLoc<'db>,
) -> FunctionLoc<'db> {
    func.parent(db)
}

/// Whether `func` is the default constructor of a Java class (JLS 8.8.9):
/// of a class the item tree declares, [`crate::BodyOwner::DefaultConstructor`],
/// or of a local class, [`crate::InnerMember::DefaultConstructor`].
pub fn is_default_constructor(db: &dyn vlie_salsa::Db, func: FunctionLoc<'_>) -> bool {
    if let Some(step) = func.inner_step(db) {
        return step.member == crate::InnerMember::DefaultConstructor;
    }
    let Some(source_file) = db.lookup_file(func.file(db)) else {
        return false;
    };
    let Some(item_loc) = func.item_loc(db) else {
        return false;
    };
    func.owner(db) == crate::BodyOwner::DefaultConstructor
        && vlie_def::extensions::has_default_constructor(db, source_file, item_loc)
}

/// Whether `func` is a Java initializer block, of a class the item tree
/// declares or of an anonymous or local class. Its definite assignment is
/// checked in its class's field-initialization body, which runs the
/// initializers in order.
pub fn is_initializer(db: &dyn vlie_salsa::Db, func: FunctionLoc<'_>) -> bool {
    if let Some(step) = func.inner_step(db) {
        return matches!(step.member, crate::InnerMember::Initializer(_));
    }
    let Some(source_file) = db.lookup_file(func.file(db)) else {
        return false;
    };
    let tree = item_tree(db, source_file);
    func.item_loc(db)
        .and_then(|loc| vlie_def::class_member(tree, loc, func.member(db)?))
        .is_some_and(|member| matches!(member, MemberItem::Initializer(_)))
}

/// Whether `func` is the creation of a Java enum constant, the body that
/// initializes the constant (JLS 8.9.3). javac attributes it as `new E(args)`
/// in the constant's own variable declaration, which is the one creation of
/// an enum it allows (`Attr.visitNewClass`).
pub fn is_enum_constant(db: &dyn vlie_salsa::Db, func: FunctionLoc<'_>) -> bool {
    if func.inner_step(db).is_some() {
        return false;
    }
    let Some(source_file) = db.lookup_file(func.file(db)) else {
        return false;
    };
    let tree = item_tree(db, source_file);
    func.item_loc(db)
        .and_then(|loc| vlie_def::class_member(tree, loc, func.member(db)?))
        .is_some_and(|member| matches!(member, MemberItem::EnumConstant(_)))
}

/// The record of method `method_idx` of the class `class` declared in `body`.
pub fn inner_method_info<'a>(
    body: &'a Body<'_>,
    class: crate::InnerClass,
    method_idx: u32,
) -> Option<&'a crate::AnonMethodInfo> {
    let (methods, _) = inner_class_members(body, class)?;
    methods.get(method_idx as usize)
}

/// The methods and other bodies of the class `class` declared in `body`.
fn inner_class_members<'a>(
    body: &'a Body<'_>,
    class: crate::InnerClass,
) -> Option<(&'a [crate::AnonMethodInfo], &'a crate::InnerBodies)> {
    match class {
        crate::InnerClass::Anonymous(i) => {
            let info = body.anonymous_classes.get(i as usize)?;
            Some((&info.methods, &info.bodies))
        }
        crate::InnerClass::Local(i) => {
            let info = body.local_classes.get(i as usize)?;
            Some((&info.methods, &info.bodies))
        }
    }
}

/// The declaration of the anonymous- or local-class method or constructor
/// `func` names, read from its own declaration the way the item tree reads a
/// member, or `None` when `func` names no such member.
pub fn inner_member_item<'db>(
    db: &'db dyn vlie_salsa::Db,
    func: FunctionLoc<'db>,
) -> Option<vlie_def::MemberItem> {
    let class = func.inner_class(db)?;
    let method_idx = func.inner_method_index(db)?;
    let file_id = func.file(db);
    let parent = crate::function_body(db, declaring_function(db, func));
    let method_info = inner_method_info(&parent.body, class, method_idx)?;
    let source_file = db.lookup_file(file_id)?;
    let language = source_file.language(db);
    let cst_root = full_cst(db, source_file).cst();
    let node = find_cst_node_by_ptr(&cst_root, &method_info.cst_ptr)?;
    if node.kind() == SyntaxKind::CONSTRUCTOR_DECL {
        return vlie_def::java_constructor_item_from_node(file_id, &node)
            .map(vlie_def::MemberItem::Constructor);
    }
    vlie_def::method_item_from_node(file_id, &node, language).map(vlie_def::MemberItem::Method)
}

/// [`inner_member_item`] when it is a method, which a constructor isn't.
pub fn anonymous_method_item<'db>(
    db: &'db dyn vlie_salsa::Db,
    func: FunctionLoc<'db>,
) -> Option<vlie_def::FunctionItem> {
    match inner_member_item(db, func)? {
        vlie_def::MemberItem::Method(f) => Some(f),
        _ => None,
    }
}

/// The declaration of the field of a Java anonymous or local class whose
/// initializer `func` is, read from its own declaration the way the item
/// tree reads a member field, or `None` when `func` is no such body.
pub fn inner_field_item(
    db: &dyn vlie_salsa::Db,
    func: FunctionLoc<'_>,
) -> Option<vlie_def::FieldItem> {
    let step = func.inner_step(db)?;
    let crate::InnerMember::Field(index) = step.member else {
        return None;
    };
    let parent = crate::function_body(db, declaring_function(db, func));
    let (_, bodies) = inner_class_members(&parent.body, step.class)?;
    let field = bodies.fields.get(index as usize)?;
    let source_file = db.lookup_file(func.file(db))?;
    let cst_root = full_cst(db, source_file).cst();
    let node = find_cst_node_by_ptr(&cst_root, &field.cst_ptr)?;
    vlie_def::java_field_items_from_node(func.file(db), &node)
        .into_iter()
        .find(|item| item.name.as_str() == field.name.as_str())
}

/// Whether `func` is the initializer of a static field or a static
/// initializer block of a Java anonymous or local class, a local interface's
/// fields being implicitly static (JLS 9.3). `false` for any other body.
pub fn is_static_inner_member(db: &dyn vlie_salsa::Db, func: FunctionLoc<'_>) -> bool {
    let Some(step) = func.inner_step(db) else {
        return false;
    };
    let parent = crate::function_body(db, declaring_function(db, func));
    let Some((_, bodies)) = inner_class_members(&parent.body, step.class) else {
        return false;
    };
    let ptr = match step.member {
        crate::InnerMember::Method(_) | crate::InnerMember::DefaultConstructor => return false,
        crate::InnerMember::Field(index) => match bodies.fields.get(index as usize) {
            Some(field) => &field.cst_ptr,
            None => return false,
        },
        crate::InnerMember::Initializer(index) => match bodies.initializers.get(index as usize) {
            Some(ptr) => ptr,
            None => return false,
        },
    };
    let in_interface = match step.class {
        crate::InnerClass::Local(i) => parent
            .body
            .local_classes
            .get(i as usize)
            .is_some_and(|info| info.declaration_site.kind == SyntaxKind::INTERFACE_DECL),
        crate::InnerClass::Anonymous(_) => false,
    };
    if in_interface && matches!(step.member, crate::InnerMember::Field(_)) {
        return true;
    }
    let Some(source_file) = db.lookup_file(func.file(db)) else {
        return false;
    };
    let cst_root = full_cst(db, source_file).cst();
    let Some(node) = find_cst_node_by_ptr(&cst_root, ptr) else {
        return false;
    };
    let has_static = |n: &SyntaxNode| {
        n.children_with_tokens()
            .any(|e| e.kind() == SyntaxKind::STATIC_KW)
    };
    has_static(&node)
        || node
            .children()
            .filter(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
            .any(|m| has_static(&m))
}

/// Lower the member `step` names of a class declared in the body of `func`'s
/// parent: a method's body, a field's initializer or an initializer block,
/// each read from the node the parent's lowering recorded.
fn lower_inner_member<'db>(
    db: &'db dyn vlie_salsa::Db,
    func: FunctionLoc<'db>,
    step: crate::InnerStep,
) -> Option<Arc<BodyWithSourceMap<'db>>> {
    let file_id = func.file(db);
    let parent = crate::function_body(db, declaring_function(db, func));
    let (methods, bodies) = inner_class_members(&parent.body, step.class)?;

    let source_file = db.lookup_file(file_id)?;
    let language = source_file.language(db);
    let cst_root = full_cst(db, source_file).cst();

    let mut ctx = LoweringCtx::new(db, func);
    let (params, body_expr) = match (step.member, language) {
        (crate::InnerMember::Method(index), _) => {
            let method_info = methods.get(index as usize)?;
            let method_node = find_cst_node_by_ptr(&cst_root, &method_info.cst_ptr)?;
            match language {
                Language::Java => {
                    let p = lower_java::lower_params(&mut ctx, &method_node);
                    let b = lower_java::lower_function_body(&mut ctx, &method_node);
                    (p, b)
                }
                Language::Kotlin | Language::KotlinScript => {
                    let p = lower_kotlin::lower_params(&mut ctx, &method_node);
                    let b = lower_kotlin::lower_function_body(
                        &mut ctx,
                        &method_node,
                        method_info.has_expression_body,
                    );
                    (p, b)
                }
                _ => (Box::new([]) as Box<[PatId<'db>]>, None),
            }
        }
        (crate::InnerMember::Field(index), Language::Java) => {
            let field = bodies.fields.get(index as usize)?;
            let field_node = find_cst_node_by_ptr(&cst_root, &field.cst_ptr)?;
            let b = lower_java::lower_field_initializer(&mut ctx, &field_node, &field.name);
            (Box::new([]) as Box<[PatId<'db>]>, b)
        }
        (crate::InnerMember::Initializer(index), Language::Java) => {
            let ptr = bodies.initializers.get(index as usize)?;
            let node = find_cst_node_by_ptr(&cst_root, ptr)?;
            let b = lower_java::lower_function_body(&mut ctx, &node);
            (Box::new([]) as Box<[PatId<'db>]>, b)
        }
        (crate::InnerMember::DefaultConstructor, Language::Java) => {
            let crate::InnerClass::Local(index) = step.class else {
                return None;
            };
            let class = parent.body.local_classes.get(index as usize)?;
            let class_node = find_cst_node_by_ptr(&cst_root, &class.declaration_site)?;
            let b = lower_java::lower_default_constructor(&mut ctx, &class_node);
            (Box::new([]) as Box<[PatId<'db>]>, b)
        }
        _ => return None,
    };

    let scopes = ctx.take_scopes();
    Some(Arc::new(BodyWithSourceMap {
        body: Body {
            exprs: ctx.exprs,
            pats: ctx.pats,
            stmts: ctx.stmts,
            bindings: ctx.bindings,
            labels: ctx.labels,
            params,
            body_expr,
            anonymous_classes: ctx.anonymous_classes.into_boxed_slice(),
            local_classes: ctx.local_classes.into_boxed_slice(),
            for_update_exprs: ctx.for_update_exprs.into_boxed_slice(),
            loop_condition_tests: ctx.loop_condition_tests.into_boxed_slice(),
            do_while_loops: ctx.do_while_loops.into_boxed_slice(),
            statement_exprs: ctx.statement_exprs.into_boxed_slice(),
        },
        source_map: ctx.source_map,
        scopes,
    }))
}

/// Find the CST node whose kind and text range match `ptr`, searching the subtree
/// of `root`.  Only descends into children whose range contains the target.
pub(crate) fn find_cst_node_by_ptr(root: &SyntaxNode, ptr: &CstPtr) -> Option<SyntaxNode> {
    if root.kind() == ptr.kind && root.text_range() == ptr.range {
        return Some(root.clone());
    }
    for child in root.children() {
        let cr = child.text_range();
        // Only recurse if the child's range fully contains the target range.
        if cr.start() <= ptr.range.start()
            && ptr.range.end() <= cr.end()
            && let Some(found) = find_cst_node_by_ptr(&child, ptr)
        {
            return Some(found);
        }
    }
    None
}

fn member_ast_id(member: &MemberItem) -> Option<(FileAstId, bool)> {
    match member {
        MemberItem::Method(f) => Some((f.ast_id, f.has_expression_body)),
        MemberItem::Constructor(c) => Some((c.ast_id, false)),
        MemberItem::Field(f) => Some((f.ast_id, false)),
        MemberItem::Property(p) if p.has_initializer => Some((p.ast_id, true)),
        MemberItem::Initializer(i) => Some((i.ast_id, false)),
        MemberItem::EnumConstant(c) => Some((c.ast_id, false)),
        _ => None,
    }
}
