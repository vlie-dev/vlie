// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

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
use super::inner::lower_inner_member;
use super::{annotations, lower_java, lower_kotlin};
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
        crate::BodyOwner::Accessor { setter, .. } => {
            let property = func.property_item(db, &tree)?;
            let decl = find_cst_node_by_ast_id(&cst_root, property.ast_id, language)?;
            return lower_accessor(db, func, &decl, setter);
        }
        // An annotation body outside an inner class went to
        // `lower_annotation_body` above, so no such owner reaches here.
        crate::BodyOwner::Annotations(_) => return None,
        crate::BodyOwner::DefaultConstructor => {
            return lower_default_constructor(db, func, source_file, &cst_root, &tree, item_loc);
        }
        crate::BodyOwner::ClassInit => {
            return lower_class_init(db, func, language, &cst_root, &tree, item_loc);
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
        (None, Item::Property(p)) if p.has_value() => (p.ast_id, true),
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
            let class = vlie_def::navigate_class_item(&tree, item_loc);
            lower_kotlin_member(&mut ctx, &func_node, has_expression_body, class, || {
                find_cst_node_by_ast_id(&cst_root, class?.ast_id, language)
            })
        }
        _ => (Box::new([]) as Box<[PatId<'db>]>, None),
    };

    Some(Arc::new(ctx.finish(params, body_expr)))
}

/// Lower the Kotlin declaration `node`, a function, a property with a value,
/// a secondary constructor or an enum entry, which `class` declares when it
/// is a member. `class_node` finds the class's own declaration, whose primary
/// constructor's parameters a property's initializer sees.
pub(super) fn lower_kotlin_member<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
    has_expression_body: bool,
    class: Option<&vlie_def::ClassItem>,
    class_node: impl FnOnce() -> Option<SyntaxNode>,
) -> (Box<[PatId<'db>]>, Option<crate::ExprId<'db>>) {
    use lower_kotlin::members;
    let class_name = class.and_then(|c| c.name.as_ref()).map(|n| n.as_str());
    match node.kind() {
        SyntaxKind::KT_PROPERTY_DECL => {
            let params = class_node()
                .map(|class| members::lower_primary_constructor_params(ctx, &class))
                .unwrap_or_default();
            // The constructor's own body evaluates its defaults.
            ctx.param_defaults.clear();
            (params, members::lower_property_value(ctx, node))
        }
        SyntaxKind::KT_ENUM_ENTRY => {
            let entry = members::lower_enum_entry(ctx, node, class_name.unwrap_or_default());
            (Box::new([]), Some(entry))
        }
        SyntaxKind::KT_SECONDARY_CONSTRUCTOR => {
            let params = lower_kotlin::lower_params(ctx, node);
            // Without a primary constructor the header names the superclass
            // as it names an interface, with no arguments.
            let superclass =
                class.and_then(|c| c.superclass.as_ref().or_else(|| c.interfaces.first()));
            let body = members::lower_secondary_constructor(ctx, node, class_name, superclass);
            (params, body)
        }
        _ => {
            let params = lower_kotlin::lower_params(ctx, node);
            let body = lower_kotlin::lower_function_body(ctx, node, has_expression_body);
            ctx.source_map.implicit_return_anchor =
                lower_kotlin::implicit_return_anchor(node, has_expression_body);
            (params, body)
        }
    }
}

/// Lower the getter, or the setter when `setter`, of the property `decl`.
/// `None` when it writes no implementation.
pub(super) fn lower_accessor<'db>(
    db: &'db dyn vlie_salsa::Db,
    func: FunctionLoc<'db>,
    decl: &SyntaxNode,
    setter: bool,
) -> Option<Arc<BodyWithSourceMap<'db>>> {
    let kind = if setter {
        SyntaxKind::KT_SETTER
    } else {
        SyntaxKind::KT_GETTER
    };
    let accessor = decl.children().find(|c| c.kind() == kind)?;
    let mut ctx = LoweringCtx::new(db, func);
    let (params, body_expr) = lower_kotlin::members::lower_accessor(&mut ctx, decl, &accessor);
    Some(Arc::new(ctx.finish(params, body_expr)))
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
    Some(Arc::new(ctx.finish(Box::new([]), body_expr)))
}

/// Lower the element values of the annotations `annotated` writes, in the
/// file of `func`, into one block of their own (ADR-0766): each value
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
        let root = full_cst(db, source_file).cst();
        // The annotations on the file are its own children.
        let decl = match annotated {
            crate::Annotated::Package => root,
            _ => crate::bodies::annotation_sites(db, source_file, &root)
                .into_iter()
                .find(|(site, _)| *site == func)
                .map(|(_, decl)| decl)?,
        };
        let written = annotations::on_kotlin(&decl);
        let mut ctx = LoweringCtx::new(db, func);
        let body_expr = annotations::lower_annotation_values(&mut ctx, &written, &[]);
        return Some(Arc::new(ctx.finish(Box::new([]), body_expr)));
    }
    let cst_root = full_cst(db, source_file).cst();
    let tree = item_tree(db, source_file);
    let node_of = |ast_id| find_cst_node_by_ast_id(&cst_root, ast_id, Language::Java);
    let mut written: Vec<SyntaxNode> = Vec::new();
    let mut defaults: Vec<SyntaxNode> = Vec::new();
    match annotated {
        crate::Annotated::Package => {
            let package = cst_root
                .children()
                .find(|c| c.kind() == SyntaxKind::PACKAGE_DECL)?;
            written.extend(annotations::on_java(&package));
        }
        crate::Annotated::Member(index) if func.in_file_scope(db) => {
            let Some(Item::Class(class)) = tree.items.get(index as usize) else {
                return None;
            };
            written.extend(annotations::on_java(&node_of(class.ast_id)?));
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
            let owned = match member {
                MemberItem::Field(field) => {
                    annotations::owns_field_annotations(&node, field.name.as_str())
                }
                _ => true,
            };
            if matches!(
                node.kind(),
                SyntaxKind::METHOD_DECL | SyntaxKind::CONSTRUCTOR_DECL
            ) {
                written.extend(annotations::on_java_method(&node));
                defaults.extend(
                    node.children_with_tokens()
                        .skip_while(|e| e.kind() != SyntaxKind::DEFAULT_KW)
                        .filter_map(|e| e.into_node()),
                );
            } else if owned {
                written.extend(annotations::on_java(&node));
            }
        }
        crate::Annotated::RecordComponents => {
            let class = vlie_def::navigate_class_item(tree, func.item_loc(db)?)?;
            let node = node_of(class.ast_id)?;
            written.extend(
                // The header's component list is a child of the record.
                node.children()
                    .flat_map(|list| list.children())
                    .filter(|c| c.kind() == SyntaxKind::RECORD_COMPONENT)
                    .flat_map(|c| annotations::on_java(&c)),
            );
        }
    }
    let mut ctx = LoweringCtx::new(db, func);
    let body_expr = annotations::lower_annotation_values(&mut ctx, &written, &defaults);
    Some(Arc::new(ctx.finish(Box::new([]), body_expr)))
}

/// Lower the initialization body of a Kotlin class, the body of a
/// [`crate::BodyOwner::ClassInit`] address: what creating an instance runs
/// ([`lower_kotlin::members::lower_class_init`]), as a single synthetic
/// block, with the primary constructor's parameters as the body's.
///
/// `None`, for the empty fallback body, when the class node can't be
/// located or the file is not Kotlin.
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
    let params = lower_kotlin::members::lower_primary_constructor_params(&mut ctx, &class_node);
    let body_expr = lower_kotlin::members::lower_class_init(&mut ctx, &class_node);
    Some(Arc::new(ctx.finish(params, body_expr)))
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
    Some(FieldInitBody {
        body: ctx.finish(Box::new([]), Some(body_expr)),
        fields: lowered.fields.into_boxed_slice(),
        delegates: lowered.delegates,
        end: lowered.end,
        early: lowered.early,
        initializers: lowered.initializers.into_boxed_slice(),
    })
}

fn empty_body_with_source_map<'db>() -> Arc<BodyWithSourceMap<'db>> {
    // Produced when the function node can't be located in the full-parse CST
    // (e.g., diet/full CST mismatch caused by a parser bug).
    // body_expr = None signals no body could be produced.
    Arc::new(BodyWithSourceMap {
        body: Body::default(),
        source_map: BodySourceMap::default(),
        scopes: BodyScopes::empty(),
    })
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
        return super::inner::is_inner_enum_constant(db, func);
    }
    let Some(source_file) = db.lookup_file(func.file(db)) else {
        return false;
    };
    let tree = item_tree(db, source_file);
    func.item_loc(db)
        .and_then(|loc| vlie_def::class_member(tree, loc, func.member(db)?))
        .is_some_and(|member| matches!(member, MemberItem::EnumConstant(_)))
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
        MemberItem::Property(p) if p.has_value() => Some((p.ast_id, true)),
        MemberItem::Initializer(i) => Some((i.ast_id, false)),
        MemberItem::EnumConstant(c) => Some((c.ast_id, false)),
        _ => None,
    }
}
