// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Inference-layer hierarchy and body-lookup support for Java qualified
//! anonymous class creations (`outer.new Inner() {}`) and classes nested
//! inside them.
//!
//! `vlie-resolve` sits below `vlie-infer`, so a qualified anonymous creation
//! has no written supertype edge in `vlie-resolve::resolved_superclass`
//! (JLS 15.9.1). This module supplies the creating body's inferred supertype
//! for direct supertype lookup, inherited nested-type lookup, and simple-name
//! / callee resolution in bodies enclosed by a qualified creation.

use std::sync::Arc;

use rustc_hash::FxHashSet;
use smallvec::SmallVec;
use smol_str::SmolStr;
use vlie_def::{ClassViewKey, Visibility, type_decl_in};
use vlie_hir::{BodyWithSourceMap, FunctionLoc, InnerClass, ScopeIdx};
use vlie_resolve::{FileImportMap, Namespace, ResolvedName};
use vlie_salsa::{Db, DeclOrigin, FileId, TypeId};

use crate::supertypes::{direct_supertypes, lexically_enclosing_class};

/// Whether `class` is a Java qualified anonymous class creation
/// (`outer.new Inner() {}`).
fn is_qualified_anonymous<'db>(db: &'db dyn Db, class: TypeId<'db>) -> bool {
    if !matches!(class.origin(db), DeclOrigin::Anonymous { .. }) {
        return false;
    }
    let Some((func, anon_index)) = vlie_hir::declaring_body(db, class) else {
        return false;
    };
    vlie_hir::function_body(db, func)
        .body
        .anonymous_classes
        .get(anon_index as usize)
        .is_some_and(|info| info.qualified)
}

/// Whether `class` is a Java qualified anonymous creation or is lexically
/// enclosed by one at any body-class nesting depth, so its own or inherited
/// hierarchy may depend on the creating body's inference.
pub fn depends_on_qualified_anonymous<'db>(db: &'db dyn Db, class: TypeId<'db>) -> bool {
    let mut current = Some(class);
    while let Some(c) = current.filter(|c| vlie_hir::is_local_or_anonymous(db, *c)) {
        if is_qualified_anonymous(db, c) {
            return true;
        }
        current = lexically_enclosing_class(db, c);
    }
    false
}

/// The declaring package of `tid`, reading the source file header for source,
/// local, and anonymous declarations (since local `TypeId`s carry an empty
/// package in their `FqName`), matching `vlie-resolve`'s hierarchy access rule.
fn declaring_package<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> SmolStr {
    let file = match tid.origin(db) {
        DeclOrigin::Source(file)
        | DeclOrigin::Local { file, .. }
        | DeclOrigin::Anonymous { file, .. } => Some(file),
        _ => None,
    };
    if let Some(sf) = file.and_then(|file| db.lookup_file(file)) {
        return vlie_def::queries::file_header(db, sf)
            .package
            .as_ref()
            .map(|p| {
                p.segments()
                    .iter()
                    .map(|s| s.as_str())
                    .collect::<Vec<_>>()
                    .join(".")
                    .into()
            })
            .unwrap_or_default();
    }
    tid.fqn(db).package
}

/// Whether `member` is accessible as an inherited member type from
/// `requesting_package` (JLS 8.5).
fn accessible_member_type<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    member: TypeId<'db>,
    requesting_package: &str,
) -> bool {
    let vis = if matches!(member.origin(db), DeclOrigin::Local { .. }) {
        vlie_hir::local_class_item(db, member).map(|c| c.visibility)
    } else {
        Some(type_decl_in(db, view, member).visibility(db))
    };
    match vis {
        Some(Visibility::Private) | None => false,
        Some(Visibility::PackagePrivate) => {
            declaring_package(db, member).as_str() == requesting_package
        }
        _ => true,
    }
}

/// Distinct member types named `name` declared or inherited by a local or
/// anonymous `class`, backed by `vlie_resolve::resolved_nested_types` plus
/// inference-layer supertype edges for Java qualified anonymous creations and
/// body classes nested inside them.
pub fn body_nested_candidates<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
    name: &str,
) -> Arc<[TypeId<'db>]> {
    let interned = vlie_salsa::Name::new(db, SmolStr::new(name));
    if !depends_on_qualified_anonymous(db, class) {
        return vlie_resolve::resolved_nested_types(db, class, interned);
    }
    if let Some(own) = vlie_hir::local_or_anon_member_type(db, class, name) {
        return Arc::from([own]);
    }
    // Walk `class`'s inference-layer direct supertypes iteratively with cycle
    // protection so qualified anonymous creations and nested body classes
    // inherit member types from their inferred hierarchy.
    let package = declaring_package(db, class);
    let mut visited = FxHashSet::default();
    visited.insert(class);
    let mut pending = direct_supertypes(db, view, class);
    pending.reverse();
    let mut out = Vec::new();
    while let Some(sup) = pending.pop() {
        if !visited.insert(sup) {
            continue;
        }
        if vlie_hir::is_local_or_anonymous(db, sup) && depends_on_qualified_anonymous(db, sup) {
            if let Some(own) = vlie_hir::local_or_anon_member_type(db, sup, name) {
                // JLS 8.5: a declaration hides inherited declarations even if
                // inaccessible.
                if accessible_member_type(db, view, own, &package) && !out.contains(&own) {
                    out.push(own);
                }
            } else {
                let mut next = direct_supertypes(db, view, sup);
                next.reverse();
                pending.extend(next);
            }
            continue;
        }
        for &member in vlie_resolve::resolved_nested_types(db, sup, interned).iter() {
            if accessible_member_type(db, view, member, &package) && !out.contains(&member) {
                out.push(member);
            }
        }
    }
    out.into()
}

/// Whether `func` is enclosed by a Java qualified anonymous class creation
/// (`outer.new Inner() {}`), whose direct supertype depends on inference in
/// the creating body.
fn has_enclosing_qualified_anonymous<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> bool {
    let mut current = func;
    while let Some(class) = current.inner_class(db) {
        let creator = vlie_hir::declaring_function(db, current);
        let body = &vlie_hir::function_body(db, creator).body;
        if vlie_resolve::class_layers(body, class)
            .into_iter()
            .any(|layer| match layer {
                InnerClass::Anonymous(idx) => body
                    .anonymous_classes
                    .get(idx as usize)
                    .is_some_and(|info| info.qualified),
                InnerClass::Local(_) => false,
            })
        {
            return true;
        }
        current = creator;
    }
    false
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum QualifiedLookupMode {
    Visible(Namespace),
    Any(Namespace),
    Callee,
}

/// Resolve a simple name in a body, matching `vlie_resolve::resolve_name_in_body`
/// while also resolving inherited members of Java qualified anonymous class
/// creations (`outer.new Inner() {}`) and classes nested inside them from their
/// creating body's inference.
#[expect(
    clippy::too_many_arguments,
    reason = "mirrors vlie_resolve::resolve_name_in_body"
)]
/// Resolve name in body.
pub fn resolve_name_in_body<'db>(
    db: &'db dyn Db,
    fim: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    body: &BodyWithSourceMap<'db>,
    scope: ScopeIdx<'db>,
    name: &str,
    ns: Namespace,
    facts: &dyn vlie_resolve::ResolutionFacts<'db>,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    let base = vlie_resolve::resolve_name_in_body(db, fim, func, body, scope, name, ns, facts);
    if !has_enclosing_qualified_anonymous(db, func) {
        return base;
    }
    resolve_with_qualified_anonymous(db, func, name, QualifiedLookupMode::Visible(ns), base)
}

/// Resolve a simple name in a body without visibility filtering, matching
/// `vlie_resolve::resolve_name_in_body_any` plus Java qualified anonymous
/// creations (`outer.new Inner() {}`) and classes nested inside them.
#[expect(
    clippy::too_many_arguments,
    reason = "mirrors vlie_resolve::resolve_name_in_body_any"
)]
/// Resolve name in body any.
pub fn resolve_name_in_body_any<'db>(
    db: &'db dyn Db,
    fim: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    body: &BodyWithSourceMap<'db>,
    scope: ScopeIdx<'db>,
    name: &str,
    ns: Namespace,
    facts: &dyn vlie_resolve::ResolutionFacts<'db>,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    let base = vlie_resolve::resolve_name_in_body_any(db, fim, func, body, scope, name, ns, facts);
    if !has_enclosing_qualified_anonymous(db, func) {
        return base;
    }
    resolve_with_qualified_anonymous(db, func, name, QualifiedLookupMode::Any(ns), base)
}

/// Resolve a callee name in a body, matching `vlie_resolve::resolve_callee_in_body`
/// plus Java qualified anonymous creations (`outer.new Inner() {}`) and classes
/// nested inside them.
pub fn resolve_callee_in_body<'db>(
    db: &'db dyn Db,
    fim: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    body: &BodyWithSourceMap<'db>,
    scope: ScopeIdx<'db>,
    name: &str,
    facts: &dyn vlie_resolve::ResolutionFacts<'db>,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    let base = vlie_resolve::resolve_callee_in_body(db, fim, func, body, scope, name, facts);
    if !has_enclosing_qualified_anonymous(db, func) {
        return base;
    }
    resolve_with_qualified_anonymous(db, func, name, QualifiedLookupMode::Callee, base)
}

fn body_member_name(member: &vlie_def::MemberItem) -> Option<&str> {
    use vlie_def::MemberItem;
    match member {
        MemberItem::Method(m) => Some(m.name.as_str()),
        MemberItem::Field(f) => Some(f.name.as_str()),
        MemberItem::Property(p) => Some(p.name.as_str()),
        MemberItem::EnumConstant(c) => Some(c.name.as_str()),
        MemberItem::Nested(_)
        | MemberItem::Constructor(_)
        | MemberItem::TypeAlias(_)
        | MemberItem::Initializer(_) => None,
    }
}

fn body_member_is_private(member: &vlie_def::MemberItem) -> bool {
    use vlie_def::MemberItem;
    match member {
        MemberItem::Method(m) => m.visibility == Visibility::Private,
        MemberItem::Field(f) => f.visibility == Visibility::Private,
        MemberItem::Property(p) => p.visibility == Visibility::Private,
        MemberItem::Nested(c) => c.visibility == Visibility::Private,
        _ => false,
    }
}

/// Collect inherited members of `owner` through inference-layer direct
/// supertypes so qualified anonymous classes and nested local/anonymous
/// classes whose headers depend on them inherit their supertypes' members.
/// Stops walking supertype fields once a declaring subclass hides them
/// (JLS 8.3).
fn inherited_members_for_qualified<'db>(
    db: &'db dyn Db,
    file: FileId,
    owner: TypeId<'db>,
    name: &str,
    want_methods: bool,
    enforce_visibility: bool,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    let view = ClassViewKey::of_file(db, file);
    let mut visited = FxHashSet::default();
    visited.insert(owner);
    let mut pending = direct_supertypes(db, view, owner);
    pending.reverse();
    let mut out = SmallVec::new();
    while let Some(sup) = pending.pop() {
        if !visited.insert(sup) {
            continue;
        }
        if vlie_hir::is_local_or_anonymous(db, sup) && depends_on_qualified_anonymous(db, sup) {
            let mut shadows_value = false;
            if let Some(members) = vlie_hir::local_or_anon_members(db, sup) {
                for (i, m) in members.iter().enumerate() {
                    if body_member_name(m) != Some(name) {
                        continue;
                    }
                    let is_method = matches!(m, vlie_def::MemberItem::Method(_));
                    if !want_methods && !is_method {
                        shadows_value = true;
                    }
                    if is_method == want_methods
                        && (!enforce_visibility || !body_member_is_private(m))
                    {
                        let cand = ResolvedName::Member {
                            owner: sup,
                            member_index: i as u32,
                        };
                        if !out.contains(&cand) {
                            out.push(cand);
                        }
                    }
                }
            }
            if !shadows_value {
                let mut next = direct_supertypes(db, view, sup);
                next.reverse();
                pending.extend(next);
            }
            continue;
        }
        let mut closure = if enforce_visibility {
            vlie_resolve::members_over_type_closure(db, sup, name, file)
        } else {
            vlie_resolve::members_over_type_closure_any(db, sup, name, file)
        };
        closure.retain(|r| match r {
            ResolvedName::Member {
                owner,
                member_index,
            } => {
                if vlie_hir::is_local_or_anonymous(db, *owner) {
                    vlie_hir::local_or_anon_members(db, *owner).is_none_or(|ms| {
                        ms.get(*member_index as usize).is_none_or(|m| {
                            !matches!(
                                m,
                                vlie_def::MemberItem::Constructor(_)
                                    | vlie_def::MemberItem::Nested(_)
                            ) && (!enforce_visibility || !body_member_is_private(m))
                        })
                    })
                } else {
                    vlie_def::type_decl_from(db, file, *owner)
                        .member(db, *member_index)
                        .is_none_or(|m| {
                            vlie_resolve::is_inherited(db, *owner, &m)
                                && (!enforce_visibility || m.visibility != Visibility::Private)
                        })
                }
            }
            _ => true,
        });
        for cand in closure {
            if !out.contains(&cand) {
                out.push(cand);
            }
        }
    }
    out
}

/// Walk enclosing body-class layers when `func` sits inside a Java qualified
/// anonymous creation (`outer.new Inner() {}`), so inherited members of the
/// inferred supertype — and of local or anonymous classes nested inside it —
/// shadow captured locals and outer classes per JLS 6.5.6.1.
fn resolve_with_qualified_anonymous<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    name: &str,
    mode: QualifiedLookupMode,
    base: SmallVec<[ResolvedName<'db>; 1]>,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    if matches!(base.first(), Some(ResolvedName::Local(_))) {
        return base;
    }
    let want_methods = mode == QualifiedLookupMode::Callee;
    let want_values = matches!(
        mode,
        QualifiedLookupMode::Visible(Namespace::Value | Namespace::Both)
            | QualifiedLookupMode::Any(Namespace::Value | Namespace::Both)
    );
    let want_types = matches!(
        mode,
        QualifiedLookupMode::Visible(Namespace::Type | Namespace::Both)
            | QualifiedLookupMode::Any(Namespace::Type | Namespace::Both)
    );
    if !want_methods && !want_values && !want_types {
        return base;
    }
    let enforce_visibility = !matches!(mode, QualifiedLookupMode::Any(_));
    let file = func.file(db);
    let view = ClassViewKey::of_file(db, file);
    if want_types && !want_values && !want_methods {
        return resolve_type_with_qualified_anonymous(db, view, func, name, base);
    }
    let keep = |candidates: SmallVec<[ResolvedName<'db>; 1]>| {
        candidates
            .into_iter()
            .filter(|c| match c {
                ResolvedName::Member {
                    owner,
                    member_index,
                } => {
                    if vlie_hir::is_local_or_anonymous(db, *owner) {
                        vlie_hir::local_or_anon_members(db, *owner).is_some_and(|ms| {
                            match ms.get(*member_index as usize) {
                                Some(vlie_def::MemberItem::Method(_)) => want_methods,
                                Some(
                                    vlie_def::MemberItem::Field(_)
                                    | vlie_def::MemberItem::Property(_)
                                    | vlie_def::MemberItem::EnumConstant(_),
                                ) => want_values,
                                _ => false,
                            }
                        })
                    } else {
                        vlie_def::type_decl_from(db, file, *owner)
                            .member(db, *member_index)
                            .is_some_and(|m| match m.kind {
                                vlie_def::MemberDeclKind::Method { .. }
                                | vlie_def::MemberDeclKind::Constructor { .. } => want_methods,
                                vlie_def::MemberDeclKind::Field { .. }
                                | vlie_def::MemberDeclKind::Property { .. }
                                | vlie_def::MemberDeclKind::EnumConstant => want_values,
                            })
                    }
                }
                _ => !want_methods,
            })
            .collect::<SmallVec<[ResolvedName<'db>; 1]>>()
    };

    let mut current = func;
    while let Some(class) = current.inner_class(db) {
        let creator = vlie_hir::declaring_function(db, current);
        let creator_body = vlie_hir::function_body(db, creator);
        for layer in vlie_resolve::class_layers(&creator_body.body, class) {
            let owner = match layer {
                InnerClass::Anonymous(idx) => {
                    Some(vlie_hir::anonymous_class_type_id(db, creator, idx))
                }
                InnerClass::Local(idx) => {
                    vlie_hir::local_class_type_id(db, &creator_body.body, creator, idx)
                }
            };
            let Some(owner) = owner else { continue };
            let own_and_written = keep(if enforce_visibility {
                vlie_resolve::members_over_type_closure(db, owner, name, file)
            } else {
                vlie_resolve::members_over_type_closure_any(db, owner, name, file)
            });
            if depends_on_qualified_anonymous(db, owner) {
                let inherited = keep(inherited_members_for_qualified(
                    db,
                    file,
                    owner,
                    name,
                    want_methods,
                    enforce_visibility,
                ));
                if !own_and_written.is_empty() {
                    if !want_methods {
                        return own_and_written;
                    }
                    let mut merged = own_and_written;
                    for cand in inherited {
                        if !merged.contains(&cand) {
                            merged.push(cand);
                        }
                    }
                    return merged;
                }
                if !inherited.is_empty() {
                    return inherited;
                }
            } else if !own_and_written.is_empty() {
                return own_and_written;
            }
        }
        if want_values
            && matches!(base.first(), Some(ResolvedName::Captured { owner, .. }) if *owner == creator)
        {
            return base;
        }
        current = creator;
    }
    if want_types && matches!(base.first(), None | Some(ResolvedName::Type(_))) {
        return resolve_type_with_qualified_anonymous(db, view, func, name, base);
    }
    if want_values || want_methods {
        return keep(base);
    }
    base
}

/// Resolve a `Namespace::Type` lookup inside a body enclosed by a Java
/// qualified anonymous creation by routing enclosing body-class layers through
/// [`body_nested_candidates`].
fn resolve_type_with_qualified_anonymous<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    func: FunctionLoc<'db>,
    name: &str,
    base: SmallVec<[ResolvedName<'db>; 1]>,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    // A local class declared directly in `func` shadows any enclosing member type.
    if matches!(
        base.first(),
        Some(ResolvedName::Type(tid))
            if vlie_hir::declaring_body(db, *tid).is_some_and(|(body, _)| body == func)
    ) {
        return base;
    }
    let mut current = func;
    while let Some(class) = current.inner_class(db) {
        let creator = vlie_hir::declaring_function(db, current);
        let creator_body = vlie_hir::function_body(db, creator);
        for layer in vlie_resolve::class_layers(&creator_body.body, class) {
            let owner = match layer {
                InnerClass::Anonymous(idx) => {
                    Some(vlie_hir::anonymous_class_type_id(db, creator, idx))
                }
                InnerClass::Local(idx) => {
                    vlie_hir::local_class_type_id(db, &creator_body.body, creator, idx)
                }
            };
            let Some(owner) = owner else { continue };
            let candidates = body_nested_candidates(db, view, owner, name);
            if !candidates.is_empty() {
                return candidates.iter().copied().map(ResolvedName::Type).collect();
            }
        }
        current = creator;
    }
    base
}



#[cfg(test)]
mod tests {
    use vlie_salsa::TestDb;

    use super::*;

    struct NoFacts;

    impl<'db> vlie_resolve::ResolutionFacts<'db> for NoFacts {
        fn switch_is_enhanced(
            &self,
            _db: &'db dyn Db,
            _func: FunctionLoc<'db>,
            _switch: vlie_hir::ExprId<'db>,
        ) -> bool {
            false
        }
    }

    #[test]
    fn nested_class_in_qualified_anonymous_is_not_returned_for_value_namespace() {
        let mut fixture = TestDb::new();
        let (sf, _) = fixture.add_java(
            "class Outer {\n\
                 class Inner {\n\
                     class SuperNested {}\n\
                 }\n\
             }\n\
             class Test {\n\
                 void m(Outer o) {\n\
                     o.new Inner() {\n\
                         class OwnNested {}\n\
                         void f() {\n\
                             OwnNested a = null;\n\
                             SuperNested b = null;\n\
                         }\n\
                     };\n\
                 }\n\
             }\n",
        );
        fixture.seal_workspace();
        let db = fixture.db();
        let fim = vlie_resolve::file_import_map(db, sf);
        let funcs = vlie_hir::file_functions(db, sf);
        let inner_f = funcs
            .iter()
            .copied()
            .find(|func| {
                func.inner_step(db).is_some()
                    && vlie_hir::anonymous_method_item(db, *func)
                        .is_some_and(|m| m.name.as_str() == "f")
            })
            .expect("anonymous method f");
        let bwsm = vlie_hir::function_body(db, inner_f);

        for nested_name in ["OwnNested", "SuperNested"] {
            let values = resolve_name_in_body(
                db,
                &fim,
                inner_f,
                &bwsm,
                bwsm.scopes.root,
                nested_name,
                Namespace::Value,
                &NoFacts,
            );
            assert!(
                values.is_empty(),
                "nested class `{nested_name}` must not be returned for Namespace::Value, got {values:?}"
            );
            let types = resolve_name_in_body(
                db,
                &fim,
                inner_f,
                &bwsm,
                bwsm.scopes.root,
                nested_name,
                Namespace::Type,
                &NoFacts,
            );
            assert!(
                matches!(types.as_slice(), [ResolvedName::Type(_)]),
                "nested class `{nested_name}` should resolve for Namespace::Type, got {types:?}"
            );
        }
    }
}
