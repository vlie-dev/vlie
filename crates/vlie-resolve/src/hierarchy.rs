// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Direct supertypes and member types, resolved from written declarations.
//!
//! [`source_supertypes`] is the one tracked query: it resolves the clauses of
//! a class through the header of its file and the classes around it. Member
//! types are walks over its memos. Resolving a clause can look up a member
//! type through the class the clause belongs to, so the query iterates to a
//! fixed point.

use std::sync::Arc;

use rustc_hash::FxHashSet;
use smallvec::SmallVec;
use smol_str::SmolStr;
use vlie_common::FileId;
use vlie_def::{
    ClassViewKey, DeclKind, DeclarationResolver, DirectSupertypes, Name as WrittenName,
    NestedLookup, SourceView, TypeParameterScope, TypeRef, TypeScope, Visibility,
};
use vlie_hir::{FunctionLoc, declaring_body, function_body, local_class_type_id};
use vlie_salsa::{Db, DeclOrigin, Name, TypeId};

use crate::import_map::FileImportMap;
use crate::type_imports::{
    HeaderScope, TypeImports, class_named_in_file, resolved_alias_loc_class,
};

// The JVM projection, typealias expansion and the bounds of a source
// declaration sit below this crate and read these answers. They keep to the
// declared view: a projection that read another would depend on itself.
inventory::submit! {
    DeclarationResolver {
        class_named,
        supertypes: |db, view, class| direct_supertypes_in(db, view.declared(), class),
        nested_type: |db, view, class, name| {
            resolve_nested_type_in(db, view.declared(), class, name)
        },
    }
}

/// The direct superclass, as the declaration's file resolves its clause.
/// A bytecode declaration reads its superclass from its stub.
pub fn resolved_superclass<'db>(db: &'db dyn Db, owner: TypeId<'db>) -> Option<TypeId<'db>> {
    resolved_superclass_in(db, view_of(db, owner), owner)
}

/// [`resolved_superclass`] as `view` reads it.
pub fn resolved_superclass_in<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
) -> Option<TypeId<'db>> {
    direct_supertypes_in(db, view, owner).superclass
}

/// The direct interfaces, in declaration order, resolved in the same scope
/// as the superclass. Unresolved names contribute no edge.
pub fn resolved_interfaces<'db>(db: &'db dyn Db, owner: TypeId<'db>) -> Arc<[TypeId<'db>]> {
    resolved_interfaces_in(db, view_of(db, owner), owner)
}

/// [`resolved_interfaces`] as `view` reads them.
pub fn resolved_interfaces_in<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
) -> Arc<[TypeId<'db>]> {
    direct_supertypes_in(db, view, owner).interfaces
}

/// Whether every written direct supertype edge of `owner` resolved.
pub fn resolved_supertypes_complete<'db>(db: &'db dyn Db, owner: TypeId<'db>) -> bool {
    direct_supertypes_in(db, view_of(db, owner), owner).complete
}

/// The unique member type declared or inherited by `owner` under `name`.
/// An inaccessible, missing or ambiguous inherited name has no answer.
pub fn resolved_nested_type<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    name: Name<'db>,
) -> Option<TypeId<'db>> {
    resolve_nested_type_in(db, view_of(db, owner), owner, &name.text(db)).type_id()
}

/// Every distinct member type declared or inherited by `owner` under `name`.
/// A declared member returns a single entry; more than one entry indicates
/// an ambiguous inherited member type (JLS 8.5).
pub fn resolved_nested_types<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    name: Name<'db>,
) -> Arc<[TypeId<'db>]> {
    let view = view_of(db, owner);
    let name = name.text(db);
    if let Some(member) = declared_member(db, view, owner, &name) {
        return Arc::from([member]);
    }
    inherited_nested_types_in(db, view, owner, &name)
        .iter()
        .map(|&(id, _)| id)
        .collect()
}

/// Direct superclass followed by direct interfaces of `owner`.
pub(crate) fn resolved_direct_supertypes<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
) -> SmallVec<[TypeId<'db>; 2]> {
    let edges = direct_supertypes_in(db, view_of(db, owner), owner);
    let mut out =
        SmallVec::with_capacity(usize::from(edges.superclass.is_some()) + edges.interfaces.len());
    if let Some(superclass) = edges.superclass {
        out.push(superclass);
    }
    out.extend(edges.interfaces.iter().copied());
    out
}

/// Resolve a written type reference inside the lexical header scope of a local
/// or anonymous class `owner`, honoring own type parameters, local classes,
/// enclosing method/class type parameters (shadowing), enclosing classes, and
/// file imports.
pub(crate) fn body_resolve_type_ref<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    ty: &vlie_def::TypeRef,
) -> Option<TypeId<'db>> {
    let (func, _) = declaring_body(db, owner)?;
    let file = source_file(db, owner)?;
    let scope = HeaderScope::of(db, file)?;
    let enclosing = body_scopes(db, func, owner);
    let (_, own_params) = body_supertype_type_refs(db, owner);
    class_in_body(db, &scope, owner, &enclosing, &own_params, ty)
}

/// Type parameters declared on the enclosing function/constructor and
/// enclosing classes of a local or anonymous class `owner` (innermost first),
/// as `(name, bounds)` pairs, so erasing supertype arguments erases shadowed
/// type variables to their declared bounds instead of leaving raw identifier
/// names.
pub(crate) fn body_enclosing_type_params(
    db: &dyn Db,
    owner: TypeId<'_>,
) -> Vec<(smol_str::SmolStr, Box<[vlie_def::TypeRef]>)> {
    let mut out = Vec::new();
    let Some((func, _)) = declaring_body(db, owner) else {
        return out;
    };
    let push_tp = |out: &mut Vec<(smol_str::SmolStr, Box<[vlie_def::TypeRef]>)>,
                   name: &str,
                   bounds: &[vlie_def::TypeRef]| {
        out.push((smol_str::SmolStr::new(name), bounds.into()));
    };
    if func.inner_class(db).is_some() {
        if let Some((class, member_index)) = vlie_hir::inner_method_member(db, func)
            && let Some(members) = vlie_hir::local_or_anon_members(db, class)
        {
            match members.get(member_index as usize) {
                Some(vlie_def::MemberItem::Method(f)) => {
                    for tp in &f.type_params {
                        push_tp(&mut out, tp.name.as_str(), &tp.bounds);
                    }
                }
                Some(vlie_def::MemberItem::Constructor(c)) => {
                    for tp in &c.type_params {
                        push_tp(&mut out, tp.name.as_str(), &tp.bounds);
                    }
                }
                _ => {}
            }
        }
    } else if let Some(file) = db.lookup_file(func.file(db))
        && let Some(method) = func.declaration(db, vlie_def::queries::item_tree(db, file))
    {
        for tp in &method.type_params {
            push_tp(&mut out, tp.name.as_str(), &tp.bounds);
        }
    }
    let view = view_of(db, owner);
    for enclosing in body_scopes(db, func, owner) {
        if matches!(enclosing.origin(db), DeclOrigin::Local { .. }) {
            if let Some(cls) = vlie_hir::local_class_item(db, enclosing) {
                for tp in &cls.type_params {
                    push_tp(&mut out, tp.name.as_str(), &tp.bounds);
                }
            }
        } else {
            let decl = vlie_def::type_decl_in(db, view, enclosing);
            for tp in decl.type_params(db).iter() {
                push_tp(&mut out, tp.name.as_str(), &tp.bounds);
            }
        }
    }
    out
}

/// Written supertype type references of a local or anonymous class, paired
/// with its own declared type parameters (empty for anonymous classes).
pub(crate) fn body_supertype_type_refs(
    db: &dyn Db,
    owner: TypeId<'_>,
) -> (Vec<vlie_def::TypeRef>, Vec<vlie_def::TypeParam>) {
    let Some((func, index)) = declaring_body(db, owner) else {
        return (Vec::new(), Vec::new());
    };
    let body = &function_body(db, func).body;
    match owner.origin(db) {
        DeclOrigin::Local { .. } => {
            let Some(info) = body.local_classes.get(index as usize) else {
                return (Vec::new(), Vec::new());
            };
            let mut refs = Vec::new();
            if let Some(sc) = &info.superclass {
                refs.push(sc.clone());
            }
            refs.extend(info.interfaces.iter().cloned());
            (refs, info.type_params.to_vec())
        }
        DeclOrigin::Anonymous { .. } => {
            let Some(info) = body.anonymous_classes.get(index as usize) else {
                return (Vec::new(), Vec::new());
            };
            if info.is_enum_constant_body() || info.qualified {
                return (Vec::new(), Vec::new());
            }
            let mut refs = Vec::new();
            if !matches!(info.base_type, vlie_def::TypeRef::Error) {
                refs.push(info.base_type.clone());
            }
            refs.extend(info.other_supertypes.iter().cloned());
            (refs, Vec::new())
        }
        _ => (Vec::new(), Vec::new()),
    }
}

fn source_file(db: &dyn Db, owner: TypeId<'_>) -> Option<FileId> {
    match owner.origin(db) {
        DeclOrigin::Source(file)
        | DeclOrigin::Local { file, .. }
        | DeclOrigin::Anonymous { file, .. } => Some(file),
        _ => None,
    }
}

fn view_of<'db>(db: &'db dyn Db, owner: TypeId<'db>) -> ClassViewKey<'db> {
    source_file(db, owner).map_or(ClassViewKey::POOL, |file| ClassViewKey::of_file(db, file))
}

/// The direct supertypes of `owner` as `view` reads them.
///
/// The clauses resolve in the declaring file, whoever reads them. The view
/// then decides which copy of a class file is read, which class stands for
/// one that its compilation reads elsewhere, and whether a Kotlin class is
/// read as its class file, whose implicit supertypes are Java's.
pub fn direct_supertypes_in<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
) -> DirectSupertypes<'db> {
    let Some(file) = source_file(db, owner) else {
        return vlie_def::type_decl_in(db, view, owner)
            .binary_supertypes(db)
            .unwrap_or_default();
    };
    let jvm = view.source_view() == SourceView::Jvm
        && matches!(owner.origin(db), DeclOrigin::Source(_))
        && db
            .lookup_file(file)
            .is_some_and(|source| source.language(db).is_kotlin());
    let mut supertypes = source_supertypes(db, owner, jvm);
    if vlie_def::has_reader_dependent_sources(db) {
        let read = |class| vlie_def::canonical_in_view(db, view, class);
        supertypes.superclass = supertypes.superclass.map(read);
        supertypes.interfaces = supertypes.interfaces.iter().copied().map(read).collect();
    }
    supertypes
}

/// The Kotlin class that the class `java` is as well to `view`'s reader when
/// that is Kotlin and `java` is a mapped type it reads by its members: a
/// `java.util.List` is a `MutableList`. `None` when no library declares it.
/// `java.lang.Object` has none, since every type is an `Any`.
pub fn kotlin_side<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    java: vlie_salsa::TypeId<'db>,
) -> Option<vlie_salsa::TypeId<'db>> {
    let fqn = java.fqn_ref(db);
    if view.source_view() != SourceView::Declared || !fqn.package.starts_with("java.") {
        return None;
    }
    let dotted = format!("{}.{}", fqn.package, fqn.class_path.join("."));
    if dotted == "java.lang.Object" {
        return None;
    }
    let mapped = vlie_def::kotlin_inherited_name(&dotted)?;
    mapped_kotlin_class(db, view, mapped, |package, name| {
        vlie_def::resolve_type_id_in_view(db, view, package, name)
    })
}

/// The class the dotted Kotlin name `mapped` of a mapped type names, `top`
/// giving the top-level class of a package and a simple name:
/// `kotlin.collections.MutableMap.MutableEntry` is the class `MutableEntry`
/// nested in the `MutableMap` that `top` gives.
pub fn mapped_kotlin_class<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    mapped: &str,
    top: impl FnOnce(&str, &str) -> Option<TypeId<'db>>,
) -> Option<TypeId<'db>> {
    // The package is the leading lowercase segments.
    let start = mapped.find(|c: char| c.is_ascii_uppercase())?;
    let package = mapped[..start].trim_end_matches('.');
    let mut classes = mapped[start..].split('.');
    let outer = top(package, classes.next()?)?;
    classes.try_fold(outer, |class, name| {
        vlie_def::declared_nested_type_id_in(db, view, class, name)
    })
}

/// How often a cycle of clauses is iterated before it counts as one that
/// settles on no answer.
const MAX_CLAUSE_ITERATIONS: u32 = 16;

fn supertypes_initial<'db>(
    _db: &'db dyn Db,
    _id: salsa::Id,
    _previous: Option<&DirectSupertypes<'db>>,
    _owner: TypeId<'db>,
    _jvm: bool,
) -> DirectSupertypes<'db> {
    DirectSupertypes::default()
}

/// Take what the last iteration found. Two valid files can look names up
/// through each other's classes, and theirs settle. A clause whose name
/// resolves only while it doesn't resolve never settles, and has no answer.
fn supertypes_recover<'db>(
    _db: &'db dyn Db,
    cycle: &salsa::Cycle,
    _last: &DirectSupertypes<'db>,
    value: DirectSupertypes<'db>,
    _owner: TypeId<'db>,
    _jvm: bool,
) -> DirectSupertypes<'db> {
    if cycle.iteration() < MAX_CLAUSE_ITERATIONS {
        value
    } else {
        DirectSupertypes::default()
    }
}

/// The direct supertypes of the source class `owner`, its clauses resolved
/// where they are written; those its class file states when `jvm`.
#[salsa::tracked(
    returns(clone),
    cycle_initial = supertypes_initial,
    cycle_fn = supertypes_recover
)]
fn source_supertypes<'db>(db: &'db dyn Db, owner: TypeId<'db>, jvm: bool) -> DirectSupertypes<'db> {
    let Some(scope) = source_file(db, owner).and_then(|file| HeaderScope::of(db, file)) else {
        return DirectSupertypes::default();
    };
    if !matches!(owner.origin(db), DeclOrigin::Source(_)) {
        return body_supertypes(db, &scope, owner);
    }
    let decl = if jvm {
        vlie_def::type_decl_in(db, ClassViewKey::POOL.jvm(), owner)
    } else {
        vlie_def::type_decl(db, owner)
    };
    // A file facade writes no clause.
    if let Some(supertypes) = decl.binary_supertypes(db) {
        return supertypes;
    }
    let kind = decl.kind(db);
    if kind == DeclKind::Error {
        return DirectSupertypes::default();
    }
    let enclosing: Vec<_> =
        std::iter::successors(vlie_def::enclosing_class_type_id(db, owner), |&class| {
            vlie_def::enclosing_class_type_id(db, class)
        })
        .collect();
    let own_params = decl.type_params(db);
    let own_names: Vec<&str> = own_params.iter().map(|tp| tp.name.as_str()).collect();
    let written = TypeScope::for_header(db, scope.file(), owner, &enclosing, &own_names);
    Clauses {
        db,
        scope: &scope,
        owner,
        kind,
        java_roots: jvm || !scope.is_kotlin(),
    }
    .supertypes(decl.superclass().as_ref(), &decl.interfaces(), |ty| {
        class_in_scopes(db, &scope, written, ty)
    })
}

/// Whether `view` reads `owner` as an interface.
fn is_interface<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, owner: TypeId<'db>) -> bool {
    let kind = if matches!(owner.origin(db), DeclOrigin::Local { .. }) {
        vlie_hir::local_class_item(db, owner).map(|class| DeclKind::from(class.kind))
    } else {
        Some(vlie_def::type_decl_in(db, view, owner).kind(db))
    };
    kind.is_some_and(|kind| kind.is_interface_like() || kind == DeclKind::AnnotationDecl)
}

/// The class whose clauses are resolved.
struct Clauses<'a, 'db> {
    db: &'db dyn Db,
    scope: &'a HeaderScope,
    owner: TypeId<'db>,
    kind: DeclKind,
    /// Whether the implicit supertypes are Java's, which those of a Kotlin
    /// class are in its class file.
    java_roots: bool,
}

impl<'db> Clauses<'_, 'db> {
    /// The supertypes the written `superclass` and `interfaces` name, by
    /// `resolve`, with the implicit ones. The item tree of a Kotlin class
    /// keeps its supertypes in the order they are written, the first in the
    /// superclass's place, so they are told apart by what they resolve to.
    fn supertypes(
        &self,
        superclass: Option<&TypeRef>,
        interfaces: &[TypeRef],
        resolve: impl Fn(&TypeRef) -> Option<TypeId<'db>>,
    ) -> DirectSupertypes<'db> {
        let kotlin = self.scope.is_kotlin();
        let mut class = superclass.and_then(&resolve);
        let mut implemented: Vec<_> = interfaces.iter().filter_map(&resolve).collect();
        let complete =
            superclass.is_some() == class.is_some() && implemented.len() == interfaces.len();
        // In Kotlin any written entry can name the superclass, so an
        // unresolved one leaves that edge unknown unless another entry
        // resolves to a class — except for enums, which cannot inherit from a
        // class and always have `kotlin.Enum` (or `java.lang.Enum` in JVM
        // views) as their implicit superclass.
        let can_supply_implicit = if kotlin {
            complete || self.kind == DeclKind::Enum
        } else {
            superclass.is_none()
        };
        if kotlin {
            let view = self.scope.view(self.db);
            let mut written: Vec<_> = class.into_iter().chain(implemented).collect();
            class = written
                .iter()
                .position(|&id| !is_interface(self.db, view, id))
                .map(|i| written.remove(i));
            implemented = written;
        }
        if class.is_none() && can_supply_implicit {
            class = self.implicit_superclass(implemented.is_empty() && interfaces.is_empty());
        }
        if self.kind == DeclKind::AnnotationDecl {
            let file = self.scope.file();
            implemented.extend(if self.java_roots {
                vlie_def::resolve_type_id_from(self.db, file, "java.lang.annotation", "Annotation")
            } else {
                self.kotlin_root("Annotation")
            });
        }
        DirectSupertypes {
            superclass: class,
            interfaces: implemented.into(),
            complete,
        }
    }

    /// The superclass a declaration that writes none has (JLS 8.1.4, 8.9,
    /// 8.10). A Java interface without superinterfaces has `Object` as a
    /// direct supertype too (JLS 4.10.2).
    fn implicit_superclass(&self, no_interfaces: bool) -> Option<TypeId<'db>> {
        let interface = self.kind.is_interface_like();
        let (package, name) = match self.kind {
            DeclKind::AnnotationDecl => return None,
            _ if interface && !(self.java_roots && no_interfaces) => return None,
            DeclKind::Enum if self.java_roots => ("java.lang", "Enum"),
            DeclKind::Record if self.java_roots => ("java.lang", "Record"),
            _ if self.java_roots => ("java.lang", "Object"),
            DeclKind::Enum => ("kotlin", "Enum"),
            _ => ("kotlin", "Any"),
        };
        let fqn = self.owner.fqn(self.db);
        if fqn.package == package && *fqn.class_path == [name] {
            return None;
        }
        if self.java_roots {
            vlie_def::resolve_type_id_from(self.db, self.scope.file(), package, name)
        } else {
            self.kotlin_root(name)
        }
    }

    /// The Kotlin root `name` as the file sees it, or else as any archive of
    /// the workspace declares it. A compilation without the standard library
    /// still has classes whose inherited members are known, where the modeled
    /// root would leave them unknown.
    fn kotlin_root(&self, name: &str) -> Option<TypeId<'db>> {
        vlie_def::resolve_type_id_from(self.db, self.scope.file(), "kotlin", name)
            .or_else(|| vlie_def::kotlin_builtin_type_id(self.db, name))
    }
}

/// The supertypes of the local or anonymous class `owner`.
fn body_supertypes<'db>(
    db: &'db dyn Db,
    scope: &HeaderScope,
    owner: TypeId<'db>,
) -> DirectSupertypes<'db> {
    let Some((func, index)) = declaring_body(db, owner) else {
        return DirectSupertypes::default();
    };
    let body = &function_body(db, func).body;
    let clauses = |kind| Clauses {
        db,
        scope,
        owner,
        kind,
        java_roots: !scope.is_kotlin(),
    };
    if matches!(owner.origin(db), DeclOrigin::Local { .. }) {
        let Some(info) = body.local_classes.get(index as usize) else {
            return DirectSupertypes::default();
        };
        let scopes = body_scopes(db, func, owner);
        return clauses(info.kind.into()).supertypes(
            info.superclass.as_ref(),
            &info.interfaces,
            |ty| class_in_body(db, scope, owner, &scopes, &info.type_params, ty),
        );
    }
    let Some(info) = body.anonymous_classes.get(index as usize) else {
        return DirectSupertypes::default();
    };
    if info.is_enum_constant_body() {
        let constant_of = vlie_hir::inner_class_type_id(db, func)
            .or_else(|| crate::enclosing_type_ids(db, func).first().copied());
        return DirectSupertypes {
            complete: constant_of.is_some(),
            superclass: constant_of,
            interfaces: Arc::from([]),
        };
    }
    if info.qualified {
        return DirectSupertypes::default();
    }
    let scopes = body_scopes(db, func, owner);
    // A bare Kotlin `object {}` lowers with `base_type = TypeRef::Error`
    // and no other supertypes; treat it as having no written supertype
    // so that it has the implicit `kotlin.Any` root.
    let superclass = (!(scope.is_kotlin()
        && matches!(info.base_type, TypeRef::Error)
        && info.other_supertypes.is_empty()))
    .then_some(&info.base_type);
    let clauses = clauses(DeclKind::Class);
    let mut supertypes = clauses.supertypes(superclass, &info.other_supertypes, |ty| {
        class_in_body(db, scope, owner, &scopes, &[], ty)
    });
    if !scope.is_kotlin()
        && let Some(base) = supertypes.superclass
        && is_interface(db, scope.view(db), base)
    {
        supertypes.superclass = clauses.implicit_superclass(true);
        supertypes.interfaces = Arc::from([base]);
    }
    supertypes
}

/// Enclosing classes, innermost first, including the member classes of
/// local or anonymous classes along the declaring function's chain.
fn body_scopes<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    owner: TypeId<'db>,
) -> Vec<TypeId<'db>> {
    let mut scopes = Vec::new();
    let mut current = owner;
    while let Some((creator, index)) = declaring_body(db, current) {
        let body = &function_body(db, creator).body;
        let parent = if matches!(current.origin(db), DeclOrigin::Local { .. }) {
            body.local_classes.get(index as usize).and_then(|info| {
                info.parent_local_index
                    .and_then(|i| local_class_type_id(db, body, creator, i))
                    .or_else(|| {
                        info.parent_anonymous_index
                            .map(|i| vlie_hir::anonymous_class_type_id(db, creator, i))
                    })
            })
        } else {
            None
        };
        let Some(parent) = parent.or_else(|| vlie_hir::inner_class_type_id(db, creator)) else {
            break;
        };
        scopes.push(parent);
        current = parent;
    }
    scopes.extend(crate::enclosing_type_ids(db, func));
    scopes
}

/// The body scope where a class is a statement or expression, rather
/// than a member of another body class. Its position also determines which
/// local declarations are captured by its own members.
fn declaring_body_scope<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
) -> Option<(FunctionLoc<'db>, Option<rowan::TextSize>)> {
    let (func, index) = declaring_body(db, owner)?;
    let body = &function_body(db, func).body;
    match owner.origin(db) {
        DeclOrigin::Local { .. } => {
            let info = body.local_classes.get(index as usize)?;
            if info.parent_local_index.is_some() || info.parent_anonymous_index.is_some() {
                return None;
            }
            Some((func, Some(info.declaration_site.start_in_body())))
        }
        DeclOrigin::Anonymous { .. } => {
            let info = body.anonymous_classes.get(index as usize)?;
            Some((
                func,
                info.declaration_site
                    .as_ref()
                    .map(|site| site.start_in_body()),
            ))
        }
        _ => None,
    }
}

/// What a scope makes of a simple type name: the class it binds it to, or
/// nothing it can be, a type parameter or an ambiguous name, which hides the
/// name from the scopes further out all the same.
enum ScopeName<'db> {
    Class(TypeId<'db>),
    Shadowed,
    Missing,
}

fn body_scope_name<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    at: Option<rowan::TextSize>,
    head: &str,
) -> ScopeName<'db> {
    let body = &function_body(db, func).body;
    // JLS 6.3: only the local class declarations whose block encloses the
    // use and whose declaration starts before it are in scope.
    let local = body
        .local_classes
        .iter()
        .enumerate()
        .filter(|(_, info)| {
            info.parent_local_index.is_none()
                && info.parent_anonymous_index.is_none()
                && info.name.as_str() == head
        })
        .filter_map(|(i, _)| {
            let scope = vlie_hir::body_sites(db, func).local_class_scope_in_body(i)?;
            at.is_none_or(|at| {
                scope.declared_in_body().start() <= at
                    && scope.block_in_body().contains_inclusive(at)
            })
            .then_some((i, scope.declared_in_body().start()))
        })
        .max_by_key(|(_, start)| *start)
        .and_then(|(i, _)| local_class_type_id(db, body, func, i as u32));
    if let Some(local) = local {
        return ScopeName::Class(local);
    }
    if func.inner_class(db).is_some() {
        if let Some((class, member_index)) = vlie_hir::inner_method_member(db, func)
            && let Some(members) = vlie_hir::local_or_anon_members(db, class)
            && let Some(params) = match members.get(member_index as usize) {
                Some(vlie_def::MemberItem::Method(f)) => Some(&f.type_params),
                Some(vlie_def::MemberItem::Constructor(c)) => Some(&c.type_params),
                Some(vlie_def::MemberItem::Property(p)) => Some(&p.type_params),
                _ => None,
            }
            && params.iter().any(|tp| tp.name.as_str() == head)
        {
            return ScopeName::Shadowed;
        }
    } else if let Some(file) = db.lookup_file(func.file(db)) {
        let tree = vlie_def::queries::item_tree(db, file);
        if func
            .declaration(db, tree)
            .is_some_and(|method| method.type_params.iter().any(|tp| tp.name.as_str() == head))
            || func
                .property_item(db, tree)
                .is_some_and(|prop| prop.type_params.iter().any(|tp| tp.name.as_str() == head))
        {
            return ScopeName::Shadowed;
        }
    }
    ScopeName::Missing
}

/// What `head` names among the member types and type parameters of `class`,
/// whose code the importing file holds.
fn class_scope_name<'db>(
    db: &'db dyn Db,
    imports: TypeImports<'_, 'db>,
    class: TypeId<'db>,
    parameters: TypeParameterScope,
    head: &str,
    header: Option<TypeId<'db>>,
) -> ScopeName<'db> {
    // A Kotlin class's code sees the typealiases it declares and inherits
    // beside its nested classes.
    if imports.language().is_kotlin() {
        let written = TypeRef::named([], WrittenName::new(head));
        let enclosing = [class];
        let scope = TypeScope {
            header,
            type_parameters: parameters,
            ..TypeScope::in_classes(db, imports.file(), &enclosing)
        };
        if let Some(loc) = vlie_def::enclosing_type_alias_in_scope(db, scope, &written) {
            return resolved_alias_loc_class(db, imports, loc, &[], 0)
                .map_or(ScopeName::Shadowed, ScopeName::Class);
        }
    }
    let view = imports.view(db);
    if let Some(member) = declared_member(db, view, class, head) {
        return ScopeName::Class(member);
    }
    if parameters.includes()
        && vlie_hir::class_type_params(db, view, class)
            .iter()
            .any(|tp| tp.name.as_str() == head)
    {
        return ScopeName::Shadowed;
    }
    if imports.language().is_kotlin()
        && let Some(companion) = vlie_def::companion_classifier_scope(db, view, class, header)
        && let Some(member) = declared_member(db, view, companion, head)
    {
        return ScopeName::Class(member);
    }
    match inherited_nested_types_in(db, view, class, head).as_slice() {
        [(member, _)] => ScopeName::Class(*member),
        [] => ScopeName::Missing,
        _ => ScopeName::Shadowed,
    }
}

/// The class `ty` names inside the classes of `written`, the answer
/// `vlie-def` reads through [`DeclarationResolver`].
fn class_named<'db>(
    db: &'db dyn Db,
    written: TypeScope<'_, 'db>,
    ty: &TypeRef,
) -> Option<TypeId<'db>> {
    let scope = HeaderScope::of(db, written.file)?;
    class_in_scopes(db, &scope, written, ty)
}

/// The class `ty` names in `scope`'s file inside the `enclosing` classes,
/// innermost first. JLS 6.3, 8.1.4: a class's own member types are not in
/// scope in its header, so a clause passes the classes around its own.
fn class_in_scopes<'db>(
    db: &'db dyn Db,
    scope: &HeaderScope,
    written: TypeScope<'_, 'db>,
    ty: &TypeRef,
) -> Option<TypeId<'db>> {
    let imports = TypeImports::Header(scope);
    let view = imports.view(db);
    resolve_from_head(
        db,
        imports,
        written,
        ty,
        |head| {
            first_binding(
                written
                    .type_parameters
                    .classes(db, view, written.enclosing)
                    .map(|(class, parameters)| {
                        class_scope_name(db, imports, class, parameters, head, written.header)
                    }),
            )
        },
        || class_named_in_file(db, imports, ty),
    )
}

/// The name in the body that declares `class` at its declaration site.
fn declaring_body_scope_name<'db>(
    db: &'db dyn Db,
    class: TypeId<'db>,
    head: &str,
) -> ScopeName<'db> {
    declaring_body_scope(db, class).map_or(ScopeName::Missing, |(func, at)| {
        body_scope_name(db, func, at, head)
    })
}

/// The name within enclosing classes, including the captured local type
/// declarations in the bodies that create those classes.
fn body_class_scope_name<'db>(
    db: &'db dyn Db,
    imports: TypeImports<'_, 'db>,
    enclosing: &[TypeId<'db>],
    head: &str,
    header: Option<TypeId<'db>>,
) -> ScopeName<'db> {
    let mut parameters = TypeParameterScope::for_file(db, imports.file());
    let view = imports.view(db);
    for &class in enclosing {
        match class_scope_name(db, imports, class, parameters, head, header) {
            ScopeName::Missing => {}
            found => return found,
        }
        match declaring_body_scope_name(db, class, head) {
            ScopeName::Missing => {}
            found => return found,
        }
        parameters = if matches!(
            class.origin(db),
            DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }
        ) {
            if vlie_hir::is_inner_body_class(db, class) {
                parameters
            } else {
                parameters.without_capture()
            }
        } else {
            parameters.outside(db, view, class)
        };
    }
    ScopeName::Missing
}

/// The class `ty` names in the clause of the local or anonymous class
/// `owner`, inside the classes `enclosing`.
fn class_in_body<'db>(
    db: &'db dyn Db,
    scope: &HeaderScope,
    owner: TypeId<'db>,
    enclosing: &[TypeId<'db>],
    own_params: &[vlie_def::TypeParam],
    ty: &TypeRef,
) -> Option<TypeId<'db>> {
    let imports = TypeImports::Header(scope);
    let own_names: Vec<&str> = own_params.iter().map(|tp| tp.name.as_str()).collect();
    let written = TypeScope {
        header: Some(owner),
        own_parameters: &own_names,
        ..TypeScope::in_classes(db, scope.file(), enclosing)
    };
    resolve_from_head(
        db,
        imports,
        written,
        ty,
        |head| match declaring_body_scope_name(db, owner, head) {
            ScopeName::Missing => body_class_scope_name(db, imports, enclosing, head, Some(owner)),
            found => found,
        },
        || class_named_in_file(db, imports, ty),
    )
}

/// The class `ty` names at an expression in `func`'s body. A type name in
/// an expression sees the local declarations at its position, the class's
/// own members, then the scopes around its class, before file imports.
pub(crate) fn class_in_expression<'db>(
    db: &'db dyn Db,
    fim: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    at: Option<rowan::TextSize>,
    ty: &TypeRef,
) -> Option<TypeId<'db>> {
    let imports = TypeImports::Map(fim);
    let enclosing = match vlie_hir::inner_class_type_id(db, func) {
        Some(owner) => {
            let mut scopes = vec![owner];
            scopes.extend(body_scopes(db, func, owner));
            scopes
        }
        None => crate::enclosing_type_ids(db, func),
    };
    let source_start = enclosing
        .iter()
        .position(|class| matches!(class.origin(db), DeclOrigin::Source(_)))
        .unwrap_or(enclosing.len());
    let (body_classes, source_classes) = enclosing.split_at(source_start);
    let source_path: &[SmolStr] = source_classes
        .first()
        .map_or(&[], |class| class.fqn_ref(db).class_path.as_ref());
    resolve_from_head(
        db,
        imports,
        TypeScope::in_classes(db, fim.file, &enclosing),
        ty,
        |head| match body_scope_name(db, func, at, head) {
            ScopeName::Missing => body_class_scope_name(db, imports, body_classes, head, None),
            found => found,
        },
        // The source-class lookup also follows member types through type
        // parameter bounds, as in `T.Nested`.
        || crate::resolve_type_ref_to_id_in_class_scope(db, fim, ty, source_path),
    )
}

fn first_binding<'db>(mut scopes: impl Iterator<Item = ScopeName<'db>>) -> ScopeName<'db> {
    scopes
        .find(|name| !matches!(name, ScopeName::Missing))
        .unwrap_or(ScopeName::Missing)
}

/// The class `ty` names when `in_classes` tells what its first name is in
/// the classes and bodies around it. The rest of a qualified name follows
/// the member types of the first (JLS 6.5.5.2). The caller resolves a name
/// no inner scope binds through the remaining classes or file imports.
fn resolve_from_head<'db>(
    db: &'db dyn Db,
    imports: TypeImports<'_, 'db>,
    written: TypeScope<'_, 'db>,
    ty: &TypeRef,
    in_classes: impl Fn(&str) -> ScopeName<'db>,
    fallback: impl FnOnce() -> Option<TypeId<'db>>,
) -> Option<TypeId<'db>> {
    if written.shadows_head(ty) {
        return None;
    }
    let Some(head) = type_head(ty) else {
        return fallback();
    };
    let found = match in_classes(head) {
        ScopeName::Class(start) => {
            let view = imports.view(db);
            follow_tail(db, view, start, ty)
        }
        ScopeName::Shadowed => None,
        ScopeName::Missing => fallback(),
    };
    // `Outer.Alias` names no class, and denotes the one the alias stands for.
    let qualified = matches!(
        ty.unannotated(),
        TypeRef::Named { qualifier, .. } if !qualifier.is_empty()
    );
    if found.is_none() && qualified && imports.language().is_kotlin() {
        let loc = vlie_def::enclosing_type_alias_in_scope(db, written, ty)?;
        let use_args = match ty.unannotated() {
            TypeRef::Named { type_args, .. } => type_args.as_ref(),
            _ => &[],
        };
        return resolved_alias_loc_class(db, imports, loc, use_args, 0);
    }
    found
}

fn type_head(ty: &TypeRef) -> Option<&str> {
    match ty.unannotated() {
        TypeRef::Named {
            qualifier, name, ..
        } => Some(qualifier.first().unwrap_or(name).as_str()),
        _ => None,
    }
}

fn follow_tail<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    start: TypeId<'db>,
    ty: &TypeRef,
) -> Option<TypeId<'db>> {
    let TypeRef::Named {
        qualifier, name, ..
    } = ty.unannotated()
    else {
        return None;
    };
    let Some((_, rest)) = qualifier.split_first() else {
        return Some(start);
    };
    rest.iter().chain([name]).try_fold(start, |owner, segment| {
        resolve_nested_type_in(db, view, owner, segment.as_str()).type_id()
    })
}

fn declared_member<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
    name: &str,
) -> Option<TypeId<'db>> {
    if matches!(
        owner.origin(db),
        DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }
    ) {
        vlie_hir::local_or_anon_member_type(db, owner, name)
    } else {
        vlie_def::declared_nested_type_id_in(db, view, owner, name)
    }
}

/// The package of `owner`. A body class's own name doesn't tell it.
fn package_of(db: &dyn Db, owner: TypeId<'_>) -> SmolStr {
    match owner.origin(db) {
        DeclOrigin::Local { file, .. } | DeclOrigin::Anonymous { file, .. } => db
            .lookup_file(file)
            .and_then(|file| {
                let header = vlie_def::queries::file_header(db, file);
                let package = header.package.as_ref()?;
                let segments: Vec<&str> =
                    package.segments().iter().map(WrittenName::as_str).collect();
                Some(SmolStr::from(segments.join(".")))
            })
            .unwrap_or_default(),
        _ => owner.fqn(db).package,
    }
}

/// Whether a subclass in `package` can access `member`. The declared view
/// answers it for a Kotlin class too, whose `internal` its class file writes
/// as public.
fn accessible<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    member: TypeId<'db>,
    package: &str,
) -> bool {
    let visibility = if matches!(member.origin(db), DeclOrigin::Local { .. }) {
        vlie_hir::local_class_item(db, member).map(|class| class.visibility)
    } else {
        Some(vlie_def::type_decl_in(db, view.declared(), member).visibility(db))
    };
    match visibility {
        Some(Visibility::Private) | None => false,
        Some(Visibility::PackagePrivate) => package_of(db, member) == package,
        _ => true,
    }
}

/// The member type named `name` reachable *through* `parent` as `view` reads
/// it, following the supertypes when `parent` itself declares none.
///
/// A class inherits the member types of each direct supertype that its own
/// declarations don't hide (JLS 8.5), so a name two direct supertypes supply
/// as two different types is ambiguous and resolves to
/// [`NestedLookup::Absent`]; [`inherited_nested_types_in`] names them.
pub fn resolve_nested_type_in<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    parent: TypeId<'db>,
    name: &str,
) -> NestedLookup<'db> {
    if let Some(member) = declared_member(db, view, parent, name) {
        return NestedLookup::Declared(member);
    }
    match inherited_nested_types_in(db, view, parent, name).as_slice() {
        [(type_id, declaring)] => NestedLookup::Inherited {
            type_id: *type_id,
            declaring: *declaring,
        },
        _ => NestedLookup::Absent,
    }
}

/// Every distinct member type named `name` that `parent` inherits, each with
/// the supertype declaring it: the union over `parent`'s direct supertypes of
/// the type each declares, or else inherits, under that name (JLS 8.5). One
/// entry is an ordinary inherited type, two or more an ambiguous name.
pub fn inherited_nested_types_in<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    parent: TypeId<'db>,
    name: &str,
) -> SmallVec<[(TypeId<'db>, TypeId<'db>); 1]> {
    let supertypes: SmallVec<[TypeId<'db>; 4]> =
        direct_supertypes_in(db, view, parent).iter().collect();
    // Most classes extend nothing that has member types, so the package,
    // which only an accessible one needs, waits for the first supertype.
    if supertypes.is_empty() {
        return SmallVec::new();
    }
    let visited = FxHashSet::from_iter([parent]);
    walk_member_types(
        db,
        view,
        &package_of(db, parent),
        &supertypes,
        name,
        visited,
    )
}

/// Every distinct member type named `name` that a class of package `package`
/// inherits from `supertypes`, its direct supertypes, for a class whose
/// clause the caller has resolved.
pub fn inherited_nested_types_through<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    package: &str,
    supertypes: &[TypeId<'db>],
    name: &str,
) -> SmallVec<[(TypeId<'db>, TypeId<'db>); 1]> {
    walk_member_types(db, view, package, supertypes, name, FxHashSet::default())
}

/// [`inherited_nested_types_through`], leaving out the classes `visited`
/// already holds.
fn walk_member_types<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    package: &str,
    supertypes: &[TypeId<'db>],
    name: &str,
    mut visited: FxHashSet<TypeId<'db>>,
) -> SmallVec<[(TypeId<'db>, TypeId<'db>); 1]> {
    let mut found: SmallVec<[(TypeId<'db>, TypeId<'db>); 1]> = SmallVec::new();
    let mut pending: Vec<TypeId<'db>> = supertypes.iter().rev().copied().collect();
    while let Some(class) = pending.pop() {
        if !visited.insert(class) {
            continue;
        }
        let Some(member) = declared_member(db, view, class, name) else {
            pending.extend(direct_supertypes_in(db, view, class).iter().rev());
            continue;
        };
        // A class inherits only the member types its own code can access
        // (JLS 8.5), and one it can't still hides whatever `class` would
        // inherit under the name: `Properties`, whose superclass `Hashtable`
        // declares a private `Entry`, has no member type `Entry`.
        if accessible(db, view, member, package) && !found.iter().any(|(id, _)| *id == member) {
            found.push((member, class));
        }
    }
    found
}
