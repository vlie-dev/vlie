// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Direct hierarchy edges and member-type lookup from written declarations.

use std::sync::Arc;

use rustc_hash::FxHashSet;
use smallvec::SmallVec;
use smol_str::SmolStr;
use vlie_common::FileId;
use vlie_def::{ClassKind, ClassViewKey, DeclKind, NestedLookup, TypeRef, Visibility};
use vlie_hir::{FunctionLoc, declaring_body, function_body, local_class_type_id};
use vlie_salsa::{Db, DeclOrigin, Name, TypeId};

use crate::FileImportMap;
use crate::receivers::resolve_type_ref_to_id_with;

/// The direct superclass, as the declaration's file resolves its clause.
/// A bytecode declaration reads its superclass from its stub.
#[salsa::tracked(returns(copy))]
pub fn resolved_superclass<'db>(db: &'db dyn Db, owner: TypeId<'db>) -> Option<TypeId<'db>> {
    direct_edges(db, view_of(db, owner), owner).superclass
}

/// The direct interfaces, in declaration order, resolved in the same scope
/// as the superclass. Unresolved names contribute no edge.
#[salsa::tracked(returns(clone))]
pub fn resolved_interfaces<'db>(db: &'db dyn Db, owner: TypeId<'db>) -> Arc<[TypeId<'db>]> {
    direct_edges(db, view_of(db, owner), owner).interfaces
}

/// Whether every written direct supertype edge of `owner` resolved.
#[salsa::tracked(returns(copy))]
pub fn resolved_supertypes_complete<'db>(db: &'db dyn Db, owner: TypeId<'db>) -> bool {
    direct_edges(db, view_of(db, owner), owner).complete
}

/// The unique member type declared or inherited by `owner` under `name`.
/// An inaccessible, missing or ambiguous inherited name has no answer.
#[salsa::tracked(returns(copy))]
pub fn resolved_nested_type<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    name: Name<'db>,
) -> Option<TypeId<'db>> {
    match nested_candidates(db, view_of(db, owner), owner, name).as_ref() {
        [(id, _)] => Some(*id),
        _ => None,
    }
}

/// Every distinct member type declared or inherited by `owner` under `name`.
/// A declared member returns a single entry; more than one entry indicates
/// an ambiguous inherited member type (JLS 8.5).
#[salsa::tracked(returns(clone))]
pub fn resolved_nested_types<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    name: Name<'db>,
) -> Arc<[TypeId<'db>]> {
    nested_candidates(db, view_of(db, owner), owner, name)
        .iter()
        .map(|&(id, _)| id)
        .collect()
}

/// Direct superclass followed by direct interfaces of `owner`.
pub(crate) fn resolved_direct_supertypes<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
) -> SmallVec<[TypeId<'db>; 2]> {
    let edges = direct_edges(db, view_of(db, owner), owner);
    let mut out =
        SmallVec::with_capacity(usize::from(edges.superclass.is_some()) + edges.interfaces.len());
    if let Some(superclass) = edges.superclass {
        out.push(superclass);
    }
    out.extend(edges.interfaces.iter().copied());
    out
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

#[derive(Clone, Debug, Default, PartialEq, Eq, salsa::SalsaValue)]
struct DirectEdges<'db> {
    superclass: Option<TypeId<'db>>,
    interfaces: Arc<[TypeId<'db>]>,
    complete: bool,
}

fn edges_initial<'db>(
    _db: &'db dyn Db,
    _id: salsa::Id,
    _previous: Option<&DirectEdges<'db>>,
    _view: ClassViewKey<'db>,
    _owner: TypeId<'db>,
) -> DirectEdges<'db> {
    DirectEdges::default()
}

fn edges_recover<'db>(
    _db: &'db dyn Db,
    _cycle: &salsa::Cycle,
    _last: &DirectEdges<'db>,
    _value: DirectEdges<'db>,
    _view: ClassViewKey<'db>,
    _owner: TypeId<'db>,
) -> DirectEdges<'db> {
    DirectEdges::default()
}

#[salsa::tracked(returns(clone), cycle_initial = edges_initial, cycle_fn = edges_recover)]
fn direct_edges<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
) -> DirectEdges<'db> {
    let Some(file) = source_file(db, owner) else {
        let decl = vlie_def::type_decl_in(db, view, owner);
        let superclass = decl.superclass(db);
        let interfaces = decl.interfaces(db);
        let complete = decl.all_supertypes_resolved(superclass, &interfaces);
        return DirectEdges {
            superclass,
            interfaces,
            complete,
        };
    };
    let Some(sf) = db.lookup_file(file) else {
        return DirectEdges::default();
    };
    let map = crate::file_import_map(db, sf);
    let mut edges = match owner.origin(db) {
        DeclOrigin::Source(_) => {
            let tree = vlie_def::extensions::source_declarations(db, sf);
            let fqn = owner.fqn(db);
            let Some(class) = vlie_def::class_item_for_fqn(tree, &fqn) else {
                return DirectEdges::default();
            };
            let scopes: Vec<_> = (1..fqn.class_path.len())
                .rev()
                .map(|depth| crate::class_on_path(db, &map, &fqn.class_path[..depth]))
                .collect();
            let resolve = |ty: &TypeRef| resolve_clause(db, &map, &scopes, &class.type_params, ty);
            written_edges(
                db,
                &map,
                owner,
                class.kind,
                class.superclass.as_ref(),
                &class.interfaces,
                resolve,
            )
        }
        DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. } => body_edges(db, &map, owner),
        _ => DirectEdges::default(),
    };
    edges.superclass = edges
        .superclass
        .map(|id| vlie_def::canonical_in_view(db, view, id));
    edges.interfaces = edges
        .interfaces
        .iter()
        .map(|&id| vlie_def::canonical_in_view(db, view, id))
        .collect();
    edges
}

fn is_interface(db: &dyn Db, view: ClassViewKey<'_>, owner: TypeId<'_>) -> bool {
    if matches!(owner.origin(db), DeclOrigin::Local { .. }) {
        return vlie_hir::local_class_item(db, owner).is_some_and(|class| {
            matches!(class.kind, ClassKind::Interface | ClassKind::AnnotationDecl)
        });
    }
    let kind = vlie_def::type_decl_in(db, view, owner).kind(db);
    kind.is_interface_like() || kind == DeclKind::AnnotationDecl
}

/// Kotlin item trees preserve the written order of the clauses, including
/// those without constructor calls. Classify them by the resolved classifier.
fn written_edges<'db>(
    db: &'db dyn Db,
    map: &FileImportMap<'db>,
    owner: TypeId<'db>,
    kind: ClassKind,
    superclass: Option<&TypeRef>,
    interfaces: &[TypeRef],
    resolve: impl Fn(&TypeRef) -> Option<TypeId<'db>>,
) -> DirectEdges<'db> {
    let kotlin = map.language.is_kotlin();
    let mut class = superclass.and_then(&resolve);
    let mut implemented: Vec<_> = interfaces.iter().filter_map(&resolve).collect();
    let complete =
        (superclass.is_none() || class.is_some()) && implemented.len() == interfaces.len();
    // In Kotlin any written entry can name the superclass. An unresolved
    // entry leaves that edge unknown unless another entry resolves to a class.
    let can_supply_implicit = if kotlin {
        complete
    } else {
        superclass.is_none()
    };
    if kotlin {
        let view = ClassViewKey::of_file(db, map.file);
        let mut written: Vec<_> = class.into_iter().chain(implemented).collect();
        class = written
            .iter()
            .position(|&id| !is_interface(db, view, id))
            .map(|i| written.remove(i));
        implemented = written;
    }

    if class.is_none() && can_supply_implicit {
        class = implicit_superclass(
            db,
            map,
            owner,
            kind,
            implemented.is_empty() && interfaces.is_empty(),
        );
    }
    if kind == ClassKind::AnnotationDecl {
        let annotation = if kotlin {
            vlie_def::kotlin_builtin_type_id_from(db, map.file, "Annotation")
        } else {
            vlie_def::resolve_type_id_from(db, map.file, "java.lang.annotation", "Annotation")
        };
        implemented.extend(annotation);
    }
    DirectEdges {
        superclass: class,
        interfaces: implemented.into(),
        complete,
    }
}

fn implicit_superclass<'db>(
    db: &'db dyn Db,
    map: &FileImportMap<'db>,
    owner: TypeId<'db>,
    kind: ClassKind,
    no_interfaces: bool,
) -> Option<TypeId<'db>> {
    let (package, name) = if map.language.is_kotlin() {
        match kind {
            ClassKind::Interface | ClassKind::AnnotationDecl => return None,
            ClassKind::Enum => ("kotlin", "Enum"),
            _ => ("kotlin", "Any"),
        }
    } else {
        match kind {
            ClassKind::Class => ("java.lang", "Object"),
            ClassKind::Enum => ("java.lang", "Enum"),
            ClassKind::Record => ("java.lang", "Record"),
            ClassKind::Interface if no_interfaces => ("java.lang", "Object"),
            _ => return None,
        }
    };
    let fqn = owner.fqn(db);
    if fqn.package == package && fqn.class_path.len() == 1 && fqn.class_path[0] == name {
        return None;
    }
    vlie_def::resolve_type_id_from(db, map.file, package, name).or_else(|| {
        map.language
            .is_kotlin()
            .then(|| vlie_def::kotlin_builtin_type_id_from(db, map.file, name))
            .flatten()
    })
}

fn body_edges<'db>(
    db: &'db dyn Db,
    map: &FileImportMap<'db>,
    owner: TypeId<'db>,
) -> DirectEdges<'db> {
    let Some((func, index)) = declaring_body(db, owner) else {
        return DirectEdges::default();
    };
    let body = &function_body(db, func).body;
    match owner.origin(db) {
        DeclOrigin::Local { .. } => {
            let Some(info) = body.local_classes.get(index as usize) else {
                return DirectEdges::default();
            };
            let scopes = body_scopes(db, func, owner);
            let resolve =
                |ty: &TypeRef| resolve_body_clause(db, map, owner, &scopes, &info.type_params, ty);
            written_edges(
                db,
                map,
                owner,
                info.kind,
                info.superclass.as_ref(),
                &info.interfaces,
                resolve,
            )
        }
        DeclOrigin::Anonymous { .. } => {
            let Some(info) = body.anonymous_classes.get(index as usize) else {
                return DirectEdges::default();
            };
            if info.is_enum_constant_body() {
                let superclass = vlie_hir::inner_class_type_id(db, func)
                    .or_else(|| crate::enclosing_type_ids(db, func).first().copied());
                return DirectEdges {
                    complete: superclass.is_some(),
                    superclass,
                    interfaces: Arc::from([]),
                };
            }
            if info.qualified {
                return DirectEdges::default();
            }
            let scopes = body_scopes(db, func, owner);
            let resolve = |ty: &TypeRef| resolve_body_clause(db, map, owner, &scopes, &[], ty);
            // A bare Kotlin `object {}` lowers with `base_type = TypeRef::Error`
            // and no other supertypes; treat it as having no written supertype
            // so `written_edges` supplies the implicit `kotlin.Any` root.
            let superclass = (!(map.language.is_kotlin()
                && matches!(info.base_type, TypeRef::Error)
                && info.other_supertypes.is_empty()))
            .then_some(&info.base_type);
            let mut edges = written_edges(
                db,
                map,
                owner,
                ClassKind::Class,
                superclass,
                &info.other_supertypes,
                resolve,
            );
            if !map.language.is_kotlin()
                && let Some(base) = edges.superclass
                && is_interface(db, ClassViewKey::of_file(db, map.file), base)
            {
                edges.superclass = implicit_superclass(db, map, owner, ClassKind::Class, true);
                edges.interfaces = Arc::from([base]);
            }
            edges
        }
        _ => DirectEdges::default(),
    }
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
            Some((func, Some(info.declaration_site.range.start())))
        }
        DeclOrigin::Anonymous { .. } => {
            let info = body.anonymous_classes.get(index as usize)?;
            Some((
                func,
                info.declaration_site
                    .as_ref()
                    .map(|site| site.range.start()),
            ))
        }
        _ => None,
    }
}

/// A scope can bind a name to a class, shadow it with a type parameter or
/// ambiguous name, or leave it to the next outer scope.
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
    let sites = vlie_hir::body_sites(db, func);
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
            let scope = sites.local_class_scope(i)?;
            at.is_none_or(|at| scope.declared.start() <= at && scope.block.contains_inclusive(at))
                .then_some((i, scope.declared.start()))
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
                _ => None,
            }
            && params.iter().any(|tp| tp.name.as_str() == head)
        {
            return ScopeName::Shadowed;
        }
    } else if let Some(file) = db.lookup_file(func.file(db))
        && let Some(method) = func.declaration(db, vlie_def::queries::item_tree(db, file))
        && method.type_params.iter().any(|tp| tp.name.as_str() == head)
    {
        return ScopeName::Shadowed;
    }
    ScopeName::Missing
}

fn class_scope_name<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    scope: TypeId<'db>,
    head: &str,
) -> ScopeName<'db> {
    if let Some(member) = declared_member(db, view, scope, head) {
        return ScopeName::Class(member);
    }
    if vlie_hir::class_type_params(db, view, scope)
        .iter()
        .any(|tp| tp.name.as_str() == head)
    {
        return ScopeName::Shadowed;
    }
    match nested_candidates(db, view, scope, Name::new(db, SmolStr::new(head))).as_ref() {
        [(member, _)] => ScopeName::Class(*member),
        [] => ScopeName::Missing,
        _ => ScopeName::Shadowed,
    }
}

fn resolve_body_clause<'db>(
    db: &'db dyn Db,
    map: &FileImportMap<'db>,
    owner: TypeId<'db>,
    scopes: &[TypeId<'db>],
    own_params: &[vlie_def::TypeParam],
    ty: &TypeRef,
) -> Option<TypeId<'db>> {
    let Some(head) = type_head(ty) else {
        return resolve_type_ref_to_id_with(db, map, ty, nested_lookup);
    };
    if own_params.iter().any(|tp| tp.name.as_str() == head) {
        return None;
    }
    let view = ClassViewKey::of_file(db, map.file);
    if let Some((func, at)) = declaring_body_scope(db, owner) {
        match body_scope_name(db, func, at, head) {
            ScopeName::Class(local) => return follow_tail(db, view, local, ty),
            ScopeName::Shadowed => return None,
            ScopeName::Missing => {}
        }
    }
    // A member class's scope starts with its enclosing class. After the
    // outermost body class of each declaring function, read that function's
    // captured local types at the class's declaration site.
    for &scope in scopes {
        match class_scope_name(db, view, scope, head) {
            ScopeName::Class(member) => return follow_tail(db, view, member, ty),
            ScopeName::Shadowed => return None,
            ScopeName::Missing => {}
        }
        if let Some((func, at)) = declaring_body_scope(db, scope) {
            match body_scope_name(db, func, at, head) {
                ScopeName::Class(local) => return follow_tail(db, view, local, ty),
                ScopeName::Shadowed => return None,
                ScopeName::Missing => {}
            }
        }
    }
    resolve_file_clause(db, map, scopes, ty)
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
    if qualifier.is_empty() {
        return Some(start);
    }
    qualifier[1..]
        .iter()
        .chain([name])
        .try_fold(start, |owner, segment| {
            unique_nested(db, view, owner, segment.as_str())
        })
}

fn resolve_clause<'db>(
    db: &'db dyn Db,
    map: &FileImportMap<'db>,
    scopes: &[TypeId<'db>],
    own_params: &[vlie_def::TypeParam],
    ty: &TypeRef,
) -> Option<TypeId<'db>> {
    let view = ClassViewKey::of_file(db, map.file);
    if let Some(head) = type_head(ty) {
        if own_params.iter().any(|tp| tp.name.as_str() == head) {
            return None;
        }
        // JLS 6.3, 8.1.4: a class's own member declarations are not in its
        // header scope. Enclosing classes contribute their members.
        for &scope in scopes {
            match class_scope_name(db, view, scope, head) {
                ScopeName::Class(member) => return follow_tail(db, view, member, ty),
                ScopeName::Shadowed => return None,
                ScopeName::Missing => {}
            }
        }
    }
    resolve_file_clause(db, map, scopes, ty)
}

fn resolve_file_clause<'db>(
    db: &'db dyn Db,
    map: &FileImportMap<'db>,
    scopes: &[TypeId<'db>],
    ty: &TypeRef,
) -> Option<TypeId<'db>> {
    if map.language.is_kotlin()
        && let Some(aliased) = vlie_def::expand_enclosing_type_alias(db, map.file, scopes, ty)
    {
        return resolve_type_ref_to_id_with(db, map, &aliased, nested_lookup);
    }
    resolve_type_ref_to_id_with(db, map, ty, nested_lookup)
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

fn package_of(db: &dyn Db, owner: TypeId<'_>) -> smol_str::SmolStr {
    if let Some(file) = source_file(db, owner).and_then(|file| db.lookup_file(file)) {
        return vlie_def::queries::item_tree(db, file)
            .package
            .as_ref()
            .map(|pkg| {
                pkg.segments()
                    .iter()
                    .map(|name| name.as_str())
                    .collect::<Vec<_>>()
                    .join(".")
                    .into()
            })
            .unwrap_or_default();
    }
    owner.fqn(db).package
}

fn accessible(db: &dyn Db, view: ClassViewKey<'_>, member: TypeId<'_>, package: &str) -> bool {
    let visibility = if matches!(member.origin(db), DeclOrigin::Local { .. }) {
        vlie_hir::local_class_item(db, member).map(|class| class.visibility)
    } else {
        Some(vlie_def::type_decl_in(db, view, member).visibility(db))
    };
    match visibility {
        Some(Visibility::Private) | None => false,
        Some(Visibility::PackagePrivate) => package_of(db, member) == package,
        _ => true,
    }
}

type Candidates<'db> = Arc<[(TypeId<'db>, TypeId<'db>)]>;

fn nested_initial<'db>(
    _db: &'db dyn Db,
    _id: salsa::Id,
    _previous: Option<&Candidates<'db>>,
    _view: ClassViewKey<'db>,
    _owner: TypeId<'db>,
    _name: Name<'db>,
) -> Candidates<'db> {
    Arc::from([])
}

fn nested_recover<'db>(
    _db: &'db dyn Db,
    _cycle: &salsa::Cycle,
    _last: &Candidates<'db>,
    _value: Candidates<'db>,
    _view: ClassViewKey<'db>,
    _owner: TypeId<'db>,
    _name: Name<'db>,
) -> Candidates<'db> {
    Arc::from([])
}

#[salsa::tracked(returns(clone), cycle_initial = nested_initial, cycle_fn = nested_recover)]
fn nested_candidates<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
    name: Name<'db>,
) -> Candidates<'db> {
    let name = name.text(db);
    if let Some(member) = declared_member(db, view, owner, &name) {
        return Arc::from([(member, owner)]);
    }
    let mut visited = FxHashSet::default();
    visited.insert(owner);
    let package = package_of(db, owner);
    let direct = direct_edges(db, view, owner);
    let mut pending: Vec<_> = direct
        .superclass
        .into_iter()
        .chain(direct.interfaces.iter().copied())
        .collect();
    let mut found = Vec::new();
    while let Some(parent) = pending.pop() {
        if !visited.insert(parent) {
            continue;
        }
        if let Some(member) = declared_member(db, view, parent, &name) {
            // JLS 8.5: a declaration hides inherited declarations of the
            // same name even if the declaration itself is inaccessible.
            if accessible(db, view, member, &package) && !found.iter().any(|(id, _)| *id == member)
            {
                found.push((member, parent));
            }
        } else {
            let edges = direct_edges(db, view, parent);
            pending.extend(edges.superclass);
            pending.extend(edges.interfaces.iter().copied());
        }
    }
    found.into()
}

fn unique_nested<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
    name: &str,
) -> Option<TypeId<'db>> {
    match nested_lookup(db, view, owner, name) {
        NestedLookup::Declared(id) | NestedLookup::Inherited { type_id: id, .. } => Some(id),
        NestedLookup::Absent => None,
    }
}

fn nested_lookup<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
    name: &str,
) -> NestedLookup<'db> {
    match nested_candidates(db, view, owner, Name::new(db, SmolStr::new(name))).as_ref() {
        [(id, declaring)] if *declaring == owner => NestedLookup::Declared(*id),
        [(id, declaring)] => NestedLookup::Inherited {
            type_id: *id,
            declaring: *declaring,
        },
        _ => NestedLookup::Absent,
    }
}
