// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Semantic analysis — the analysis over the **resolved and typed** model.
//!
//! Where the syntax analysis ([`vlie_parser`]'s `SyntaxCheck`) runs structural
//! rules on the raw tree, the semantic analysis runs rules that need name
//! resolution and/or type information: declaration shape once resolved, override
//! legality, redeclaration, visibility-once-resolved, ambiguity, class-kind
//! semantics, this/super context, and so on. It is the emission backend for the
//! `semantic analysis` cards in the diagnostic reference.
//!
//! Checks are added per-diagnostic as each is implemented and finalized, exactly
//! as the syntax analysis's check registry grew. See
//! `project/research/RES-0600-diagnostic-infra-readiness.md`.

use std::cell::OnceCell;
use std::sync::Arc;

use rowan::{TextRange, TextSize};
use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_common::counters::AnalysisPhase;
use vlie_common::{Diagnostic, DiagnosticKind, Language, SyntaxKind};
use vlie_def::TypeRef;
use vlie_hir::FunctionLoc;
use vlie_parser::SyntaxNode;
use vlie_resolve::FileImportMap;
use vlie_salsa::{Db, SourceFile, TypeId};

pub(crate) mod common;
pub(crate) mod java;
pub(crate) mod kotlin;

/// Context handed to every [`SemanticCheck`], exposing the resolved/typed model
/// for the file under analysis.
///
/// Checks run **inside** the [`semantic_diagnostics`] Salsa query, so — unlike
/// CST checks — they may call tracked queries that read the declaration model
/// (resolution, `TypeDecl`s, the item tree) via the accessors here; results
/// are cached and incremental. A semantic check never reads an expression's
/// inferred type (`vlie_infer::inference`): a rule that needs one belongs to
/// the [HIR tier](crate::hir), whose file checks also receive this context for
/// the declarations they read.
pub struct SemanticContext<'db> {
    db: &'db dyn Db,
    file: SourceFile,
    language: Language,
    /// The class view of the file's compilation (ADR-0620).
    view: vlie_def::ClassViewKey<'db>,
    /// The type names each block and anonymous class body of the file
    /// declares, read once on the first type reference resolved in a body.
    body_types: OnceCell<BodyTypeScopes>,
    /// Identities and scopes recorded by lowering, shared by checks that
    /// need to cross a Java body boundary.
    body_sites: OnceCell<BodySites<'db>>,
    /// Java bodies in declaration order, including field initializers.
    java_bodies: OnceCell<Vec<FunctionLoc<'db>>>,
    /// Anonymous declarations for this check pass. No inferred types.
    anonymous: OnceCell<java::inheritance::AnonymousClasses<'db>>,
}

type StatementScope<'db> = (FunctionLoc<'db>, vlie_hir::ScopeIdx<'db>);

/// HIR pointers are relative to the body that owns them. Index them in
/// file coordinates once so a syntax visitor can look up a declaration
/// or statement without walking all the bodies again.
#[derive(Default)]
struct BodySites<'db> {
    classes: FxHashMap<(TextRange, SyntaxKind), TypeId<'db>>,
    statements: FxHashMap<(TextRange, SyntaxKind), StatementScope<'db>>,
}

impl<'db> BodySites<'db> {
    fn of(cx: &SemanticContext<'db>) -> Self {
        let db = cx.db();
        let mut sites = Self::default();
        for &func in cx.java_bodies() {
            let body = vlie_hir::function_body(db, func);
            let base = vlie_hir::body_base_offset(db, func);
            for (index, info) in body.body.local_classes.iter().enumerate() {
                let site = &info.declaration_site;
                if let Some(tid) = vlie_hir::local_class_type_id(db, &body.body, func, index as u32)
                {
                    sites
                        .classes
                        .entry((site.file_range(base), site.kind()))
                        .or_insert(tid);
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
enum BodyTypeHead<'db> {
    Local(SyntaxNode),
    Indexed(TypeId<'db>),
}

impl BodyTypeScopes {
    fn of(root: &SyntaxNode) -> Self {
        let mut scopes = Self::default();
        for decl in root
            .descendants()
            .filter(|n| is_java_type_decl(n.kind()) || n.kind() == SyntaxKind::ANNOTATION_DECL)
        {
            let Some(scope) = decl.parent().filter(|p| {
                p.kind() == SyntaxKind::BLOCK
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
            if let Some(name) = decl_simple_name(&decl) {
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

/// Whether `kind` is a Java class, interface, enum or record declaration.
pub(crate) fn is_java_type_decl(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::CLASS_DECL
            | SyntaxKind::INTERFACE_DECL
            | SyntaxKind::ENUM_DECL
            | SyntaxKind::RECORD_DECL
    )
}

impl<'db> SemanticContext<'db> {
    /// The context for analyzing `file`.
    pub(crate) fn new(db: &'db dyn Db, file: SourceFile) -> Self {
        SemanticContext {
            db,
            file,
            language: file.language(db),
            view: vlie_def::ClassViewKey::of_file(db, file.file_id(db)),
            body_types: OnceCell::new(),
            body_sites: OnceCell::new(),
            java_bodies: OnceCell::new(),
            anonymous: OnceCell::new(),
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
            bodies.extend(vlie_hir::file_field_initializers(self.db, self.file));
            bodies
        })
    }

    fn body_sites(&self) -> &BodySites<'db> {
        self.body_sites.get_or_init(|| BodySites::of(self))
    }

    /// Find a source declaration in a scope that has no item-tree entry.
    /// A named member of a local or anonymous class is local to the same
    /// declaration tree, even when it shadows an indexed class.
    pub(crate) fn lexical_type_declaration(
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
                && let Some(member) =
                    vlie_resolve::resolve_nested_type_in(self.db, self.view, super_tid, name)
                        .type_id()
            {
                return Some(BodyTypeHead::Indexed(member));
            }
            child = scope;
        }
        None
    }

    /// Whether a local class, record, enum or interface named `name` is
    /// declared before `node`, or around it, in a block enclosing it (JLS
    /// 6.3: its scope runs from its declaration to the end of the block).
    /// Each enclosing block is looked up in the file's index of the types
    /// blocks declare, so the cost is the depth of `node` and never the
    /// statements before it.
    pub(crate) fn local_type_in_scope(&self, node: &SyntaxNode, name: &str) -> bool {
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
    pub(crate) fn block_declares_type_before(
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
    pub(crate) fn block_type_through(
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

    /// The resolved uses in a workspace file, including its documentation
    /// links. Reading this index forces only that file's reference extraction
    /// and its resolution dependencies.
    pub fn reference_index(&self, file: SourceFile) -> Arc<crate::references::FileReferences<'db>> {
        crate::references::file_references(self.db, file)
    }

    /// Whether `file`, the file a declaration names as its own, is the file
    /// under analysis. A view of a shared source set's file reads the
    /// declarations of the view that declares them.
    pub fn declares(&self, file: vlie_common::FileId) -> bool {
        vlie_salsa::same_declaring_file(self.db, file, self.file.file_id(self.db))
    }

    /// Whether the check that reports `kind` runs on the file, as
    /// `vlie_salsa::check_enabled` decides it from the configuration and
    /// the file's compilation (ADR-0670).
    pub fn check_enabled(&self, kind: vlie_common::DiagnosticKind) -> bool {
        vlie_salsa::check_enabled(self.db, self.file.file_id(self.db), kind)
    }

    /// The file's language.
    pub fn language(&self) -> Language {
        self.language
    }

    /// The declaration of `tid` as the file's compilation reads it: a
    /// library class from the copy its classpath gives first (ADR-0571).
    pub fn type_decl(&self, tid: TypeId<'_>) -> std::sync::Arc<vlie_def::TypeDecl> {
        vlie_def::type_decl_in(self.db, self.view, tid)
    }

    /// The class view of the file's compilation, which every read of a
    /// library class's shape takes (ADR-0620).
    pub fn view(&self) -> vlie_def::ClassViewKey<'db> {
        self.view
    }

    /// The function-like declarations of the file (see
    /// [`vlie_hir::file_functions`]).
    pub fn functions(&self) -> Vec<FunctionLoc<'db>> {
        vlie_hir::file_functions(self.db, self.file)
    }

    /// The file's concrete syntax tree root (from `full_cst`), for checks that
    /// need precise CST ranges the diet item tree does not carry.
    pub fn cst_root(&self) -> SyntaxNode {
        vlie_parser::queries::full_cst(self.db, self.file).cst()
    }

    /// The file's import map, for resolving type references to their
    /// declarations.
    pub fn import_map(&self) -> Arc<FileImportMap<'db>> {
        vlie_resolve::file_import_map(self.db, self.file)
    }

    /// What the typealias that `type_ref`, written at `node`, names
    /// declares ([`Self::type_alias_loc_at`]).
    pub fn type_alias_at(
        &self,
        node: &SyntaxNode,
        type_ref: &TypeRef,
    ) -> Option<vlie_def::TypeAliasDecl> {
        let alias = self.type_alias_loc_at(node, type_ref)?;
        vlie_def::type_alias_decl(self.db, self.file.file_id(self.db), alias)
    }

    /// The typealias `type_ref`, written at `node`, names: `None` when it
    /// names a class or a type parameter, one nearer than the alias
    /// included.
    pub fn type_alias_loc_at(
        &self,
        node: &SyntaxNode,
        type_ref: &TypeRef,
    ) -> Option<vlie_def::TypeAliasLoc<'db>> {
        self.in_declaration_scope(node, type_ref, |scope| {
            vlie_def::type_alias_in_declaration_scope(self.db, scope, type_ref)
        })
    }

    /// What the name of the Kotlin type `type_ref`, written at `node`, denotes:
    /// a class, a typealias, more than one of them, or nothing. `None` when it
    /// names a type parameter or is no named type.
    pub fn classifier_at(
        &self,
        node: &SyntaxNode,
        type_ref: &TypeRef,
    ) -> Option<vlie_def::ClassifierLookup<'db>> {
        self.in_declaration_scope(node, type_ref, |scope| {
            vlie_def::classifier_in_declaration_scope(self.db, scope, type_ref)
        })
    }

    /// `lookup` in the declaration scope of `node`: its file, the classes
    /// around it, and the class whose header holds it. `None` when `type_ref`
    /// names a Kotlin type parameter.
    fn in_declaration_scope<T>(
        &self,
        node: &SyntaxNode,
        type_ref: &TypeRef,
        lookup: impl FnOnce(vlie_def::TypeScope<'_, 'db>) -> Option<T>,
    ) -> Option<T> {
        if self.language.is_kotlin() && kotlin_type_parameter_at(node, type_ref) {
            return None;
        }
        let imports = self.import_map();
        let enclosing: Vec<_> = self
            .class_at(&imports, node)
            .map(|class| vlie_def::class_and_enclosing(self.db, class))
            .unwrap_or_default();
        let path = enclosing_class_path(self.db, imports.file, node);
        let header = header_class_id(self.db, &imports, node, &path);
        let scope = header.map_or_else(
            || vlie_def::TypeScope::in_classes(self.db, imports.file, &enclosing),
            |owner| vlie_def::TypeScope::for_header(self.db, imports.file, owner, &enclosing, &[]),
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
        if self.language.is_kotlin() && kotlin_type_parameter_at(node, type_ref) {
            return None;
        }
        let type_ref = type_ref.unannotated();
        if let TypeRef::Named {
            qualifier, name, ..
        } = type_ref
            && !self.language.is_kotlin()
        {
            let head = qualifier.first().map_or(name.as_str(), |s| s.as_str());
            if let TypeNameAt::TypeVar(var) = type_name_at(self.db, &self.import_map(), node, head)
            {
                let (_, rest) = qualifier.split_first()?;
                return vlie_resolve::type_var_member_type(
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
                        vlie_resolve::resolve_nested_type_in(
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
        let imports = self.import_map();
        let path = enclosing_class_path(self.db, self.file.file_id(self.db), node);
        if let Some(owner) = header_class_id(self.db, &imports, node, &path) {
            return vlie_resolve::resolve_supertype_ref(self.db, owner, type_ref);
        }
        vlie_resolve::resolve_type_ref_to_id_in_class_scope(self.db, &imports, type_ref, &path)
    }

    /// Whether the simple type name `name` written at `node` denotes a type
    /// variable, which no closer type of the name shadows ([`type_name_at`]).
    pub(crate) fn names_type_variable(&self, node: &SyntaxNode, name: &str) -> bool {
        matches!(
            type_name_at(self.db, &self.import_map(), node, name),
            TypeNameAt::TypeVar(_)
        )
    }

    /// The innermost named class around `node`.
    pub(crate) fn class_at(
        &self,
        imports: &FileImportMap<'db>,
        node: &SyntaxNode,
    ) -> Option<TypeId<'db>> {
        let path = enclosing_class_path(self.db, self.file.file_id(self.db), node);
        (!path.is_empty()).then(|| vlie_resolve::class_on_path(self.db, imports, &path))
    }

    /// The superclass or interface the anonymous class creation `creation`
    /// names, resolved where it is written.
    fn anonymous_super(&self, creation: &SyntaxNode) -> Option<TypeId<'db>> {
        let written = creation
            .children()
            .find(|c| c.kind() == SyntaxKind::CLASS_TYPE)?;
        self.resolve_type_ref_at(creation, &vlie_def::java_type_ref(&written))
    }

    /// Whether the simple type name `name` written at `node` names two
    /// different member types its innermost enclosing class inherits.
    pub fn member_type_is_ambiguous(&self, node: &SyntaxNode, name: &str) -> bool {
        vlie_resolve::enclosing_member_type_is_ambiguous(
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
/// type reference cost the length of its block, and a long body quadratic.
pub(crate) fn type_param_owners(
    node: &SyntaxNode,
) -> impl Iterator<Item = (SyntaxNode, Option<SyntaxNode>)> {
    let mut from: Option<SyntaxNode> = None;
    let mut beyond_scope = false;
    node.ancestors()
        .scan((), move |_, decl| {
            if beyond_scope {
                return None;
            }
            beyond_scope = kotlin::type_parameters::is_non_capturing_member(&decl);
            let via = from.replace(decl.clone());
            Some((decl, via))
        })
        .filter(|(decl, _)| decl.kind().owns_type_param_list())
        .inspect(|_| crate::counters::TYPE_PARAM_OWNERS.incr())
}

/// Whether a declaration enclosing `node`, a class, interface, record,
/// method or constructor, declares a type parameter `name` whose scope holds
/// `node`: the declaration's type parameters, signature and body, and never
/// its own modifiers, which come before its type parameters (JLS 6.3).
pub(crate) fn type_parameter_in_scope(node: &SyntaxNode, name: &str) -> bool {
    type_param_owners(node).any(|(decl, via)| {
        let in_modifiers = via
            .as_ref()
            .is_some_and(|f| f.kind() == SyntaxKind::MODIFIER_LIST);
        !in_modifiers && type_parameter_declaration(&decl, name).is_some()
    })
}

/// The type parameter of `decl` with the given name, if declared there.
fn type_parameter_declaration(decl: &SyntaxNode, name: &str) -> Option<SyntaxNode> {
    decl.children()
        .filter(|c| c.kind() == SyntaxKind::TYPE_PARAM_LIST)
        .flat_map(|list| list.children())
        .filter(|p| p.kind() == SyntaxKind::TYPE_PARAM)
        .find(|p| decl_simple_name(p).is_some_and(|n| n == name))
}

/// A Kotlin type parameter shadows aliases and classifiers in its scope.
fn kotlin_type_parameter_at(node: &SyntaxNode, tr: &TypeRef) -> bool {
    let mut ty = tr.unannotated();
    while let TypeRef::DefinitelyNonNull(inner) = ty {
        ty = inner.unannotated();
    }
    let TypeRef::Named {
        qualifier, name, ..
    } = ty
    else {
        return false;
    };
    qualifier.is_empty()
        && kotlin::type_parameters::type_param_names_in_scope(node)
            .any(|param| param.as_str() == name.as_str())
}

/// What a simple type name denotes in the scopes of the declarations
/// enclosing the place it is written (JLS 6.4.1).
pub(crate) enum TypeNameAt {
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
pub(crate) struct TypeVarAt {
    /// The parameter declaration in the syntax tree of the current analysis.
    pub(crate) declaration: SyntaxNode,
    /// Its bounds, as written.
    pub(crate) bounds: Box<[TypeRef]>,
    /// The class path of the declaration that declares it, which its bounds
    /// resolve against.
    pub(crate) class_path: Vec<SmolStr>,
    /// The type parameters of the method or constructor that declares it,
    /// itself included; empty for a class's type variable.
    pub(crate) method_params: Box<[vlie_def::TypeParam]>,
}

/// Whether `child`, a child of a Java or Kotlin class declaration, is the part
/// of its header its member types are not in scope in: its modifiers, its
/// type parameters and its `extends` and `implements` clauses
/// (JLS 6.3). javac attributes them in an environment without the class's
/// members (`TypeEnter.baseEnv`), and kotlinc resolves a class's annotations
/// outside its body.
pub(crate) fn is_class_header_part(child: SyntaxKind) -> bool {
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
/// path (`vlie_resolve::resolve_type_ref_to_id_in_class_scope`); this walk
/// adds the method and constructor type parameters, local and anonymous
/// classes, which no class path reaches. A name no type parameter in scope
/// declares is `Other` without the walk, which only a type variable can
/// change.
pub(crate) fn type_name_at<'db>(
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
                    .map(|list| vlie_def::java_type_params(&list))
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
            vlie_def::java_type_params(&list)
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
        let view = vlie_def::ClassViewKey::of_file(db, import_map.file);
        vlie_resolve::resolve_type_ref_to_id_in_class_scope(
            db,
            import_map,
            &vlie_def::java_type_ref(&ty),
            &enclosing_class_path(db, import_map.file, &ty),
        )
        .and_then(|super_tid| {
            vlie_resolve::resolve_nested_type_in(db, view, super_tid, name).type_id()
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
    vlie_resolve::class_inherits_member_type(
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

/// The type declarations whose members are in scope at `node`, innermost
/// first: those around it, `node` itself included, except the one whose
/// header holds it ([`written_in_header`]).
pub(crate) fn classes_in_scope(node: &SyntaxNode) -> impl Iterator<Item = SyntaxNode> {
    scope_ancestors(node).filter(|node| crate::navigation::is_type_declaration(node.kind()))
}

/// Whether `node`, held by the child `part` of the type declaration `class`,
/// is written in the class's header, where the member types the class
/// declares or inherits are not in scope. In Java that is the `extends` and
/// `implements` and `permits` clauses and the type parameter section (JLS
/// 6.3, 8.1.4). In both languages the class's modifiers
/// are also outside its member scope. In Kotlin the header includes its
/// type parameters with their `where` constraints and the types of the
/// supertype list, but not the constructor arguments or `by` expressions
/// written there.
fn written_in_header(class: &SyntaxNode, part: &SyntaxNode, node: &SyntaxNode) -> bool {
    match part.kind() {
        SyntaxKind::MODIFIER_LIST | SyntaxKind::KT_MODIFIER_LIST => {
            crate::navigation::is_type_declaration(class.kind())
        }
        SyntaxKind::SUPER_CLASS
        | SyntaxKind::EXTENDS_LIST
        | SyntaxKind::IMPLEMENTS_LIST
        | SyntaxKind::PERMITS_LIST
        | SyntaxKind::KT_TYPE_PARAM_LIST
        | SyntaxKind::KT_TYPE_CONSTRAINT_LIST => true,
        SyntaxKind::TYPE_PARAM_LIST => is_java_type_decl(class.kind()),
        SyntaxKind::KT_SUPER_TYPE_LIST => node.ancestors().take_while(|a| a != part).any(|a| {
            matches!(
                a.kind(),
                SyntaxKind::KT_USER_TYPE
                    | SyntaxKind::KT_NULLABLE_TYPE
                    | SyntaxKind::KT_FUNCTION_TYPE
            ) && a
                .parent()
                .is_some_and(|p| p.kind() == SyntaxKind::KT_DELEGATION_SPECIFIER)
        }),
        _ => false,
    }
}

/// The declaration whose header contains this type reference.
fn class_header_at(node: &SyntaxNode) -> Option<SyntaxNode> {
    let mut part = node.clone();
    for class in node.ancestors().skip(1) {
        if crate::navigation::is_type_declaration(class.kind())
            && written_in_header(&class, &part, node)
        {
            return Some(class);
        }
        part = class;
    }
    None
}

/// The Kotlin class whose header owns `node`, with its full declaration path.
pub(crate) fn header_class_id<'db>(
    db: &'db dyn Db,
    imports: &FileImportMap<'db>,
    node: &SyntaxNode,
    enclosing: &[SmolStr],
) -> Option<TypeId<'db>> {
    if !imports.language.is_kotlin() {
        return None;
    }
    let name = crate::navigation::type_name(&class_header_at(node)?)?;
    let mut path = enclosing.to_vec();
    path.push(name);
    Some(vlie_resolve::class_on_path(db, imports, &path))
}

/// `node` and its ancestors, nearest first, without the declarations whose
/// header holds `node` ([`written_in_header`]).
pub(crate) fn scope_ancestors(node: &SyntaxNode) -> impl Iterator<Item = SyntaxNode> {
    let written = node.clone();
    let mut part: Option<SyntaxNode> = None;
    node.ancestors().filter(move |a| {
        part.replace(a.clone())
            .is_none_or(|part| !written_in_header(a, &part, &written))
    })
}

/// Whether `name`, written at `node`, is a type parameter of a class whose
/// header holds `node`. It hides every class of the name, and the class path
/// of a header position does not reach it.
pub(crate) fn is_header_type_parameter(node: &SyntaxNode, name: &str) -> bool {
    let mut part: Option<SyntaxNode> = None;
    node.ancestors().any(|class| {
        part.replace(class.clone()).is_some_and(|part| {
            !matches!(
                part.kind(),
                SyntaxKind::MODIFIER_LIST | SyntaxKind::KT_MODIFIER_LIST
            ) && written_in_header(&class, &part, node)
                && crate::navigation::type_parameters(&class).any(|param| {
                    crate::navigation::header_name(&param)
                        .is_some_and(|param| vlie_parser::identifier_name(param.text()) == name)
                })
        })
    })
}

/// The names of `node`'s enclosing type declarations, outermost-first — the
/// class path a simple type name written at `node` is resolved against.
///
/// The declaration itself is included when it is a type declaration, except
/// where its header holds the written name ([`written_in_header`]).
/// An unnamed Kotlin companion occupies the `Companion` class-path segment
/// of its declaration model.
pub(crate) fn enclosing_class_path(
    db: &dyn Db,
    file: vlie_salsa::FileId,
    node: &SyntaxNode,
) -> Vec<SmolStr> {
    let mut path: Vec<SmolStr> = classes_in_scope(node)
        .filter_map(|a| {
            // The compact unit's outer class has no NAME token. Its item tree
            // owns the file-derived name used by all nested declarations (JLS 7.3).
            if a.kind() == SyntaxKind::CLASS_DECL
                && !a
                    .children_with_tokens()
                    .any(|t| t.kind() == SyntaxKind::CLASS_KW)
            {
                let tree = vlie_def::queries::item_tree(db, db.lookup_file(file)?);
                if let [vlie_def::Item::Class(class)] = tree.items.as_ref()
                    && class.modifiers.contains(vlie_def::Modifiers::IMPLICIT)
                {
                    return class.name.as_ref().map(|n| SmolStr::new(n.as_str()));
                }
            }
            crate::navigation::type_name(&a)
        })
        .collect();
    path.reverse(); // `ancestors()` is innermost-first; a class path is outermost-first
    path
}

/// The simple name of a type declaration CST node (`CLASS_DECL`, etc.).
fn decl_simple_name(decl: &SyntaxNode) -> Option<SmolStr> {
    decl.children()
        .find(|c| c.kind() == SyntaxKind::NAME)
        .and_then(|n| {
            n.children_with_tokens()
                .filter_map(|e| e.into_token())
                .filter(|t| t.kind() == SyntaxKind::IDENT)
                .last()
                .map(|t| SmolStr::new(vlie_parser::identifier_name(t.text())))
        })
}

/// The erasure of the type a Java declaration with a type child declares,
/// resolved where it is written (JLS 4.6): a class as its binary name, a
/// primitive as its keyword, a type variable as the erasure of its leftmost
/// bound (or `Object`), and an array as the erasure of its element with `[]`
/// per dimension. `None` when a type cannot be resolved.
pub(crate) fn declared_erasure(
    cx: &SemanticContext<'_>,
    declaration: &SyntaxNode,
) -> Option<String> {
    let mut node = declaration.children().find(|c| {
        matches!(
            c.kind(),
            SyntaxKind::PRIMITIVE_TYPE | SyntaxKind::CLASS_TYPE | SyntaxKind::ARRAY_TYPE
        )
    })?;
    let mut ty = vlie_def::java_type_ref(&node);
    ty = vlie_def::java_variable_arity(&ty, declaration).unwrap_or(ty);
    ty = vlie_def::java_trailing_dimensions(ty, declaration);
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
                    ty = vlie_def::java_type_ref(&node);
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
/// driver ([`semantic_diagnostics`]) instantiates every applicable visitor once,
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
pub(crate) fn gate_open(db: &dyn Db, file: vlie_common::FileId, codes: &[DiagnosticKind]) -> bool {
    debug_assert!(!codes.is_empty(), "a check reports at least one code");
    codes
        .iter()
        .any(|&kind| vlie_salsa::check_enabled(db, file, kind))
}

/// The built-in semantic checks for `language`: each language keeps its own
/// rules and registry, so no check runs on, or tests for, another language.
pub fn builtin_semantic_checks(language: Language) -> &'static [Box<dyn SemanticCheck>] {
    match language {
        Language::Java => java::checks(),
        Language::Kotlin | Language::KotlinScript => kotlin::checks(),
        _ => &[],
    }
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

/// Semantic-analysis diagnostics for a file (the `semantic analysis` emission
/// backend).
///
/// Instantiates every applicable [`builtin_semantic_checks`] visitor, then runs
/// them all over **one** shared pre-order walk of the CST — each node is handed
/// only to the visitors that registered its kind — before flushing every
/// visitor's [`finish`](SemanticVisitor::finish). Returns an empty slice while
/// the registry is empty.
#[salsa::tracked(lru = 128, returns(clone))]
pub fn semantic_diagnostics(db: &dyn Db, file: SourceFile) -> Arc<[Diagnostic]> {
    let language = file.language(db);
    let checks: Vec<&dyn SemanticCheck> = builtin_semantic_checks(language)
        .iter()
        .map(Box::as_ref)
        .filter(|check| gate_open(db, file.file_id(db), check.codes()))
        .collect();
    if checks.is_empty() {
        return Arc::from([]);
    }

    let mut visitors: Vec<Box<dyn SemanticVisitor>> =
        checks.iter().map(|check| check.visitor()).collect();

    let _span = vlie_common::phase_spans::enter(AnalysisPhase::SemanticChecks);
    crate::counters::SEMANTIC_FILES.incr();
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
    crate::counters::SEMANTIC_VISITS.add(visits.iter().sum());
    for (check, &count) in checks.iter().zip(&visits) {
        vlie_common::counters::record_stage(check.codes(), count);
    }

    Arc::from(out)
}

/// [`vlie_common::debug_assert_declared_codes`] for the diagnostics `check`
/// added to `out` in one visit, those from `before` on.
fn debug_assert_declared(check: &dyn SemanticCheck, out: &[Diagnostic], before: usize) {
    vlie_common::debug_assert_declared_codes(
        check.name(),
        check.codes(),
        out.get(before..).unwrap_or_default(),
    );
}

/// Set this module's memo capacity. The generated setter is private to the
/// module that declares the query, so each one needs its own door.
pub(crate) fn set_memo_capacity(db: &mut dyn Db, cap: usize) {
    semantic_diagnostics::set_lru_capacity(db, cap);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every built-in semantic check reports a code, so configuration can
    /// turn it off (REQ-3915).
    #[test]
    fn every_semantic_check_reports_a_code() {
        for language in [Language::Java, Language::Kotlin] {
            for check in builtin_semantic_checks(language) {
                assert!(
                    !check.codes().is_empty(),
                    "{} reports no code",
                    check.name()
                );
            }
        }
    }
}

#[cfg(test)]
mod reference_index_tests {
    use super::*;
    use vlie_salsa::TestDb;

    // Model a workspace diagnostic-stage query that reads a closed file's
    // references while checking a declaration in a different file.
    #[salsa::tracked(returns(copy))]
    fn external_uses(db: &dyn Db, declaring: SourceFile, reader: SourceFile) -> usize {
        let context = SemanticContext::new(db, declaring);
        let index = context.reference_index(reader);
        index
            .iter()
            .filter(|(symbol, _)| {
                crate::navigation::def_location(db, symbol)
                    .is_some_and(|location| location.file == declaring.file_id(db))
            })
            .map(|(_, refs)| refs.len())
            .sum()
    }

    #[test]
    fn diagnostic_stage_reads_and_revalidates_another_files_index() {
        let mut db = TestDb::new();
        let (declaring, _) = db.add_file_at(
            "Target.java",
            "class Target { static void work() {} }",
            Language::Java,
        );
        let (reader, _) = db.add_file_at(
            "Reader.java",
            "class Reader { void f() { Target.work(); } }",
            Language::Java,
        );
        db.seal_workspace();
        let count = external_uses(db.db(), declaring, reader);
        assert!(count >= 1);
        db.set_file_text(reader, "class Reader { void f() {} }");
        assert_eq!(external_uses(db.db(), declaring, reader), 0);
    }
}
