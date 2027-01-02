// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Semantic analysis — the analysis over the **resolved and typed** model.
//!
//! Where the syntax analysis ([`vlie_parse_queries`]'s `SyntaxCheck`) runs structural
//! rules on the raw tree, the semantic analysis runs rules that need name
//! resolution and/or type information: declaration shape once resolved, override
//! legality, redeclaration, visibility-once-resolved, ambiguity, class-kind
//! semantics, this/super context, and so on. It is the emission backend for the
//! `semantic analysis` cards in the diagnostic reference.
//!
//! Checks are added per-diagnostic as each is implemented and finalized, exactly
//! as the syntax analysis's check registry grew. See
//! `project/research/RES-0600-diagnostic-infra-readiness.md`.

use std::cell::{OnceCell, RefCell};
use std::sync::Arc;

use rowan::{TextRange, TextSize};
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::FunctionLoc;
use vlie_item_tree::TypeRef;
use vlie_name_resolution::FileImportMap;
use vlie_parse_queries::SyntaxNode;
use vlie_runtime::counters::AnalysisPhase;
use vlie_salsa::{Db, SourceFile, TypeId};
use vlie_syntax_kind::SyntaxKind;

pub mod common;

pub use vlie_analysis_symbols::scope_helpers::{
    classes_in_scope, decl_simple_name, enclosing_class_path, header_class_id,
    is_header_type_parameter, is_java_type_decl, kotlin_type_parameter_at, scope_ancestors,
    type_param_owners, type_parameter_declaration, type_parameter_in_scope,
};
use vlie_analysis_symbols::scope_helpers::{
    is_non_capturing_member, own_type_param_names, written_in_header,
};

/// An anonymous class a Java file declares, a constant's class body
/// included.
pub struct AnonymousClass<'db> {
    /// The class.
    pub class: TypeId<'db>,
    /// The body whose expression creates it.
    pub declaring: FunctionLoc<'db>,
    /// The creating expression in that body, when lowering recorded one.
    pub creation: Option<vlie_hir_queries::ExprId<'db>>,
    /// Name for J13008, without copying the whole base type.
    pub base_name: SmolStr,
    /// The new expression or enum constant, local to this query.
    pub declaration: SyntaxNode,
    /// Where javac reports about the class: its body's opening brace or
    /// the enum constant's name.
    pub at: TextRange,
}

/// Indexed anonymous classes of a Java file for a single semantic check pass.
#[derive(Default)]
pub struct AnonymousClasses<'db> {
    ordered: Vec<AnonymousClass<'db>>,
    by_position: FxHashMap<TextRange, usize>,
}

/// The diagnostic range of an anonymous class creation or enum constant body.
pub fn anonymous_class_position(creation: &SyntaxNode) -> Option<TextRange> {
    if creation.kind() == SyntaxKind::ENUM_CONSTANT {
        return creation
            .children()
            .find(|c| c.kind() == SyntaxKind::NAME)
            .map(|n| n.text_range())
            .or_else(|| {
                creation
                    .children_with_tokens()
                    .filter_map(|e| e.into_token())
                    .find(|t| t.kind() == SyntaxKind::IDENT)
                    .map(|t| t.text_range())
            });
    }
    creation
        .children()
        .find(|c| c.kind() == SyntaxKind::CLASS_BODY)?
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| t.kind() == SyntaxKind::L_BRACE)
        .map(|t| t.text_range())
}

fn anonymous_index<'a, 'db>(cx: &'a SemanticContext<'db>) -> &'a AnonymousClasses<'db> {
    use std::collections::hash_map::Entry;
    cx.anonymous.get_or_init(|| {
        let db = cx.db();
        let root = cx.cst_root();
        let mut found = AnonymousClasses::default();
        for &declaring in cx.java_bodies() {
            let body = vlie_hir_queries::function_body(db, declaring);
            if body.body.anonymous_classes.is_empty() {
                continue;
            }
            let mut creations = FxHashMap::default();
            for (expr, value) in body.body.exprs.iter() {
                if let vlie_hir_queries::Expr::NewAnonymous {
                    anonymous_type_id, ..
                } = value
                {
                    creations.entry(*anonymous_type_id).or_insert(expr);
                }
            }
            let base = vlie_hir_queries::body_base_offset(db, declaring);
            for (index, info) in body.body.anonymous_classes.iter().enumerate() {
                let Some(declaration) = info
                    .declaration_site
                    .as_ref()
                    .and_then(|site| site.node_in_file(&root, base))
                else {
                    continue;
                };
                let Some(at) = anonymous_class_position(&declaration) else {
                    continue;
                };
                let Entry::Vacant(slot) = found.by_position.entry(at) else {
                    continue;
                };
                slot.insert(found.ordered.len());
                let class = vlie_hir_queries::anonymous_class_type_id(db, declaring, index as u32);
                let base_name = match info.base_type.unannotated() {
                    TypeRef::Named { name, .. } => SmolStr::new(name.as_str()),
                    _ => SmolStr::default(),
                };
                found.ordered.push(AnonymousClass {
                    class,
                    declaring,
                    creation: creations.get(&class).copied(),
                    base_name,
                    declaration,
                    at,
                });
            }
        }
        found
    })
}

/// Every anonymous declaration once, in the order of its declaring body.
pub fn anonymous_classes<'a, 'db>(cx: &'a SemanticContext<'db>) -> &'a [AnonymousClass<'db>] {
    &anonymous_index(cx).ordered
}

/// The anonymous declaration at diagnostic range `at`, if any.
pub fn anonymous_class_at<'a, 'db>(
    cx: &'a SemanticContext<'db>,
    at: TextRange,
) -> Option<&'a AnonymousClass<'db>> {
    let index = anonymous_index(cx);
    index.ordered.get(*index.by_position.get(&at)?)
}

/// Context handed to every [`SemanticCheck`], exposing the resolved/typed model
/// for the file under analysis.
///
/// Checks run **inside** the semantic diagnostics Salsa query, so — unlike
/// CST checks — they may call tracked queries that read the declaration model
/// (resolution, `TypeDecl`s, the item tree) via the accessors here; results
/// are cached and incremental. A semantic check never reads an expression's
/// inferred type (`vlie_inference_bodies::inference`): a rule that needs one belongs to
/// the HIR tier, whose file checks also receive this context for
/// the declarations they read.
pub struct SemanticContext<'db> {
    db: &'db dyn Db,
    file: SourceFile,
    language: Language,
    /// The class view of the file's compilation (ADR-0620).
    view: vlie_declaration_index::ClassViewKey<'db>,
    /// The type names each block and anonymous class body of the file
    /// declares, read once on the first type reference resolved in a body.
    body_types: OnceCell<BodyTypeScopes>,
    /// Identities and scopes recorded by lowering, shared by checks that
    /// need to cross a Java body boundary.
    body_sites: OnceCell<BodySites<'db>>,
    kotlin_parameter_owners: OnceCell<FxHashMap<TextRange, TypeId<'db>>>,
    /// Java bodies in declaration order, including field initializers.
    java_bodies: OnceCell<Vec<FunctionLoc<'db>>>,
    /// Anonymous declarations for this check pass. No inferred types.
    anonymous: OnceCell<AnonymousClasses<'db>>,
    /// The superclass of each local class and anonymous object read so far,
    /// by its range. Finding one reads the scopes around the declaration,
    /// and so the superclass of every class it is nested in.
    body_supers: RefCell<FxHashMap<TextRange, Option<BodyTypeHead<'db>>>>,
}

pub type StatementScope<'db> = (FunctionLoc<'db>, vlie_hir_queries::ScopeIdx<'db>);

/// HIR pointers are relative to the body that owns them. Index them in
/// file coordinates once so a syntax visitor can look up a declaration
/// or statement without walking all the bodies again.
#[derive(Default)]
pub struct BodySites<'db> {
    pub classes: FxHashMap<(TextRange, SyntaxKind), TypeId<'db>>,
    pub statements: FxHashMap<(TextRange, SyntaxKind), StatementScope<'db>>,
    parameters: FxHashMap<TextRange, TypeId<'db>>,
}

impl<'db> BodySites<'db> {
    fn of(cx: &SemanticContext<'db>) -> Self {
        let db = cx.db();
        let mut sites = Self::default();
        for &func in cx.java_bodies() {
            let body = vlie_hir_queries::function_body(db, func);
            let base = vlie_hir_queries::body_base_offset(db, func);
            let mut record_parameters =
                |class,
                 methods: &[vlie_hir_queries::AnonMethodInfo],
                 bodies: &vlie_hir_queries::InnerBodies| {
                    if !cx.language.is_kotlin() {
                        return;
                    }
                    let methods = (0..).zip(methods).map(|(index, method)| {
                        (
                            vlie_hir_queries::InnerMember::Method(index),
                            &method.cst_ptr,
                        )
                    });
                    let properties = (0..).zip(&bodies.properties).map(|(index, property)| {
                        (
                            vlie_hir_queries::InnerMember::Property(index),
                            &property.cst_ptr,
                        )
                    });
                    for (member, site) in methods.chain(properties) {
                        let child = func.child(db, vlie_hir_queries::InnerStep { class, member });
                        if let Some((_, owner)) =
                            vlie_type_hierarchy::declared_bounds::function_type_params(db, child)
                        {
                            sites.parameters.insert(site.file_range(base), owner);
                        }
                    }
                };
            for (index, info) in body.body.local_classes.iter().enumerate() {
                record_parameters(
                    vlie_hir_queries::InnerClass::Local(index as u32),
                    &info.methods,
                    &info.bodies,
                );
                let site = &info.declaration_site;
                if let Some(tid) =
                    vlie_hir_queries::local_class_type_id(db, &body.body, func, index as u32)
                {
                    sites
                        .classes
                        .entry((site.file_range(base), site.kind()))
                        .or_insert(tid);
                }
            }
            for (index, info) in body.body.anonymous_classes.iter().enumerate() {
                record_parameters(
                    vlie_hir_queries::InnerClass::Anonymous(index as u32),
                    &info.methods,
                    &info.bodies,
                );
                if let Some(site) = &info.declaration_site {
                    let tid = vlie_hir_queries::anonymous_class_type_id(db, func, index as u32);
                    sites
                        .classes
                        .entry((site.file_range(base), site.kind()))
                        .or_insert(tid);
                }
            }
            if cx.language.is_kotlin() {
                for (binding, site) in body.source_map.binding_source_entries() {
                    if let Some(site) = site
                        && site.kind() == SyntaxKind::KT_FUN_DECL
                        && let Some(owner) =
                            vlie_hir_queries::local_function_type_param_owner(db, func, binding)
                    {
                        sites.parameters.insert(site.file_range(base), owner);
                    }
                }
            }
            for (site, stmt) in body.source_map.stmt_sources() {
                if let Some(&scope) = body.scopes.stmt_scopes.get(stmt) {
                    sites
                        .statements
                        .entry((site.file_range(base), site.kind()))
                        .or_insert((func, scope));
                }
            }
        }
        sites
    }
}

/// The classes each block declares and the member types each local or
/// anonymous class body declares, indexed by the scope node's range
/// and kind with their source declaration identities.
#[derive(Default)]
struct BodyTypeScopes {
    declared: FxHashMap<(TextRange, SyntaxKind), Vec<LocalType>>,
}

/// A type a block or a local or anonymous class body declares.
struct LocalType {
    name: SmolStr,
    /// Where its declaration starts.
    at: TextSize,
    kind: SyntaxKind,
    declaration: SyntaxNode,
}

/// A declaration found in a body scope, with an indexed identity when one exists.
#[derive(Clone)]
enum BodyTypeHead<'db> {
    Local(SyntaxNode),
    Indexed(TypeId<'db>),
}

impl BodyTypeScopes {
    fn of(root: &SyntaxNode) -> Self {
        let mut scopes = Self::default();
        for decl in root
            .descendants()
            .filter(|n| vlie_analysis_symbols::navigation::is_type_declaration(n.kind()))
        {
            let Some(scope) = decl.parent().filter(|p| {
                p.kind() == SyntaxKind::BLOCK
                    || common::is_kotlin_local(&decl)
                    || (p.kind() == SyntaxKind::CLASS_BODY
                        && p.ancestors().skip(1).any(|c| {
                            matches!(
                                c.kind(),
                                SyntaxKind::BLOCK
                                    | SyntaxKind::NEW_EXPR
                                    | SyntaxKind::ENUM_CONSTANT
                            )
                        }))
            }) else {
                continue;
            };
            if let Some(name) = vlie_analysis_symbols::navigation::type_name(&decl) {
                scopes
                    .declared
                    .entry((scope.text_range(), scope.kind()))
                    .or_default()
                    .push(LocalType {
                        name,
                        at: decl.text_range().start(),
                        kind: decl.kind(),
                        declaration: decl,
                    });
            }
        }
        scopes
    }

    /// The kind of the first type, of any kind and an annotation interface
    /// included, that `scope` declares named `name` and that starts where
    /// `starts` accepts.
    fn first_named(
        &self,
        scope: &SyntaxNode,
        name: &str,
        starts: impl Fn(TextSize) -> bool,
    ) -> Option<SyntaxKind> {
        self.declared_in(scope)
            .find(|local| local.name == name && starts(local.at))
            .map(|local| local.kind)
    }

    /// The types `scope` declares.
    fn declared_in(&self, scope: &SyntaxNode) -> impl Iterator<Item = &LocalType> + '_ {
        self.declared
            .get(&(scope.text_range(), scope.kind()))
            .into_iter()
            .flatten()
    }
}

impl<'db> SemanticContext<'db> {
    /// The context for analyzing `file`.
    pub fn new(db: &'db dyn Db, file: SourceFile) -> Self {
        SemanticContext {
            db,
            file,
            language: file.language(db),
            view: vlie_declaration_index::ClassViewKey::of_file(db, file.file_id(db)),
            body_types: OnceCell::new(),
            body_sites: OnceCell::new(),
            kotlin_parameter_owners: OnceCell::new(),
            java_bodies: OnceCell::new(),
            anonymous: OnceCell::new(),
            body_supers: RefCell::default(),
        }
    }

    /// The type names the file's blocks and anonymous class bodies declare,
    /// read on first use.
    fn body_types(&self) -> &BodyTypeScopes {
        self.body_types
            .get_or_init(|| BodyTypeScopes::of(&self.cst_root()))
    }

    fn java_bodies(&self) -> &[FunctionLoc<'db>] {
        self.java_bodies.get_or_init(|| {
            let mut bodies = self.functions();
            bodies.extend(vlie_hir_queries::file_field_initializers(
                self.db, self.file,
            ));
            bodies
        })
    }

    pub fn body_sites(&self) -> &BodySites<'db> {
        self.body_sites.get_or_init(|| BodySites::of(self))
    }

    /// Find a source declaration in a scope that has no item-tree entry.
    /// A named member of a local or anonymous class is local to the same
    /// declaration tree, even when it shadows an indexed class.
    pub fn lexical_type_declaration(
        &self,
        node: &SyntaxNode,
        type_ref: &TypeRef,
    ) -> Option<SyntaxNode> {
        let TypeRef::Named {
            qualifier, name, ..
        } = type_ref.unannotated()
        else {
            return None;
        };
        let mut segments = qualifier.iter().chain(std::iter::once(name));
        let BodyTypeHead::Local(head) = self.body_type_head(node, segments.next()?.as_str())?
        else {
            return None;
        };
        segments.try_fold(head, |owner, segment| {
            owner
                .children()
                .find(|body| body.kind() == SyntaxKind::CLASS_BODY)?
                .children()
                .find(|member| {
                    is_java_type_decl(member.kind())
                        && decl_simple_name(member)
                            .is_some_and(|candidate| candidate == segment.as_str())
                })
        })
    }

    fn body_type_head(&self, node: &SyntaxNode, name: &str) -> Option<BodyTypeHead<'db>> {
        if self.language.is_kotlin() {
            return self.kotlin_body_type_head(node, name);
        }
        let scopes = self.body_types();
        let mut child = node.clone();
        for scope in node.ancestors().skip(1) {
            let before = child.text_range().start();
            if let Some(found) = scopes.declared_in(&scope).find(|local| {
                local.name == name
                    && is_java_type_decl(local.kind)
                    && (scope.kind() != SyntaxKind::BLOCK || local.at <= before)
            }) {
                return Some(BodyTypeHead::Local(found.declaration.clone()));
            }
            if scope.kind() == SyntaxKind::NEW_EXPR
                && child.kind() == SyntaxKind::CLASS_BODY
                && let Some(super_tid) = self.anonymous_super(&scope)
                && let Some(member) = vlie_name_resolution::resolve_nested_type_in(
                    self.db, self.view, super_tid, name,
                )
                .type_id()
            {
                return Some(BodyTypeHead::Indexed(member));
            }
            child = scope;
        }
        None
    }

    /// The Kotlin form of [`Self::body_type_head`]. A local class is in scope
    /// from its declaration, its own header included, to the end of the block.
    /// The classes a local class or an anonymous object declares, or its
    /// superclass has, are in scope in all of it but the supertypes and the
    /// other parts of its header. A nearer type parameter hides either.
    fn kotlin_body_type_head(&self, node: &SyntaxNode, name: &str) -> Option<BodyTypeHead<'db>> {
        let mut part = node.clone();
        let mut captures = true;
        for scope in node.ancestors().skip(1) {
            let from = std::mem::replace(&mut part, scope.clone());
            let in_modifiers = scope.kind() != SyntaxKind::KT_FUN_DECL
                && from.kind() == SyntaxKind::KT_MODIFIER_LIST;
            if captures
                && !in_modifiers
                && scope.kind().owns_type_param_list()
                && own_type_param_names(&scope).any(|param| param == name)
            {
                return None;
            }
            captures &=
                !is_non_capturing_member(&scope) && scope.kind() != SyntaxKind::KT_TYPEALIAS_DECL;
            match scope.kind() {
                SyntaxKind::KT_CLASS_BODY => {}
                SyntaxKind::KT_CLASS_DECL
                | SyntaxKind::KT_OBJECT_DECL
                | SyntaxKind::KT_OBJECT_LITERAL => {
                    if !common::is_kotlin_local(&scope) {
                        return None;
                    }
                    if !written_in_header(&scope, &from, node)
                        && from.kind() != SyntaxKind::KT_SUPER_TYPE_LIST
                        && let Some(found) = self.local_class_member(&scope, name)
                    {
                        return Some(found);
                    }
                }
                _ => {
                    let before = from.text_range().start();
                    if let Some(found) = self
                        .body_types()
                        .declared_in(&scope)
                        .filter(|local| local.name == name && local.at <= before)
                        .last()
                    {
                        return Some(BodyTypeHead::Local(found.declaration.clone()));
                    }
                }
            }
        }
        None
    }

    /// The class named `name` that the Kotlin local class or anonymous object
    /// `class` declares, or else has from its superclass. An interface passes
    /// no class on.
    fn local_class_member(&self, class: &SyntaxNode, name: &str) -> Option<BodyTypeHead<'db>> {
        let mut seen = FxHashSet::default();
        let mut class = class.clone();
        while seen.insert(class.text_range()) {
            if let Some(member) = self.declared_by_local_class(&class, name) {
                return Some(BodyTypeHead::Local(member));
            }
            match self.local_superclass(&class)? {
                BodyTypeHead::Local(superclass) => class = superclass,
                BodyTypeHead::Indexed(superclass) => {
                    return self
                        .indexed_class_member(superclass, name)
                        .map(BodyTypeHead::Indexed);
                }
            }
        }
        None
    }

    /// The class named `name` that the body of the Kotlin local class or
    /// anonymous object `class` declares.
    fn declared_by_local_class(&self, class: &SyntaxNode, name: &str) -> Option<SyntaxNode> {
        let body = class
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_CLASS_BODY)?;
        self.body_types()
            .declared_in(&body)
            .find(|member| member.name == name)
            .map(|member| member.declaration.clone())
    }

    /// The class named `name` that a subclass of the indexed `class` has from
    /// it: one it declares and doesn't keep private, or one it inherits.
    fn indexed_class_member(&self, class: TypeId<'db>, name: &str) -> Option<TypeId<'db>> {
        let declared =
            vlie_declaration_index::declared_nested_type_id_in(self.db, self.view, class, name)
                .filter(|&member| {
                    self.type_decl(member).visibility(self.db)
                        != vlie_item_tree::Visibility::Private
                });
        if declared.is_some() {
            return declared;
        }
        let file = self.file.file_id(self.db);
        let scope = vlie_declarations_kotlin::ClassifierScope {
            file,
            enclosing: &[],
            type_params: &[],
            header: None,
            type_parameters: vlie_declaration_index::TypeParameterScope::for_file(self.db, file),
        };
        match vlie_declarations_kotlin::lookup_kotlin_inherited_classifier(
            self.db, scope, class, name,
        )? {
            vlie_declarations_kotlin::ClassifierLookup::Class { type_id, .. } => Some(type_id),
            _ => None,
        }
    }

    /// The superclass that the Kotlin local class or anonymous object `class`
    /// writes, read once for each of them.
    fn local_superclass(&self, class: &SyntaxNode) -> Option<BodyTypeHead<'db>> {
        let at = class.text_range();
        if let Some(known) = self.body_supers.borrow().get(&at) {
            return known.clone();
        }
        let superclass = class
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_SUPER_TYPE_LIST)
            .flat_map(|list| list.children())
            .filter_map(|specifier| {
                specifier
                    .children()
                    .find(|c| c.kind() == SyntaxKind::KT_USER_TYPE)
            })
            .filter_map(|ty| self.kotlin_class_at(&ty, &vlie_item_tree::kotlin_type_ref(&ty)))
            .find(|found| match found {
                BodyTypeHead::Local(declaration) => !declaration
                    .children_with_tokens()
                    .any(|c| c.kind() == SyntaxKind::KT_INTERFACE_KW),
                BodyTypeHead::Indexed(class) => {
                    !self.type_decl(*class).kind(self.db).is_interface_like()
                }
            });
        self.body_supers.borrow_mut().insert(at, superclass.clone());
        superclass
    }

    /// Whether the first name of the Kotlin type `type_ref`, written at
    /// `node`, is that of a class only a body around it has in scope.
    fn starts_in_kotlin_body(&self, node: &SyntaxNode, type_ref: &TypeRef) -> bool {
        let TypeRef::Named {
            qualifier, name, ..
        } = type_ref.unannotated()
        else {
            return false;
        };
        let head = qualifier.first().unwrap_or(name);
        self.language.is_kotlin() && self.kotlin_body_type_head(node, head.as_str()).is_some()
    }

    /// The class that the Kotlin type `type_ref`, written at `node`, names.
    fn kotlin_class_at(&self, node: &SyntaxNode, type_ref: &TypeRef) -> Option<BodyTypeHead<'db>> {
        if let TypeRef::Named {
            qualifier, name, ..
        } = type_ref.unannotated()
        {
            let mut segments = qualifier.iter().chain(std::iter::once(name));
            if let Some(head) = self.kotlin_body_type_head(node, segments.next()?.as_str()) {
                return segments.try_fold(head, |owner, segment| match owner {
                    // A subclass's name doesn't qualify what it inherits.
                    BodyTypeHead::Local(class) => self
                        .declared_by_local_class(&class, segment.as_str())
                        .map(BodyTypeHead::Local),
                    BodyTypeHead::Indexed(class) => {
                        vlie_declaration_index::declared_nested_type_id_in(
                            self.db,
                            self.view,
                            class,
                            segment.as_str(),
                        )
                        .map(BodyTypeHead::Indexed)
                    }
                });
            }
        }
        if kotlin_type_parameter_at(node, type_ref) {
            return None;
        }
        self.resolve_in_class_scope(node, type_ref)
            .map(BodyTypeHead::Indexed)
    }

    /// Whether a local class, record, enum or interface named `name` is
    /// declared before `node`, or around it, in a block enclosing it (JLS
    /// 6.3: its scope runs from its declaration to the end of the block).
    /// Each enclosing block is looked up in the file's index of the types
    /// blocks declare, so the cost is the depth of `node` and never the
    /// statements before it. A nearer type parameter of the name hides a
    /// Kotlin one.
    pub fn local_type_in_scope(&self, node: &SyntaxNode, name: &str) -> bool {
        matches!(
            self.body_type_head(node, name),
            Some(BodyTypeHead::Local(_))
        )
    }

    /// Whether the block `block` declares a class, interface, enum, record or
    /// annotation interface named `name` in a statement before `statement`,
    /// one of its children. Read from the file's index of the types blocks
    /// declare, so the cost never grows with the statements before
    /// `statement`.
    pub fn block_declares_type_before(
        &self,
        block: &SyntaxNode,
        name: &str,
        statement: &SyntaxNode,
    ) -> bool {
        let start = statement.text_range().start();
        self.body_types()
            .first_named(block, name, |at| at < start)
            .is_some()
    }

    /// The kind of the first class, interface, enum, record or annotation
    /// interface named `name` that the block `block` declares in `statement`,
    /// one of its children, or in a statement before it, read from the same
    /// index.
    pub fn block_type_through(
        &self,
        block: &SyntaxNode,
        name: &str,
        statement: &SyntaxNode,
    ) -> Option<SyntaxKind> {
        let start = statement.text_range().start();
        self.body_types().first_named(block, name, |at| at <= start)
    }

    /// The Salsa database.
    pub fn db(&self) -> &'db dyn Db {
        self.db
    }

    /// The file under analysis.
    pub fn file(&self) -> SourceFile {
        self.file
    }

    /// Whether `file`, the file a declaration names as its own, is the file
    /// under analysis. A view of a shared source set's file reads the
    /// declarations of the view that declares them.
    pub fn declares(&self, file: vlie_core::FileId) -> bool {
        vlie_salsa::same_declaring_file(self.db, file, self.file.file_id(self.db))
    }

    /// Whether the check that reports `kind` runs on the file, as
    /// `vlie_salsa::check_enabled` decides it from the configuration and
    /// the file's compilation (ADR-0670).
    pub fn check_enabled(&self, kind: vlie_diagnostics::DiagnosticKind) -> bool {
        vlie_salsa::check_enabled(self.db, self.file.file_id(self.db), kind)
    }

    /// The file's language.
    pub fn language(&self) -> Language {
        self.language
    }

    /// The declaration of `tid` as the file's compilation reads it: a
    /// library class from the copy its classpath gives first (ADR-0571).
    pub fn type_decl(&self, tid: TypeId<'_>) -> std::sync::Arc<vlie_declaration_index::TypeDecl> {
        vlie_declaration_index::type_decl_in(self.db, self.view, tid)
    }

    /// The class view of the file's compilation, which every read of a
    /// library class's shape takes (ADR-0620).
    pub fn view(&self) -> vlie_declaration_index::ClassViewKey<'db> {
        self.view
    }

    /// The function-like declarations of the file (see
    /// [`vlie_hir_queries::file_functions`]).
    pub fn functions(&self) -> Vec<FunctionLoc<'db>> {
        vlie_hir_queries::file_functions(self.db, self.file)
    }

    /// The file's concrete syntax tree root (from `full_cst`), for checks that
    /// need precise CST ranges the diet item tree does not carry.
    pub fn cst_root(&self) -> SyntaxNode {
        vlie_parse_queries::queries::full_cst(self.db, self.file).cst()
    }

    /// The file's import map, for resolving type references to their
    /// declarations.
    pub fn import_map(&self) -> Arc<FileImportMap<'db>> {
        vlie_name_resolution::file_import_map(self.db, self.file)
    }

    /// What the typealias that `type_ref`, written at `node`, names
    /// declares ([`Self::type_alias_loc_at`]).
    pub fn type_alias_at(
        &self,
        node: &SyntaxNode,
        type_ref: &TypeRef,
    ) -> Option<vlie_declarations_kotlin::TypeAliasDecl> {
        let alias = self.type_alias_loc_at(node, type_ref)?;
        vlie_declarations_kotlin::type_alias_decl(self.db, self.file.file_id(self.db), alias)
    }

    /// The typealias `type_ref`, written at `node`, names: `None` when it
    /// names a class or a type parameter, one nearer than the alias
    /// included.
    pub fn type_alias_loc_at(
        &self,
        node: &SyntaxNode,
        type_ref: &TypeRef,
    ) -> Option<vlie_declaration_index::TypeAliasLoc<'db>> {
        if self.starts_in_kotlin_body(node, type_ref) {
            return None;
        }
        self.in_declaration_scope(node, type_ref, |scope| {
            vlie_declarations_kotlin::type_alias_in_declaration_scope(self.db, scope, type_ref)
        })
    }

    /// What the name of the Kotlin type `type_ref`, written at `node`, denotes:
    /// a class, a typealias, more than one of them, or nothing. `None` when it
    /// names a type parameter or is no named type.
    pub fn classifier_at(
        &self,
        node: &SyntaxNode,
        type_ref: &TypeRef,
    ) -> Option<vlie_declarations_kotlin::ClassifierLookup<'db>> {
        if self.starts_in_kotlin_body(node, type_ref) {
            return match self.kotlin_class_at(node, type_ref)? {
                BodyTypeHead::Local(_) => None,
                BodyTypeHead::Indexed(type_id) => {
                    Some(vlie_declarations_kotlin::ClassifierLookup::Class {
                        type_id,
                        via_enclosing: None,
                    })
                }
            };
        }
        self.in_declaration_scope(node, type_ref, |scope| {
            vlie_declarations_kotlin::classifier_in_declaration_scope(self.db, scope, type_ref)
        })
    }

    /// `lookup` in the declaration scope of `node`: its file, the classes
    /// around it, and the class whose header holds it. `None` when `type_ref`
    /// names a Kotlin type parameter.
    fn in_declaration_scope<T>(
        &self,
        node: &SyntaxNode,
        type_ref: &TypeRef,
        lookup: impl FnOnce(vlie_declaration_index::TypeScope<'_, 'db>) -> Option<T>,
    ) -> Option<T> {
        if self.language.is_kotlin() && kotlin_type_parameter_at(node, type_ref) {
            return None;
        }
        let node = &self.indexed_scope(node);
        let imports = self.import_map();
        let enclosing: Vec<_> = self
            .class_at(&imports, node)
            .map(|class| vlie_declarations_kotlin::class_and_enclosing(self.db, class))
            .unwrap_or_default();
        let path = enclosing_class_path(self.db, imports.file, node);
        let header = header_class_id(self.db, &imports, node, &path);
        let scope = header.map_or_else(
            || vlie_declaration_index::TypeScope::in_classes(self.db, imports.file, &enclosing),
            |owner| {
                vlie_declaration_index::TypeScope::for_header(
                    self.db,
                    imports.file,
                    owner,
                    &enclosing,
                    &[],
                )
            },
        );
        lookup(scope)
    }

    /// Resolve a type name **as written at `node`'s position**, honouring the
    /// lexical scope of the enclosing type declarations (JLS §6.5.5.1): a
    /// simple name denotes the innermost enclosing class's member type of that
    /// name, and only when no enclosing class declares or inherits one does it
    /// fall back to the compilation unit's imports and package.
    ///
    /// [`import_map`](Self::import_map) alone carries the *file* scope, so
    /// resolving through it makes a member type invisible: byte-buddy's
    /// `TypeWriter` declares a nested `interface Record`, and
    /// `class ForImplicitField implements Record` resolved to `java.lang.Record`
    /// — a class — reporting a phantom J14009. Any check that resolves a name
    /// the author wrote inside a class body must go through this, not the raw
    /// import map.
    ///
    /// A simple name that denotes a type variable at `node` (`type_name_at`)
    /// names no class, so it resolves to none: `interface Boo<Input> {
    /// Input boo(); }` names no class `Input`. A qualified name whose first
    /// name denotes one names the static member type of the variable's
    /// bounds (JLS 4.9, 6.5.5.2).
    pub fn resolve_type_ref_at(
        &self,
        node: &SyntaxNode,
        type_ref: &TypeRef,
    ) -> Option<TypeId<'db>> {
        if self.language.is_kotlin() {
            return match self.kotlin_class_at(node, type_ref)? {
                BodyTypeHead::Local(_) => None,
                BodyTypeHead::Indexed(class) => Some(class),
            };
        }
        let type_ref = type_ref.unannotated();
        if let TypeRef::Named {
            qualifier, name, ..
        } = type_ref
        {
            let head = qualifier.first().map_or(name.as_str(), |s| s.as_str());
            if let TypeNameAt::TypeVar(var) = type_name_at(self.db, &self.import_map(), node, head)
            {
                let (_, rest) = qualifier.split_first()?;
                return vlie_name_resolution::type_var_member_type(
                    self.db,
                    &self.import_map(),
                    &var.class_path,
                    &var.method_params,
                    &var.bounds,
                    rest,
                    name,
                );
            }
            if is_header_type_parameter(node, head) {
                return None;
            }
            // Local and anonymous scope declarations precede indexed class
            // and import lookup. Local declarations carry their syntax
            // identity, while inherited members retain their TypeId.
            if let Some(found) = self.body_type_head(node, head) {
                let BodyTypeHead::Indexed(head_tid) = found else {
                    return None;
                };
                if qualifier.is_empty() {
                    return Some(head_tid);
                }
                return qualifier[1..].iter().chain(std::iter::once(name)).try_fold(
                    head_tid,
                    |owner, seg| {
                        vlie_name_resolution::resolve_nested_type_in(
                            self.db,
                            self.view,
                            owner,
                            seg.as_str(),
                        )
                        .type_id()
                    },
                );
            }
        }
        self.resolve_in_class_scope(node, type_ref)
    }

    /// Owners of type parameters on declarations collected by the item tree,
    /// including properties without bodies and type aliases.
    fn indexed_kotlin_parameter_owners(&self) -> &FxHashMap<TextRange, TypeId<'db>> {
        use vlie_declaration_index::{ClassWalkEvent, walk_class};
        use vlie_declaration_types::ItemLoc;
        use vlie_item_tree::{Item, MemberItem};

        self.kotlin_parameter_owners.get_or_init(|| {
            let file = self.file.file_id(self.db);
            let tree = vlie_declaration_index::source_declarations(self.db, self.file);
            let nodes = vlie_item_tree::DeclarationNodeTable::new(&self.cst_root(), self.language);
            let mut owners = FxHashMap::default();
            let mut add = |ast_id, name: &str, loc: &ItemLoc, index, alias| {
                if let Some(node) = nodes.get(ast_id) {
                    let owner = if alias {
                        vlie_declaration_index::source_alias_type_param_owner(
                            self.db, file, loc, index, name,
                        )
                    } else {
                        vlie_declaration_index::source_method_type_param_owner(
                            self.db, file, loc, index, name,
                        )
                    };
                    owners.insert(node.text_range(), owner);
                }
            };
            for (index, item) in tree.items.iter().enumerate() {
                let loc = ItemLoc::top_level(index as u32);
                match item {
                    Item::Function(f) if !f.type_params.is_empty() => {
                        add(f.ast_id, f.name.as_str(), &loc, 0, false);
                    }
                    Item::Property(p) if !p.type_params.is_empty() => {
                        add(p.ast_id, p.name.as_str(), &loc, 0, false);
                    }
                    Item::TypeAlias(a) if !a.type_params.is_empty() => {
                        add(a.ast_id, a.name.as_str(), &loc, 0, true);
                    }
                    Item::Class(class) => {
                        for event in walk_class(class, loc) {
                            if let ClassWalkEvent::Member {
                                loc, index, member, ..
                            } = event
                                && !member.is_generated()
                            {
                                match member {
                                    MemberItem::Method(f) if !f.type_params.is_empty() => {
                                        add(f.ast_id, f.name.as_str(), &loc, index, false);
                                    }
                                    MemberItem::Property(p) if !p.type_params.is_empty() => {
                                        add(p.ast_id, p.name.as_str(), &loc, index, false);
                                    }
                                    MemberItem::TypeAlias(a) if !a.type_params.is_empty() => {
                                        add(a.ast_id, a.name.as_str(), &loc, index, true);
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            owners
        })
    }

    /// A complete Kotlin type in the declaration and body scope at `node`.
    /// The signature resolver retains arguments, function signatures, aliases
    /// and type variables. Supply the lexical bindings from this context so
    /// local classes and method parameters keep their HIR identities.
    pub fn resolved_kotlin_type_at(
        &self,
        node: &SyntaxNode,
        type_ref: &TypeRef,
    ) -> vlie_type_model::Type<'db> {
        use vlie_type_hierarchy::type_resolve::{
            BodyTypeName, resolve_type_ref_with_optional_type_params_scoped,
        };
        let imports = self.import_map();
        let class_id = |decl: &SyntaxNode| {
            if common::is_kotlin_local(decl) {
                self.body_sites()
                    .classes
                    .get(&(decl.text_range(), decl.kind()))
                    .copied()
            } else {
                self.class_at(&imports, decl)
            }
        };
        let enclosing = classes_in_scope(node)
            .next()
            .and_then(|decl| class_id(&decl));
        let lookup = |name: &str| {
            let named = TypeRef::named([], vlie_item_tree::Name::new(name));
            if let Some(head) = self.kotlin_body_type_head(node, name) {
                return match head {
                    BodyTypeHead::Indexed(class) => Some(BodyTypeName::Class(class)),
                    BodyTypeHead::Local(decl) => class_id(&decl).map(BodyTypeName::Class),
                };
            }
            for (decl, via) in type_param_owners(node) {
                if matches!(
                    decl.kind(),
                    SyntaxKind::KT_CLASS_DECL | SyntaxKind::KT_OBJECT_DECL
                ) && via.is_some_and(|child| child.kind() == SyntaxKind::KT_MODIFIER_LIST)
                {
                    continue;
                }
                let Some(index) = own_type_param_names(&decl).position(|param| param == name)
                else {
                    continue;
                };
                let owner = if matches!(
                    decl.kind(),
                    SyntaxKind::KT_CLASS_DECL | SyntaxKind::KT_OBJECT_DECL
                ) {
                    class_id(&decl)
                } else {
                    self.indexed_kotlin_parameter_owners()
                        .get(&decl.text_range())
                        .copied()
                        .or_else(|| {
                            self.body_sites()
                                .parameters
                                .get(&decl.text_range())
                                .copied()
                        })
                };
                return Some(match (owner, u16::try_from(index)) {
                    (Some(owner), Ok(index)) => BodyTypeName::TypeVariable { owner, index },
                    _ => BodyTypeName::Unresolved,
                });
            }
            if self.type_alias_loc_at(node, &named).is_some() {
                return None;
            }
            self.resolve_type_ref_at(node, &named)
                .map(BodyTypeName::Class)
        };
        resolve_type_ref_with_optional_type_params_scoped(
            self.db,
            &imports,
            type_ref,
            None,
            enclosing.map(|class| (&[][..], class)),
            Some(&lookup),
        )
    }

    /// `type_ref` as the class scopes around `node` that have a class path,
    /// and then its file, resolve it.
    fn resolve_in_class_scope(&self, node: &SyntaxNode, type_ref: &TypeRef) -> Option<TypeId<'db>> {
        let type_ref = type_ref.unannotated();
        let node = &self.indexed_scope(node);
        let imports = self.import_map();
        let path = enclosing_class_path(self.db, self.file.file_id(self.db), node);
        if let Some(owner) = header_class_id(self.db, &imports, node, &path) {
            return vlie_name_resolution::resolve_supertype_ref(self.db, owner, type_ref);
        }
        vlie_name_resolution::resolve_type_ref_to_id_in_class_scope(
            self.db, &imports, type_ref, &path,
        )
    }

    /// The place whose class path `node` reads names by: what holds the
    /// outermost Kotlin local class or anonymous object around it, as the name
    /// of a local class is on no path, or `node` itself.
    fn indexed_scope(&self, node: &SyntaxNode) -> SyntaxNode {
        if !self.language.is_kotlin() {
            return node.clone();
        }
        node.ancestors()
            .filter(|around| {
                matches!(
                    around.kind(),
                    SyntaxKind::KT_CLASS_DECL
                        | SyntaxKind::KT_OBJECT_DECL
                        | SyntaxKind::KT_OBJECT_LITERAL
                )
            })
            .take_while(common::is_kotlin_local)
            .last()
            .and_then(|outermost| outermost.parent())
            .unwrap_or_else(|| node.clone())
    }

    /// Whether the simple type name `name` written at `node` denotes a type
    /// variable, which no closer type of the name shadows ([`type_name_at`]).
    pub fn names_type_variable(&self, node: &SyntaxNode, name: &str) -> bool {
        matches!(
            type_name_at(self.db, &self.import_map(), node, name),
            TypeNameAt::TypeVar(_)
        )
    }

    /// The innermost named class around `node`.
    pub fn class_at(&self, imports: &FileImportMap<'db>, node: &SyntaxNode) -> Option<TypeId<'db>> {
        let path = enclosing_class_path(self.db, self.file.file_id(self.db), node);
        (!path.is_empty()).then(|| vlie_name_resolution::class_on_path(self.db, imports, &path))
    }

    /// The superclass or interface the anonymous class creation `creation`
    /// names, resolved where it is written.
    fn anonymous_super(&self, creation: &SyntaxNode) -> Option<TypeId<'db>> {
        let written = creation
            .children()
            .find(|c| c.kind() == SyntaxKind::CLASS_TYPE)?;
        self.resolve_type_ref_at(creation, &vlie_item_tree::java_type_ref(&written))
    }

    /// Whether the simple type name `name` written at `node` names two
    /// different member types its innermost enclosing class inherits.
    pub fn member_type_is_ambiguous(&self, node: &SyntaxNode, name: &str) -> bool {
        vlie_name_resolution::enclosing_member_type_is_ambiguous(
            self.db,
            &self.import_map(),
            &enclosing_class_path(self.db, self.file.file_id(self.db), node),
            name,
        )
    }
}

/// Each declaration enclosing `node` that can own a type parameter list,
/// `node` itself included, nearest first, with its child that holds `node`
/// (`None` for `node` itself). Each is counted as `type_param_owners`.
/// Kotlin stops at the first non-capturing member classifier.
///
/// Only these are searched for the type parameters in scope at `node`, so a
/// search costs the depth of `node` and never the width of a block or class
/// body around it: scanning the children of every enclosing node made each
/// What a simple type name denotes in the scopes of the declarations
/// enclosing the place it is written (JLS 6.4.1).
pub enum TypeNameAt {
    /// A type variable.
    TypeVar(TypeVarAt),
    /// A local class a block declares before the name, which has no
    /// item-tree `TypeId`.
    LocalType,
    /// A member type an enclosing class declares or inherits, or no type
    /// an enclosing declaration has, so the class scope and the compilation
    /// unit resolve the name.
    Other,
}

/// The declaration of a type variable a simple type name denotes.
pub struct TypeVarAt {
    /// The parameter declaration in the syntax tree of the current analysis.
    pub declaration: SyntaxNode,
    /// Its bounds, as written.
    pub bounds: Box<[TypeRef]>,
    /// The class path of the declaration that declares it, which its bounds
    /// resolve against.
    pub class_path: Vec<SmolStr>,
    /// The type parameters of the method or constructor that declares it,
    /// itself included; empty for a class's type variable.
    pub method_params: Box<[vlie_item_tree::TypeParam]>,
}

/// Whether `child`, a child of a Java or Kotlin class declaration, is the part
/// of its header its member types are not in scope in: its modifiers, its
/// type parameters and its `extends` and `implements` clauses
/// (JLS 6.3). javac attributes them in an environment without the class's
/// members (`TypeEnter.baseEnv`), and kotlinc resolves a class's annotations
/// outside its body.
pub fn is_class_header_part(child: SyntaxKind) -> bool {
    matches!(
        child,
        SyntaxKind::MODIFIER_LIST
            | SyntaxKind::KT_MODIFIER_LIST
            | SyntaxKind::TYPE_PARAM_LIST
            | SyntaxKind::SUPER_CLASS
            | SyntaxKind::EXTENDS_LIST
            | SyntaxKind::IMPLEMENTS_LIST
            | SyntaxKind::PERMITS_LIST
    )
}

/// What the simple type name `name` written at `node` denotes, reading the
/// declarations enclosing `node` innermost first, as javac's
/// `Resolve.findType` does: a local class a block declares before `node`,
/// a method's or a constructor's type parameter, and in each class, named,
/// local or anonymous, a member type it declares, then its type parameter,
/// then a member type it inherits. The first that has the name shadows
/// every outer one. A class's members are not in scope in its header
/// ([`is_class_header_part`]), and neither its members nor its type
/// parameters are in scope in its modifiers.
///
/// A name written in a class's header is read in javac's base environment
/// of that class (`Env.baseClause`), whose order differs outside it: the
/// members of the class around it come before every type parameter a method
/// or class around it declares, and a type parameter of a class further out
/// before that class's members.
///
/// The class-scope resolution reads the order of a class body along a class
/// path (`vlie_name_resolution::resolve_type_ref_to_id_in_class_scope`); this walk
/// adds the method and constructor type parameters, local and anonymous
/// classes, which no class path reaches. A name no type parameter in scope
/// declares is `Other` without the walk, which only a type variable can
/// change.
pub fn type_name_at<'db>(
    db: &'db dyn Db,
    import_map: &FileImportMap<'db>,
    node: &SyntaxNode,
    name: &str,
) -> TypeNameAt {
    if !type_parameter_in_scope(node, name) {
        return TypeNameAt::Other;
    }
    let mut child = node.clone();
    // Whether a class around `node` was read, and whether `node` is written
    // in the header of the first.
    let mut read_class = false;
    let mut in_base_clause = false;
    for anc in node.ancestors().skip(1) {
        let from = std::mem::replace(&mut child, anc.clone());
        match anc.kind() {
            SyntaxKind::BLOCK => {
                if declares_local_type_before(&anc, &from, name) {
                    return TypeNameAt::LocalType;
                }
            }
            SyntaxKind::METHOD_DECL | SyntaxKind::CONSTRUCTOR_DECL
                if from.kind() != SyntaxKind::MODIFIER_LIST =>
            {
                let params = anc
                    .children()
                    .find(|c| c.kind() == SyntaxKind::TYPE_PARAM_LIST)
                    .map(|list| vlie_item_tree::java_type_params(&list))
                    .unwrap_or_default();
                if let Some(param) = params.iter().find(|tp| tp.name.as_str() == name)
                    && let Some(declaration) = type_parameter_declaration(&anc, name)
                {
                    return TypeNameAt::TypeVar(TypeVarAt {
                        declaration,
                        bounds: param.bounds.clone(),
                        class_path: enclosing_class_path(db, import_map.file, &anc),
                        method_params: params,
                    });
                }
            }
            _ if is_class_scope(&anc) => {
                let in_header = is_class_header_part(from.kind());
                in_base_clause |= in_header && !read_class;
                read_class = true;
                if !in_header && !in_base_clause && declares_member_type(&anc, name) {
                    return TypeNameAt::Other;
                }
                if from.kind() != SyntaxKind::MODIFIER_LIST
                    && let Some(var) = class_type_variable(db, import_map, &anc, name)
                {
                    return TypeNameAt::TypeVar(var);
                }
                if in_header {
                    // The base environment holds the local classes of the
                    // class's own block, and is the environment of the class
                    // around it.
                    if let Some(block) = anc.parent().filter(|p| p.kind() == SyntaxKind::BLOCK)
                        && declares_local_type_before(&block, &anc, name)
                    {
                        return TypeNameAt::LocalType;
                    }
                    if anc
                        .ancestors()
                        .skip(1)
                        .find(is_class_scope)
                        .is_some_and(|around| has_member_type(db, import_map, &around, name))
                    {
                        return TypeNameAt::Other;
                    }
                } else if has_member_type(db, import_map, &anc, name) {
                    return TypeNameAt::Other;
                }
            }
            _ => {}
        }
    }
    TypeNameAt::Other
}

/// Whether `node` is a scope that holds member types: a type declaration, or
/// the body of an anonymous class.
fn is_class_scope(node: &SyntaxNode) -> bool {
    match node.kind() {
        SyntaxKind::CLASS_BODY => node
            .parent()
            .is_some_and(|p| p.kind() == SyntaxKind::NEW_EXPR),
        kind => is_java_type_decl(kind) || kind == SyntaxKind::ANNOTATION_DECL,
    }
}

/// Whether the block `block` declares a local type `name` before its child
/// `from`, or as it.
fn declares_local_type_before(block: &SyntaxNode, from: &SyntaxNode, name: &str) -> bool {
    block.children().any(|stmt| {
        is_java_type_decl(stmt.kind())
            && stmt.text_range().start() <= from.text_range().start()
            && decl_simple_name(&stmt).is_some_and(|n| n == name)
    })
}

/// The type parameter `name` the type declaration `decl` declares.
fn class_type_variable<'db>(
    db: &'db dyn Db,
    import_map: &FileImportMap<'db>,
    decl: &SyntaxNode,
    name: &str,
) -> Option<TypeVarAt> {
    let param = decl
        .children()
        .find(|c| c.kind() == SyntaxKind::TYPE_PARAM_LIST)
        .and_then(|list| {
            vlie_item_tree::java_type_params(&list)
                .into_vec()
                .into_iter()
                .find(|tp| tp.name.as_str() == name)
        })?;
    Some(TypeVarAt {
        declaration: type_parameter_declaration(decl, name)?,
        bounds: param.bounds,
        class_path: enclosing_class_path(db, import_map.file, decl),
        method_params: Box::default(),
    })
}

/// Whether the class scope `class` ([`is_class_scope`]) declares or inherits
/// a member type `name`.
fn has_member_type<'db>(
    db: &'db dyn Db,
    import_map: &FileImportMap<'db>,
    class: &SyntaxNode,
    name: &str,
) -> bool {
    if declares_member_type(class, name) {
        return true;
    }
    // A member type `ty`, a supertype written in the source, offers.
    let offers_member = |ty: SyntaxNode| {
        let view = vlie_declaration_index::ClassViewKey::of_file(db, import_map.file);
        vlie_name_resolution::resolve_type_ref_to_id_in_class_scope(
            db,
            import_map,
            &vlie_item_tree::java_type_ref(&ty),
            &enclosing_class_path(db, import_map.file, &ty),
        )
        .and_then(|super_tid| {
            vlie_name_resolution::resolve_nested_type_in(db, view, super_tid, name).type_id()
        })
        .is_some()
    };
    let Some(parent) = class.parent() else {
        return false;
    };
    // The class an anonymous class extends or implements.
    if class.kind() == SyntaxKind::CLASS_BODY {
        return parent
            .children()
            .find(|c| c.kind() == SyntaxKind::CLASS_TYPE)
            .is_some_and(offers_member);
    }
    // A local class has no item-tree entry, so its supertypes are read as it
    // writes them.
    if parent.kind() == SyntaxKind::BLOCK {
        return class
            .children()
            .filter(|c| {
                matches!(
                    c.kind(),
                    SyntaxKind::SUPER_CLASS
                        | SyntaxKind::EXTENDS_LIST
                        | SyntaxKind::IMPLEMENTS_LIST
                )
            })
            .flat_map(|clause| clause.children())
            .filter(|c| c.kind() == SyntaxKind::CLASS_TYPE)
            .any(offers_member);
    }
    vlie_name_resolution::class_inherits_member_type(
        db,
        import_map,
        &enclosing_class_path(db, import_map.file, class),
        name,
    )
}

/// Whether the class scope `class` ([`is_class_scope`]) declares a member type
/// `name`.
fn declares_member_type(class: &SyntaxNode, name: &str) -> bool {
    let body = if class.kind() == SyntaxKind::CLASS_BODY {
        Some(class.clone())
    } else {
        class
            .children()
            .find(|c| matches!(c.kind(), SyntaxKind::CLASS_BODY | SyntaxKind::ENUM_BODY))
    };
    body.into_iter()
        .flat_map(|body| body.children())
        .any(|member| {
            (is_java_type_decl(member.kind()) || member.kind() == SyntaxKind::ANNOTATION_DECL)
                && decl_simple_name(&member).is_some_and(|n| n == name)
        })
}

/// The erasure of the type a Java declaration with a type child declares,
/// resolved where it is written (JLS 4.6): a class as its binary name, a
/// primitive as its keyword, a type variable as the erasure of its leftmost
/// bound (or `Object`), and an array as the erasure of its element with `[]`
/// per dimension. `None` when a type cannot be resolved.
pub fn declared_erasure(cx: &SemanticContext<'_>, declaration: &SyntaxNode) -> Option<String> {
    let mut node = declaration.children().find(|c| {
        matches!(
            c.kind(),
            SyntaxKind::PRIMITIVE_TYPE | SyntaxKind::CLASS_TYPE | SyntaxKind::ARRAY_TYPE
        )
    })?;
    let mut ty = vlie_item_tree::java_type_ref(&node);
    ty = vlie_item_tree::java_variable_arity(&ty, declaration).unwrap_or(ty);
    ty = vlie_item_tree::java_trailing_dimensions(ty, declaration);
    let import_map = cx.import_map();
    let mut dimensions = 0;
    let mut seen = rustc_hash::FxHashSet::default();
    let erasure = loop {
        let mut element = ty.unannotated();
        while let TypeRef::Array { element: inner, .. } = element {
            dimensions += 1;
            element = inner.unannotated();
        }
        match element {
            TypeRef::Primitive(primitive) => break format!("{primitive:?}").to_ascii_lowercase(),
            TypeRef::Named {
                qualifier, name, ..
            } => {
                if qualifier.is_empty()
                    && let TypeNameAt::TypeVar(var) =
                        type_name_at(cx.db(), &import_map, &node, name.as_str())
                {
                    if !seen.insert(var.declaration.text_range()) {
                        return None;
                    }
                    let Some(bounds) = var
                        .declaration
                        .children()
                        .find(|c| c.kind() == SyntaxKind::TYPE_BOUND)
                    else {
                        break "java.lang.Object".to_owned();
                    };
                    node = bounds.children().find(|c| {
                        matches!(
                            c.kind(),
                            SyntaxKind::PRIMITIVE_TYPE
                                | SyntaxKind::CLASS_TYPE
                                | SyntaxKind::ARRAY_TYPE
                        )
                    })?;
                    ty = vlie_item_tree::java_type_ref(&node);
                    continue;
                }
                let fqn = cx.resolve_type_ref_at(&node, element)?.fqn(cx.db());
                let class = fqn.class_path.join("$");
                break if fqn.package.is_empty() {
                    class
                } else {
                    format!("{}.{}", fqn.package, class)
                };
            }
            _ => return None,
        }
    };
    Some(format!("{erasure}{}", "[]".repeat(dimensions)))
}

/// Registration handle for a semantic rule.
///
/// A `SemanticCheck` is a stateless, `'static` factory kept in the per-language
/// registry. For each file traversal it mints a fresh [`SemanticVisitor`] that
/// carries whatever per-file state the rule needs (counters, seen-sets, …). This
/// separation is what lets hundreds of rules share **one** pre-order walk: the
/// driver ([`run_semantic_checks`]) instantiates every applicable visitor once,
/// indexes them by the node kinds they care about, and dispatches each node to
/// exactly the interested visitors.
///
/// Implementations must be `Send + Sync` — the registry is shared across Salsa
/// snapshots. The visitor itself has no such bound; it lives for one traversal.
pub trait SemanticCheck: Send + Sync {
    /// Stable name for this check (used in test output and logs).
    fn name(&self) -> &'static str;

    /// The diagnostics this check reports, never none. They also decide
    /// whether it runs on a file: the driver makes no visitor for a check
    /// whose every code is configurable and turned off there, so it costs
    /// nothing (REQ-3915), and a check that also reports a code
    /// configuration can't turn off always runs.
    ///
    /// The driver raises each code's execution counter once per node it hands
    /// the visitor (REQ-3916). A configurable code is the exception: the
    /// visitor raises its counter itself, after configuration lets it run, so
    /// a check that is off counts zero (REQ-3915).
    fn codes(&self) -> &'static [DiagnosticKind];

    /// Create a fresh visitor for one file traversal.
    ///
    /// Called once per analyzed file. Stateless rules return a zero-sized
    /// visitor (no allocation); group-reasoning rules return one seeded with
    /// empty accumulators.
    fn visitor(&self) -> Box<dyn SemanticVisitor>;
}

/// A per-traversal instance of a semantic rule.
///
/// The driver performs a single pre-order walk of the CST and calls [`visit`]
/// on this visitor for every node whose kind is in [`interested_kinds`], then
/// calls [`finish`] once at the end. Node-at-a-time rules do all their work in
/// [`visit`]; rules that must reason over a *set* of nodes (redeclaration,
/// duplicate members, unused imports, …) accumulate in `self` during [`visit`]
/// and emit from [`finish`].
///
/// [`visit`]: SemanticVisitor::visit
/// [`interested_kinds`]: SemanticVisitor::interested_kinds
/// [`finish`]: SemanticVisitor::finish
pub trait SemanticVisitor {
    /// Node kinds this visitor inspects.
    ///
    /// An empty slice means "every node" (the universal hot path) — avoid it
    /// unless the rule genuinely inspects many unrelated kinds.
    fn interested_kinds(&self) -> &'static [SyntaxKind];

    /// Visit one node from the shared pre-order traversal, appending any
    /// diagnostics to `out`.
    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>);

    /// Flush any diagnostics that depend on the full set of visited nodes.
    ///
    /// Called once after the walk completes. The default does nothing — only
    /// group-reasoning rules override it.
    fn finish(&mut self, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let _ = (cx, out);
    }
}

/// Whether a semantic or HIR check that reports `codes` runs on `file`: the
/// driver makes no visitor for a check whose every code is configurable and
/// turned off there, so it costs nothing (REQ-3915), and a check that also
/// reports a code configuration can't turn off always runs, as
/// `vlie_salsa::check_enabled` passes such a code.
///
/// A check reports at least one code; one with none could never be turned
/// off, so the registries' tests reject it.
pub fn gate_open(db: &dyn Db, file: vlie_core::FileId, codes: &[DiagnosticKind]) -> bool {
    debug_assert!(!codes.is_empty(), "a check reports at least one code");
    codes
        .iter()
        .any(|&kind| vlie_salsa::check_enabled(db, file, kind))
}

/// Kind-indexed dispatch plan for one traversal.
///
/// `by_kind[k]` holds the indices of visitors interested in `SyntaxKind` `k`;
/// `universal` holds visitors interested in every node. Indices point into the
/// driver's `visitors` vec so a node dispatch never conflicts with the mutable
/// borrow of the visitor it invokes.
struct Dispatch {
    universal: Vec<usize>,
    by_kind: Vec<Vec<usize>>,
}

impl Dispatch {
    fn build(visitors: &[Box<dyn SemanticVisitor>]) -> Self {
        let max_kind = visitors
            .iter()
            .flat_map(|v| v.interested_kinds())
            .map(|kind| *kind as usize)
            .max();
        let mut dispatch = Dispatch {
            universal: Vec::new(),
            by_kind: max_kind
                .map(|max| vec![Vec::new(); max + 1])
                .unwrap_or_default(),
        };
        for (i, v) in visitors.iter().enumerate() {
            let kinds = v.interested_kinds();
            if kinds.is_empty() {
                dispatch.universal.push(i);
            } else {
                for kind in kinds {
                    dispatch.by_kind[*kind as usize].push(i);
                }
            }
        }
        dispatch
    }
}

/// Run the enabled checks from `all_checks` over a single pre-order CST walk
/// of `file`.
pub fn run_semantic_checks(
    db: &dyn Db,
    file: SourceFile,
    all_checks: &[Box<dyn SemanticCheck>],
) -> Arc<[Diagnostic]> {
    let checks: Vec<&dyn SemanticCheck> = all_checks
        .iter()
        .map(Box::as_ref)
        .filter(|check| gate_open(db, file.file_id(db), check.codes()))
        .collect();
    if checks.is_empty() {
        return Arc::from([]);
    }

    let mut visitors: Vec<Box<dyn SemanticVisitor>> =
        checks.iter().map(|check| check.visitor()).collect();

    let _span = vlie_runtime::phase_spans::enter(AnalysisPhase::SemanticChecks);
    vlie_analysis_symbols::counters::SEMANTIC_FILES.incr();
    let cx = SemanticContext::new(db, file);
    let dispatch = Dispatch::build(&visitors);

    let mut out = Vec::new();
    // Counted locally and added once, so the walk raises no shared counter
    // per node.
    let mut visits = vec![0u64; visitors.len()];
    for node in cx.cst_root().descendants() {
        for &i in &dispatch.universal {
            visits[i] += 1;
            let before = out.len();
            visitors[i].visit(&node, &cx, &mut out);
            debug_assert_declared(checks[i], &out, before);
        }
        if let Some(indices) = dispatch.by_kind.get(node.kind() as usize) {
            for &i in indices {
                visits[i] += 1;
                let before = out.len();
                visitors[i].visit(&node, &cx, &mut out);
                debug_assert_declared(checks[i], &out, before);
            }
        }
    }
    for (check, visitor) in checks.iter().zip(visitors.iter_mut()) {
        let before = out.len();
        visitor.finish(&cx, &mut out);
        debug_assert_declared(*check, &out, before);
    }
    vlie_analysis_symbols::counters::SEMANTIC_VISITS.add(visits.iter().sum());
    for (check, &count) in checks.iter().zip(&visits) {
        vlie_runtime::counters::record_stage(check.codes(), count);
    }

    Arc::from(out)
}

/// [`vlie_diagnostics::debug_assert_declared_codes`] for the diagnostics `check`
/// added to `out` in one visit, those from `before` on.
fn debug_assert_declared(check: &dyn SemanticCheck, out: &[Diagnostic], before: usize) {
    vlie_diagnostics::debug_assert_declared_codes(
        check.name(),
        check.codes(),
        out.get(before..).unwrap_or_default(),
    );
}
