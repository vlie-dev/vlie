// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The bodies a file declares, as the [`FunctionLoc`]s of [`function_body`]:
//! what diagnostics, navigation and the module graph enumerate.

use vlie_core::Language;
use vlie_item_tree::{ClassItem, FileAstId, Item, MemberItem, PropertyItem, queries::item_tree};
use vlie_declaration_index::{ClassWalkEvent, walk_class};
use vlie_declaration_types::ItemLoc;
use vlie_parse_queries::ast::java::modifier_annotations;
use vlie_parse_queries::{AstNode, SyntaxNode};
use vlie_syntax_kind::SyntaxKind;

use crate::lower::annotations::{kotlin_gives_values, on_kotlin};
use crate::lower::class_init::class_init_parts;
use crate::{
    Annotated, AnonMethodInfo, Body, BodyOwner, FunctionLoc, InnerBodies, InnerClass, InnerMember,
    InnerStep, LocalClassInfo, function_body,
};

/// The function-like declarations of `file` as [`FunctionLoc`]s, ready for
/// [`function_body`] / inference / flow analysis.
///
/// Covers top-level functions and the methods, constructors, and initializer
/// blocks of classes at every nesting depth — all class-kinds, since
/// [`vlie_item_tree::Item::Class`] backs classes, interfaces, enums, records,
/// annotation types, and Kotlin objects — and the bodies of anonymous and
/// local classes at any depth (REQ-9781). A Java file adds default
/// constructors; its field initializers are [`file_field_initializers`]. A
/// Kotlin file adds each class's initialization, which runs its property
/// initializers and delegates, each accessor with a body, each enum entry's
/// creation, and each top-level property's value (REQ-6891).
pub fn file_functions<'db>(
    db: &'db dyn vlie_salsa::Db,
    file: vlie_salsa::SourceFile,
) -> Vec<FunctionLoc<'db>> {
    let mut out = analyzed_bodies(db, file);
    let mut roots = out.clone();
    roots.extend(member_field_initializers(db, file));
    out.extend(
        inner_bodies_from(db, roots)
            .into_iter()
            .filter(|func| !is_inner_field(db, *func)),
    );
    out
}

/// The individual property values in `class_init` that supply omitted types.
/// These bodies type the properties in isolation. The class initialization
/// remains the body that analyzes the constructor's execution order.
pub fn class_init_property_values<'db>(
    db: &'db dyn vlie_salsa::Db,
    class_init: FunctionLoc<'db>,
) -> Vec<FunctionLoc<'db>> {
    if let Some(step) = class_init.inner_step(db) {
        if step.member != InnerMember::ClassInit {
            return Vec::new();
        }
        let parent = class_init.parent(db);
        let body = function_body(db, parent);
        let Some((_, members)) = crate::lower::inner_class_members(&body.body, step.class) else {
            return Vec::new();
        };
        return (0..)
            .zip(members.properties.iter())
            .filter(|(_, property)| property.implicit_value)
            .map(|(index, _)| {
                parent.child(
                    db,
                    InnerStep {
                        class: step.class,
                        member: InnerMember::Property(index),
                    },
                )
            })
            .collect();
    }
    if class_init.owner(db) != BodyOwner::ClassInit {
        return Vec::new();
    }
    let file_id = class_init.file(db);
    let Some((file, loc)) = db.lookup_file(file_id).zip(class_init.item_loc(db)) else {
        return Vec::new();
    };
    let Some(class) = vlie_declaration_index::navigate_class_item(item_tree(db, file), loc) else {
        return Vec::new();
    };
    (0..)
        .zip(class.members.iter())
        .filter(|(_, member)| {
            matches!(member, MemberItem::Property(p) if p.stored_type_ref().is_none() && p.has_value())
        })
        .map(|(index, _)| FunctionLoc::of_member(db, file_id, loc.clone(), index))
        .collect()
}

/// Each body the item tree of `file` declares, a Java field's initializer
/// included, with the declaration in `root`, the file's syntax tree, that it
/// is lowered from. A Kotlin class's initialization is one body with a node
/// per part of the class initialization. Lowers no body, so it leaves out
/// what a body declares; [`crate::InnerBodies::sites_at`] lists that.
pub fn declared_bodies<'db>(
    db: &'db dyn vlie_salsa::Db,
    file: vlie_salsa::SourceFile,
    root: &SyntaxNode,
) -> Vec<(FunctionLoc<'db>, SyntaxNode)> {
    let nodes = vlie_item_tree::declaration_nodes(root, file.language(db));
    let mut walk = MemberWalk::new(db, file, Some(&nodes));
    walk.fields = true;
    walk.run();
    walk.sites
}

/// The file offset of the declaration that anchors `func`'s source sites.
/// A Kotlin property value can also read its constructor parameters, so
/// its containing class anchors it, and a compact constructor's parameters
/// are its record's components (JLS 8.10.4.2), so the record anchors its
/// constructors. A getter can point at the property
/// name, so the property declaration anchors it. Scripts start at zero.
/// A missing declaration has no source positions and uses zero.
pub fn body_base_offset(db: &dyn vlie_salsa::Db, func: FunctionLoc<'_>) -> rowan::TextSize {
    body_base_offset_value(db, func).into()
}

#[salsa::tracked(lru = 128, returns(copy))]
fn body_base_offset_value(db: &dyn vlie_salsa::Db, func: FunctionLoc<'_>) -> u32 {
    body_base(db, func).unwrap_or_default().into()
}

fn body_base(db: &dyn vlie_salsa::Db, func: FunctionLoc<'_>) -> Option<rowan::TextSize> {
    if func.inner_step(db).is_some() {
        return Some(body_base_offset(db, func.parent(db)) + inner_anchor_start(db, func)?);
    }
    let file = db.lookup_file(func.file(db))?;
    if func.owner(db) == BodyOwner::Script {
        return Some(rowan::TextSize::default());
    }
    if let Some(annotated) = func.annotated(db) {
        return annotation_base(db, file, func, annotated);
    }
    let tree = item_tree(db, file);
    let loc = func.item_loc(db)?;
    let class = vlie_declaration_index::navigate_class_item(tree, loc);
    let id = match func.owner(db) {
        BodyOwner::DefaultConstructor | BodyOwner::ClassInit => class?.ast_id,
        BodyOwner::Accessor { .. } => func.property_item(db, tree)?.ast_id,
        BodyOwner::Member(_) => {
            if let Some(member) = func.class_member(db, tree) {
                match member {
                    MemberItem::Property(_) => class?.ast_id,
                    MemberItem::Constructor(_)
                        if class.is_some_and(|c| c.kind == vlie_item_tree::ClassKind::Record) =>
                    {
                        class?.ast_id
                    }
                    _ => crate::lower::member_ast_id(member)?.0,
                }
            } else if loc.nesting.is_empty() {
                match tree.items.get(loc.top_level as usize)? {
                    Item::Function(function) => function.ast_id,
                    Item::Property(property) => property.ast_id,
                    _ => return None,
                }
            } else {
                return None;
            }
        }
        BodyOwner::Annotations(_) | BodyOwner::Script => return None,
    };
    declaration_starts(db, file)
        .get(id.0 as usize)
        .copied()
        .map(Into::into)
}

/// The anchor of an inner body relative to its immediate parent body.
fn inner_anchor_start(db: &dyn vlie_salsa::Db, func: FunctionLoc<'_>) -> Option<rowan::TextSize> {
    let step = func.inner_step(db)?;
    let parent = func.parent(db);
    let lowered = function_body(db, parent);
    let (methods, bodies) = crate::lower::inner_class_members(&lowered.body, step.class)?;
    let class_site = || match step.class {
        InnerClass::Local(index) => Some(
            &lowered
                .body
                .local_classes
                .get(index as usize)?
                .declaration_site,
        ),
        InnerClass::Anonymous(index) => lowered
            .body
            .anonymous_classes
            .get(index as usize)?
            .declaration_site
            .as_ref(),
    };
    let ptr = match step.member {
        InnerMember::Method(index) => {
            let method = &methods.get(index as usize)?.cst_ptr;
            match class_site() {
                Some(record)
                    if record.kind() == SyntaxKind::RECORD_DECL
                        && method.kind() == SyntaxKind::CONSTRUCTOR_DECL =>
                {
                    record
                }
                _ => method,
            }
        }
        InnerMember::Field(index) => &bodies.fields.get(index as usize)?.cst_ptr,
        InnerMember::Initializer(index) => bodies.initializers.get(index as usize)?,
        InnerMember::Accessor { property, .. } => {
            &bodies.properties.get(property as usize)?.cst_ptr
        }
        InnerMember::Property(_)
        | InnerMember::ClassInit
        | InnerMember::DefaultConstructor
        | InnerMember::Annotations => class_site()?,
    };
    Some(ptr.start_in_body())
}

/// The offset of a nested body's anchor in an ancestor body, independent of
/// either body's position in the file.
pub fn body_offset_in_ancestor<'db>(
    db: &'db dyn vlie_salsa::Db,
    mut body: FunctionLoc<'db>,
    ancestor: FunctionLoc<'db>,
) -> Option<rowan::TextSize> {
    let mut offset = rowan::TextSize::default();
    while body != ancestor {
        offset += inner_anchor_start(db, body)?;
        body = body.parent(db);
    }
    Some(offset)
}

fn annotation_base(
    db: &dyn vlie_salsa::Db,
    file: vlie_salsa::SourceFile,
    func: FunctionLoc<'_>,
    annotated: Annotated,
) -> Option<rowan::TextSize> {
    if annotated == Annotated::Package {
        if file.language(db) != Language::Java {
            return Some(rowan::TextSize::default());
        }
        let root = vlie_parse_queries::queries::full_cst(db, file).cst();
        return root
            .children()
            .find(|node| node.kind() == SyntaxKind::PACKAGE_DECL)
            .map(|node| node.text_range().start());
    }
    let tree = item_tree(db, file);
    let id = match annotated {
        Annotated::Member(index) if func.in_file_scope(db) => {
            match tree.items.get(index as usize)? {
                Item::Class(class) => class.ast_id,
                Item::Function(function) => function.ast_id,
                Item::Property(property) => property.ast_id,
                Item::TypeAlias(alias) => alias.ast_id,
                Item::Module(module) => module.ast_id,
            }
        }
        Annotated::Member(index) => {
            let class = vlie_declaration_index::navigate_class_item(tree, func.item_loc(db)?)?;
            match class.members.get(index as usize)? {
                MemberItem::Nested(class) => class.ast_id,
                MemberItem::Property(property) => property.ast_id,
                MemberItem::TypeAlias(alias) => alias.ast_id,
                other => crate::lower::member_ast_id(other)?.0,
            }
        }
        Annotated::RecordComponents => {
            vlie_declaration_index::navigate_class_item(tree, func.item_loc(db)?)?.ast_id
        }
        Annotated::Package => return None,
    };
    declaration_starts(db, file)
        .get(id.0 as usize)
        .copied()
        .map(Into::into)
}

/// Cached declaration syntax pointers for `file`, indexed by [`FileAstId`].
#[salsa::tracked(lru = 128, returns(clone))]
pub(crate) fn declaration_ptrs(
    db: &dyn vlie_salsa::Db,
    file: vlie_salsa::SourceFile,
) -> std::sync::Arc<[crate::CstPtr]> {
    let root = vlie_parse_queries::queries::full_cst(db, file).cst();
    let ptrs: std::sync::Arc<[crate::CstPtr]> =
        vlie_item_tree::declaration_nodes(&root, file.language(db))
            .iter()
            .map(|node| crate::CstPtr::new(node.text_range(), node.kind()))
            .collect();
    #[cfg(test)]
    {
        DECLARATION_PTRS_BUILDS.with(|c| c.set(c.get() + 1));
        DECLARATION_PTRS_VISITS.with(|c| c.set(c.get() + ptrs.len()));
    }
    ptrs
}

#[cfg(test)]
thread_local! {
    static DECLARATION_PTRS_BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static DECLARATION_PTRS_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Resolve the declaration node for `id` in `root` via the cached per-file
/// [`declaration_ptrs`] query in `O(depth)`.
pub(crate) fn declaration_node_in_file(
    db: &dyn vlie_salsa::Db,
    file: vlie_salsa::SourceFile,
    root: &SyntaxNode,
    id: FileAstId,
) -> Option<SyntaxNode> {
    declaration_ptrs(db, file)
        .get(id.0 as usize)?
        .node_in_file(root, rowan::TextSize::default())
}

/// Keep the file-position projection independent of the item tree and HIR.
#[salsa::tracked(lru = 128, returns(clone))]
fn declaration_starts(
    db: &dyn vlie_salsa::Db,
    file: vlie_salsa::SourceFile,
) -> std::sync::Arc<[u32]> {
    declaration_ptrs(db, file)
        .iter()
        .map(|ptr| ptr.start_in_body().into())
        .collect()
}

/// The syntax containing the source sites of a body, with its own
/// origin. Moving the declaration in the file preserves this green subtree.
// SAFETY: the owned `rowan::GreenNode` contains no Salsa values.
#[salsa::tracked(lru = 128, returns(clone), unsafe(non_salsa_values))]
pub fn body_syntax(db: &dyn vlie_salsa::Db, func: FunctionLoc<'_>) -> Option<rowan::GreenNode> {
    let file = db.lookup_file(func.file(db))?;
    let base = body_base_offset(db, func);
    let root = vlie_parse_queries::queries::full_cst(db, file).cst();
    let body = function_body(db, func);
    let map = &body.source_map;
    let end = map
        .expr_sources()
        .map(|(ptr, _)| ptr.file_range(base).end())
        .chain(
            map.binding_name_ranges_at(base)
                .map(|(_, range)| range.end()),
        )
        .chain(map.implicit_property_name_at(base).map(|range| range.end()))
        .chain(map.implicit_return_anchor_at(base))
        .max()
        .unwrap_or(base);
    let span = rowan::TextRange::new(base, end);
    if !root.text_range().contains_range(span) {
        return None;
    }
    let node = if span.is_empty() {
        vlie_parse_queries::positioning::token_at_offset(&root, base)
            .right_biased()
            .and_then(|token| token.parent())?
    } else {
        match root.covering_element(span) {
            rowan::NodeOrToken::Node(node) => node,
            rowan::NodeOrToken::Token(token) => token.parent()?,
        }
    };
    let anchor = node.ancestors().find(|ancestor| {
        ancestor.text_range().start() == base && !is_leading_decl_part(ancestor.kind())
    })?;
    Some(anchor.green().to_owned())
}

/// Syntax kinds that can share a declaration's start offset as a leading child
/// when a bodyless declaration's span is empty (`end == base`).
fn is_leading_decl_part(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::MODIFIER_LIST
            | SyntaxKind::ANNOTATION
            | SyntaxKind::KT_MODIFIER_LIST
            | SyntaxKind::KT_ANNOTATION
            | SyntaxKind::KT_ANNOTATION_ENTRY
            | SyntaxKind::KT_CONTEXT_RECEIVER_LIST
            | SyntaxKind::PRIMITIVE_TYPE
            | SyntaxKind::CLASS_TYPE
            | SyntaxKind::ARRAY_TYPE
            | SyntaxKind::TYPE_PARAM_LIST
            | SyntaxKind::NAME_REF
            | SyntaxKind::KT_NAME_REF
    )
}

pub(crate) fn set_memo_capacity(db: &mut dyn vlie_salsa::Db, cap: usize) {
    declaration_ptrs::set_lru_capacity(db, cap);
    declaration_starts::set_lru_capacity(db, cap);
    body_syntax::set_lru_capacity(db, cap);
    body_base_offset_value::set_lru_capacity(db, cap);
}

/// The bodies of `file` that no other body declares, but for a Java field's
/// initializer.
fn analyzed_bodies<'db>(
    db: &'db dyn vlie_salsa::Db,
    file: vlie_salsa::SourceFile,
) -> Vec<FunctionLoc<'db>> {
    // Whether a Kotlin class has an initialization to analyze is in its
    // declaration, which the item tree names by its id.
    let nodes = (file.language(db) != Language::Java).then(|| {
        let root = vlie_parse_queries::queries::full_cst(db, file).cst();
        vlie_item_tree::declaration_nodes(&root, file.language(db))
    });
    let mut walk = MemberWalk::new(db, file, nodes.as_deref());
    walk.run();
    walk.out
}

/// The walk over the item tree of a file that lists its bodies.
struct MemberWalk<'a, 'db> {
    db: &'db dyn vlie_salsa::Db,
    file: vlie_salsa::SourceFile,
    java: bool,
    /// Whether to list the initializers of Java fields and enum constants.
    fields: bool,
    /// The file's declarations by [`FileAstId`], which a Kotlin file needs.
    nodes: Option<&'a [SyntaxNode]>,
    out: Vec<FunctionLoc<'db>>,
    /// The declaration of each body, where `nodes` has it.
    sites: Vec<(FunctionLoc<'db>, SyntaxNode)>,
}

impl<'a, 'db> MemberWalk<'a, 'db> {
    fn new(
        db: &'db dyn vlie_salsa::Db,
        file: vlie_salsa::SourceFile,
        nodes: Option<&'a [SyntaxNode]>,
    ) -> Self {
        Self {
            db,
            file,
            java: file.language(db) == Language::Java,
            fields: false,
            nodes,
            out: Vec::new(),
            sites: Vec::new(),
        }
    }

    fn run(&mut self) {
        for (index, item) in item_tree(self.db, self.file).items.iter().enumerate() {
            let loc = ItemLoc::top_level(index as u32);
            match item {
                Item::Class(class) => self.class(class, loc),
                Item::Function(function) => self.member(&loc, 0, function.ast_id),
                Item::Property(property) if !self.java => {
                    if property.has_value() {
                        self.member(&loc, 0, property.ast_id);
                    }
                    self.accessors(property, &loc, 0);
                }
                _ => {}
            }
        }
    }

    fn node(&self, FileAstId(id): FileAstId) -> Option<&'a SyntaxNode> {
        self.nodes?.get(id as usize)
    }

    fn body(&mut self, func: FunctionLoc<'db>, node: Option<SyntaxNode>) {
        self.out.push(func);
        self.sites.extend(node.map(|node| (func, node)));
    }

    fn member(&mut self, loc: &ItemLoc, index: u32, id: FileAstId) {
        let file = self.file.file_id(self.db);
        let func = FunctionLoc::of_member(self.db, file, loc.clone(), index);
        self.body(func, self.node(id).cloned());
    }

    /// The accessors the property at `index` of the class or position `loc`
    /// implements.
    fn accessors(&mut self, property: &PropertyItem, loc: &ItemLoc, index: u32) {
        let (db, file) = (self.db, self.file.file_id(self.db));
        let decl = self.node(property.ast_id);
        for accessor in property.accessors.iter().filter(|a| a.has_body) {
            let kind = match accessor.setter {
                true => SyntaxKind::KT_SETTER,
                false => SyntaxKind::KT_GETTER,
            };
            let node = decl.and_then(|decl| decl.children().find(|c| c.kind() == kind));
            let func = FunctionLoc::accessor(db, file, loc.clone(), index, accessor.setter);
            self.body(func, node);
        }
    }

    fn class(&mut self, root_class: &ClassItem, root_loc: ItemLoc) {
        let (db, file) = (self.db, self.file.file_id(self.db));
        for event in walk_class(root_class, root_loc) {
            match event {
                ClassWalkEvent::EnterClass(class, loc) => {
                    if !self.java {
                        let parts = self.node(class.ast_id).map(class_init_parts);
                        let parts = parts.unwrap_or_default();
                        if !parts.is_empty() {
                            let init = FunctionLoc::class_init(db, file, loc);
                            self.out.push(init);
                            self.sites
                                .extend(parts.into_iter().map(|part| (init, part)));
                        }
                    }
                }
                ClassWalkEvent::Member {
                    loc, index, member, ..
                } => {
                    if member.is_generated() {
                        continue;
                    }
                    match member {
                        // A Kotlin class's initialization runs its `init` blocks.
                        MemberItem::Initializer(_) if !self.java => {}
                        // An initializer block is a body of its own, which javac
                        // attributes and checks like a method's (JLS 8.6, 8.7).
                        MemberItem::Method(f) => self.member(&loc, index, f.ast_id),
                        MemberItem::Constructor(c) => self.member(&loc, index, c.ast_id),
                        MemberItem::Initializer(i) => self.member(&loc, index, i.ast_id),
                        MemberItem::Field(f) if self.fields => self.member(&loc, index, f.ast_id),
                        MemberItem::EnumConstant(c) if !self.java || self.fields => {
                            self.member(&loc, index, c.ast_id);
                        }
                        MemberItem::Property(property) if !self.java => {
                            self.accessors(property, &loc, index);
                        }
                        _ => {}
                    }
                }
                // A Java class that declares no constructor has a default one, a
                // body of its own that calls `super()` (JLS 8.8.9).
                ClassWalkEvent::LeaveClass(_, loc) => {
                    if self.java
                        && vlie_extension_declarations::extensions::has_default_constructor(db, self.file, &loc)
                    {
                        let owner = BodyOwner::DefaultConstructor;
                        self.out
                            .push(FunctionLoc::new(db, file, Some(loc), owner, None));
                    }
                }
            }
        }
    }
}

/// The field initializers of a Java `file` as [`FunctionLoc`]s, one per field
/// of every class at any depth, anonymous and local classes' included: each
/// is a body in an assignment context whose target is the field's type (JLS
/// 8.3.2). A field without an initializer has an empty body. Each enum
/// constant is one too, whose body is the creation that initializes the
/// constant's implicit field (JLS 8.9.3). Empty for a Kotlin file.
pub fn file_field_initializers<'db>(
    db: &'db dyn vlie_salsa::Db,
    file: vlie_salsa::SourceFile,
) -> Vec<FunctionLoc<'db>> {
    if file.language(db) != Language::Java {
        return Vec::new();
    }
    let mut out = member_field_initializers(db, file);
    let mut roots = analyzed_bodies(db, file);
    roots.extend_from_slice(&out);
    out.extend(
        inner_bodies_from(db, roots)
            .into_iter()
            .filter(|func| is_inner_field(db, *func)),
    );
    out
}

/// The bodies of annotation element values of `file` (ADR-0766), one per
/// declaration the item tree declares whose annotations give a value, those
/// on its parameters and in the rest of its header included: each type at
/// any depth, its members, a record's components, a Kotlin top-level
/// declaration, and the package, or the file in Kotlin. A Java annotation
/// element's default value is one too. Inference resolves each in its
/// declaration's scope, so every request that reads a body's resolutions
/// reads these. They hold no diagnostics of their own: the semantic checks
/// of element values report those, so [`file_functions`] doesn't list them.
/// The annotations on what a body declares are part of that body
/// ([`Body::annotation_values`]).
pub fn file_annotation_bodies<'db>(
    db: &'db dyn vlie_salsa::Db,
    file: vlie_salsa::SourceFile,
) -> Vec<FunctionLoc<'db>> {
    let root = vlie_parse_queries::queries::full_cst(db, file).cst();
    let nodes = (file.language(db) != Language::Java)
        .then(|| vlie_item_tree::declaration_nodes(&root, file.language(db)));
    let mut walk = AnnotationWalk::new(db, file, nodes.as_deref());
    walk.run(&root);
    walk.out
}

/// Each body [`file_annotation_bodies`] lists, with the declaration in
/// `root`, the file's syntax tree, whose annotations it holds.
pub fn annotation_sites<'db>(
    db: &'db dyn vlie_salsa::Db,
    file: vlie_salsa::SourceFile,
    root: &SyntaxNode,
) -> Vec<(FunctionLoc<'db>, SyntaxNode)> {
    let nodes = vlie_item_tree::declaration_nodes(root, file.language(db));
    let mut walk = AnnotationWalk::new(db, file, Some(&nodes));
    walk.run(root);
    walk.sites
}

/// Lists the annotation bodies of a file, with their declarations where
/// `nodes` has them.
struct AnnotationWalk<'a, 'db> {
    db: &'db dyn vlie_salsa::Db,
    file: vlie_salsa::SourceFile,
    java: bool,
    /// The file's declarations by [`FileAstId`]. A Kotlin declaration's
    /// annotations are read from its node, which writes them on more than
    /// the item tree keeps them for.
    nodes: Option<&'a [SyntaxNode]>,
    out: Vec<FunctionLoc<'db>>,
    sites: Vec<(FunctionLoc<'db>, SyntaxNode)>,
}

impl<'a, 'db> AnnotationWalk<'a, 'db> {
    fn new(
        db: &'db dyn vlie_salsa::Db,
        file: vlie_salsa::SourceFile,
        nodes: Option<&'a [SyntaxNode]>,
    ) -> Self {
        Self {
            db,
            file,
            java: file.language(db) == Language::Java,
            nodes,
            out: Vec::new(),
            sites: Vec::new(),
        }
    }

    fn run(&mut self, root: &SyntaxNode) {
        let package = if self.java {
            root.children()
                .find(|c| c.kind() == SyntaxKind::PACKAGE_DECL)
                .filter(|package| {
                    package
                        .descendants()
                        .any(|n| n.kind() == SyntaxKind::ANNOTATION_ELEM)
                })
        } else {
            Some(root.clone()).filter(|root| kotlin_gives_values(&on_kotlin(root)))
        };
        if let Some(package) = package {
            self.body(None, Annotated::Package, Some(package));
        }
        // The item tree keeps no annotation of a module.
        let module_values = root
            .children()
            .filter(|c| c.kind() == SyntaxKind::MODULE_DECL)
            .flat_map(|module| modifier_annotations(&module))
            .any(|a| {
                a.syntax()
                    .children()
                    .any(|c| c.kind() == SyntaxKind::ANNOTATION_ELEM)
            });
        for (index, item) in item_tree(self.db, self.file).items.iter().enumerate() {
            let annotated = Annotated::Member(index as u32);
            let (id, java_values) = match item {
                Item::Class(class) => (class.ast_id, gives_values(&class.annotations)),
                Item::Function(function) => (function.ast_id, false),
                Item::Property(property) => (property.ast_id, false),
                Item::TypeAlias(alias) => (alias.ast_id, false),
                Item::Module(module) => (module.ast_id, module_values),
            };
            self.declaration(None, annotated, id, java_values);
            if let Item::Class(class) = item {
                self.class(class, ItemLoc::top_level(index as u32));
            }
        }
    }

    fn body(&mut self, loc: Option<&ItemLoc>, annotated: Annotated, node: Option<SyntaxNode>) {
        let file = self.file.file_id(self.db);
        let func = FunctionLoc::annotations(self.db, file, loc.cloned(), annotated);
        self.out.push(func);
        self.sites.extend(node.map(|node| (func, node)));
    }

    /// Lists the body of the declaration `id` when its annotations give a
    /// value, which `java_values` says of a Java one.
    fn declaration(
        &mut self,
        loc: Option<&ItemLoc>,
        annotated: Annotated,
        FileAstId(id): FileAstId,
        java_values: bool,
    ) {
        let node = self.nodes.and_then(|nodes| nodes.get(id as usize));
        let gives = if self.java {
            java_values
        } else {
            node.is_some_and(|node| kotlin_gives_values(&on_kotlin(node)))
        };
        if gives {
            self.body(loc, annotated, node.cloned());
        }
    }

    fn class(&mut self, root_class: &ClassItem, root_loc: ItemLoc) {
        for event in walk_class(root_class, root_loc) {
            match event {
                ClassWalkEvent::EnterClass(class, loc) => {
                    if self.java && !class.record_components.is_empty() {
                        // The item tree keeps no annotation a component writes without a
                        // modifier list, which is how the parser writes every one, so a
                        // record with components has the body, empty when they give none.
                        let FileAstId(id) = class.ast_id;
                        let node = self.nodes.and_then(|nodes| nodes.get(id as usize)).cloned();
                        self.body(Some(&loc), Annotated::RecordComponents, node);
                    }
                }
                ClassWalkEvent::Member {
                    class,
                    loc,
                    index,
                    member,
                } => {
                    if member.is_generated() {
                        continue;
                    }
                    let (id, java_values) = match member {
                        MemberItem::Method(f) => (
                            f.ast_id,
                            gives_values(&f.annotations)
                                || f.params.iter().any(|p| gives_values(&p.annotations))
                                || f.has_default_value,
                        ),
                        MemberItem::Constructor(c) => (
                            c.ast_id,
                            gives_values(&c.annotations)
                                || c.params.iter().any(|p| gives_values(&p.annotations)),
                        ),
                        MemberItem::Field(f) => (f.ast_id, gives_values(&f.annotations)),
                        MemberItem::EnumConstant(c) => (c.ast_id, gives_values(&c.annotations)),
                        MemberItem::Nested(inner) => {
                            (inner.ast_id, gives_values(&inner.annotations))
                        }
                        MemberItem::Property(p) => (p.ast_id, false),
                        MemberItem::TypeAlias(alias) => (alias.ast_id, false),
                        _ => continue,
                    };
                    // An implicit member has the class's node, whose annotations
                    // are the class's.
                    if id != class.ast_id && !self.is_constructor_property(member, id) {
                        let annotated = Annotated::Member(index);
                        self.declaration(Some(&loc), annotated, id, java_values);
                    }
                }
                ClassWalkEvent::LeaveClass(_, _) => {}
            }
        }
    }

    /// Whether `member` is a property a primary constructor's parameter
    /// declares, whose annotations are the constructor's.
    fn is_constructor_property(&self, member: &MemberItem, FileAstId(id): FileAstId) -> bool {
        matches!(member, MemberItem::Property(_))
            && self
                .nodes
                .and_then(|nodes| nodes.get(id as usize))
                .is_some_and(|node| node.kind() != SyntaxKind::KT_PROPERTY_DECL)
    }
}

fn gives_values(annotations: &[vlie_item_tree::Annotation]) -> bool {
    annotations.iter().any(|a| !a.arguments.is_empty())
}

/// Whether `func` is the initializer of a field of an anonymous or local
/// class.
fn is_inner_field(db: &dyn vlie_salsa::Db, func: FunctionLoc<'_>) -> bool {
    func.inner_step(db)
        .is_some_and(|step| matches!(step.member, InnerMember::Field(_)))
}

/// The bodies of the members of every anonymous and local class reachable from
/// `queue` (the item tree's top-level and member bodies), at any depth: each
/// class a body declares contributes a body per method and constructor, field
/// and initializer block, and each of those is searched for the classes it
/// declares in turn (REQ-9781).
fn inner_bodies_from<'db>(
    db: &'db dyn vlie_salsa::Db,
    mut queue: Vec<FunctionLoc<'db>>,
) -> Vec<FunctionLoc<'db>> {
    // Breadth first, so a body's classes come before the classes theirs
    // declare, each in document order. `queue` starts with the item tree's
    // bodies, and every body after them is an inner one.
    let roots = queue.len();
    let mut next = 0;
    while let Some(&func) = queue.get(next) {
        next += 1;
        let body = function_body(db, func);
        let anonymous =
            (0..body.body.anonymous_classes.len()).map(|i| InnerClass::Anonymous(i as u32));
        let local = (0..body.body.local_classes.len()).map(|i| InnerClass::Local(i as u32));
        for class in anonymous.chain(local) {
            queue.extend(class_member_bodies(db, func, &body.body, class));
        }
    }
    queue.split_off(roots)
}

/// The bodies of the members of `class`, a class `body`, the body of `func`,
/// declares: each method and constructor, field initializer and initializer
/// block, in that order, then a local class's default constructor. An
/// anonymous class's constructor is its creation's selection (JLS 15.9.5.1),
/// which the creating body resolves.
fn class_member_bodies<'db>(
    db: &'db dyn vlie_salsa::Db,
    func: FunctionLoc<'db>,
    body: &Body<'db>,
    class: InnerClass,
) -> Vec<FunctionLoc<'db>> {
    let (methods, bodies, default_constructor): (&[AnonMethodInfo], &InnerBodies, bool) =
        match class {
            InnerClass::Anonymous(i) => match body.anonymous_classes.get(i as usize) {
                Some(c) => (&c.methods, &c.bodies, false),
                None => return Vec::new(),
            },
            InnerClass::Local(i) => match body.local_classes.get(i as usize) {
                Some(c) => (&c.methods, &c.bodies, has_local_default_constructor(c)),
                None => return Vec::new(),
            },
        };
    let mut members: Vec<InnerMember> = bodies
        .sites_at(methods, rowan::TextSize::default())
        .map(|(member, _)| member)
        .collect();
    // The parts of a class's initialization are one body, and so are its
    // annotations.
    members.dedup();
    if default_constructor {
        members.push(InnerMember::DefaultConstructor);
    }
    members
        .into_iter()
        .map(|member| func.child(db, InnerStep { class, member }))
        .collect()
}

/// Whether the local class `class` has the default constructor JLS 8.8.9
/// gives a class that declares none: a class, not an interface, an enum or a
/// record, as [`vlie_extension_declarations::extensions::has_default_constructor`] decides for a
/// member class.
pub(crate) fn has_local_default_constructor(class: &LocalClassInfo) -> bool {
    class.declaration_site.kind == SyntaxKind::CLASS_DECL
        && !class
            .methods
            .iter()
            .any(|m| m.cst_ptr.kind == SyntaxKind::CONSTRUCTOR_DECL)
}

/// Every body inside `class`, a class the body of `func` declares: the
/// bodies of its members and, at any depth, of the members of the classes
/// those declare. A local of `func` that any of them names is one `class`
/// captures (JLS 8.1.3). Member types declared directly inside `class` are
/// sibling entries in `func`'s [`Body::local_classes`] (carrying
/// [`LocalClassInfo::parent_local_index`] or
/// [`LocalClassInfo::parent_anonymous_index`]) and are enumerated under their
/// own [`InnerClass::Local`] indices.
pub fn inner_class_bodies<'db>(
    db: &'db dyn vlie_salsa::Db,
    func: FunctionLoc<'db>,
    class: InnerClass,
) -> Vec<FunctionLoc<'db>> {
    let body = function_body(db, func);
    let mut out = class_member_bodies(db, func, &body.body, class);
    let mut next = 0;
    while let Some(&member) = out.get(next) {
        next += 1;
        let member_body = function_body(db, member);
        let anonymous =
            (0..member_body.body.anonymous_classes.len()).map(|i| InnerClass::Anonymous(i as u32));
        let local = (0..member_body.body.local_classes.len()).map(|i| InnerClass::Local(i as u32));
        for inner in anonymous.chain(local) {
            out.extend(class_member_bodies(db, member, &member_body.body, inner));
        }
    }
    out
}

/// The field initializers and enum constant creations of the classes the
/// item tree of the Java `file` declares, at any depth.
fn member_field_initializers<'db>(
    db: &'db dyn vlie_salsa::Db,
    file: vlie_salsa::SourceFile,
) -> Vec<FunctionLoc<'db>> {
    if file.language(db) != Language::Java {
        return Vec::new();
    }
    let tree = item_tree(db, file);
    let file_id = file.file_id(db);
    let mut out = Vec::new();
    for (top_idx, item) in tree.items.iter().enumerate() {
        let Item::Class(cls) = item else {
            continue;
        };
        for event in walk_class(cls, ItemLoc::top_level(top_idx as u32)) {
            if let ClassWalkEvent::Member {
                loc,
                index,
                member: MemberItem::Field(_) | MemberItem::EnumConstant(_),
                ..
            } = event
            {
                out.push(FunctionLoc::of_member(db, file_id, loc, index));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use vlie_item_tree::queries::item_tree;
    use vlie_parse_queries::SyntaxNode;
    use vlie_salsa::TestDb;
    use vlie_syntax_kind::SyntaxKind;

    use super::{
        DECLARATION_PTRS_BUILDS, DECLARATION_PTRS_VISITS, body_syntax, declaration_node_in_file,
        declaration_ptrs, file_functions,
    };
    use crate::function_body;

    #[test]
    fn declaration_ptrs_recomputes_on_edit() {
        let initial = "class C { void a() {} void b() {} }";
        let (mut db, file) = TestDb::single_java(initial);
        db.seal_workspace();

        DECLARATION_PTRS_BUILDS.with(|c| c.set(0));
        DECLARATION_PTRS_VISITS.with(|c| c.set(0));

        let (first_ptrs, b_id) = {
            let db = db.db();
            let funcs = file_functions(db, file);
            assert!(funcs.len() >= 2);
            for func in funcs {
                let _ = function_body(db, func);
            }
            let ptrs = declaration_ptrs(db, file);
            assert_eq!(DECLARATION_PTRS_BUILDS.with(std::cell::Cell::get), 1);
            assert_eq!(
                DECLARATION_PTRS_VISITS.with(std::cell::Cell::get),
                ptrs.len()
            );
            let root = vlie_parse_queries::queries::full_cst(db, file).cst();
            let tree = item_tree(db, file);
            let vlie_item_tree::Item::Class(cls) = &tree.items[0] else {
                panic!("expected class");
            };
            let vlie_item_tree::MemberItem::Method(b) = &cls.members[1] else {
                panic!("expected method b");
            };
            let node = declaration_node_in_file(db, file, &root, b.ast_id).expect("b node");
            assert_eq!(node.kind(), SyntaxKind::METHOD_DECL);
            assert!(node.text().to_string().contains("b()"));
            (ptrs, b.ast_id)
        };

        // Shifting the declaration updates `declaration_ptrs` and keeps lookup accurate.
        let edited = "    class C { void a() {} void b() {} }";
        db.set_file_text(file, edited);
        let db = db.db();
        for func in file_functions(db, file) {
            let _ = function_body(db, func);
        }
        let second_ptrs = declaration_ptrs(db, file);
        assert_ne!(first_ptrs, second_ptrs);
        assert_eq!(DECLARATION_PTRS_BUILDS.with(std::cell::Cell::get), 2);
        assert_eq!(
            DECLARATION_PTRS_VISITS.with(std::cell::Cell::get),
            2 * second_ptrs.len()
        );
        let root = vlie_parse_queries::queries::full_cst(db, file).cst();
        let node = declaration_node_in_file(db, file, &root, b_id).expect("shifted b node");
        assert_eq!(node.kind(), SyntaxKind::METHOD_DECL);
        assert!(node.text().to_string().contains("b()"));

        // Verify Kotlin `file_annotation_bodies` across all 5 positions
        // (`@file`, top-level fun, class, property, method) reuse a single
        // `declaration_ptrs` build and recompute cleanly on edit.
        let kt_initial = "\
@file:A(1)
annotation class A(val v: Int)
@A(2) fun top() {}
@A(3) class Holder {
    @A(4) val p: Int = 0
    @A(5) fun m() {}
}
";
        let (mut kdb, kfile) = TestDb::single_kotlin(kt_initial);
        kdb.seal_workspace();
        DECLARATION_PTRS_BUILDS.with(|c| c.set(0));
        DECLARATION_PTRS_VISITS.with(|c| c.set(0));
        let collect_vals = |db: &dyn vlie_salsa::Db| -> Vec<i64> {
            super::file_annotation_bodies(db, kfile)
                .into_iter()
                .map(|func| {
                    let body = &function_body(db, func).body;
                    let Some(crate::Expr::Block { stmts, .. }) =
                        body.body_expr.map(|e| &body.exprs[e])
                    else {
                        panic!("annotation body must be a block");
                    };
                    let crate::Stmt::Expr(expr) = body.stmts[stmts[0]] else {
                        panic!("annotation value must be an expr");
                    };
                    match body.exprs[expr] {
                        crate::Expr::Literal(crate::Literal {
                            kind: crate::LiteralKind::Int(n),
                        }) => n,
                        _ => panic!("expected int literal"),
                    }
                })
                .collect()
        };
        {
            let db = kdb.db();
            assert_eq!(collect_vals(db), vec![1, 2, 3, 4, 5]);
            let ptrs = declaration_ptrs(db, kfile);
            assert_eq!(DECLARATION_PTRS_BUILDS.with(std::cell::Cell::get), 1);
            assert_eq!(
                DECLARATION_PTRS_VISITS.with(std::cell::Cell::get),
                ptrs.len()
            );
        }
        let kt_edited = format!("    {kt_initial}");
        kdb.set_file_text(kfile, &kt_edited);
        {
            let db = kdb.db();
            assert_eq!(collect_vals(db), vec![1, 2, 3, 4, 5]);
            let ptrs = declaration_ptrs(db, kfile);
            assert_eq!(DECLARATION_PTRS_BUILDS.with(std::cell::Cell::get), 2);
            assert_eq!(
                DECLARATION_PTRS_VISITS.with(std::cell::Cell::get),
                2 * ptrs.len()
            );
        }
    }

    #[test]
    fn body_syntax_on_annotated_abstract_method_returns_declaration_not_annotation() {
        let java = "\
abstract class C {
    @Deprecated
    abstract void foo();
}
";
        let (mut db, file) = TestDb::single_java(java);
        db.seal_workspace();
        let db = db.db();
        let tree = item_tree(db, file);
        let func = file_functions(db, file)
            .into_iter()
            .find(|f| {
                f.function_item(db, tree)
                    .is_some_and(|item| item.name.as_str() == "foo")
            })
            .expect("abstract method foo");
        let green = body_syntax(db, func).expect("method syntax");
        let node = SyntaxNode::new_root(green);
        assert_eq!(node.kind(), SyntaxKind::METHOD_DECL);
        assert!(node.text().to_string().contains("foo()"));

        let kotlin = "\
abstract class C {
    @Deprecated(\"old\")
    abstract fun foo()
}
";
        let (mut kdb, kfile) = TestDb::single_kotlin(kotlin);
        kdb.seal_workspace();
        let kdb = kdb.db();
        let ktree = item_tree(kdb, kfile);
        let kfunc = file_functions(kdb, kfile)
            .into_iter()
            .find(|f| {
                f.function_item(kdb, ktree)
                    .is_some_and(|item| item.name.as_str() == "foo")
            })
            .expect("abstract kotlin fun foo");
        let kgreen = body_syntax(kdb, kfunc).expect("kotlin method syntax");
        let knode = SyntaxNode::new_root(kgreen);
        assert_eq!(knode.kind(), SyntaxKind::KT_FUN_DECL);
        assert!(knode.text().to_string().contains("fun foo()"));
    }
}
