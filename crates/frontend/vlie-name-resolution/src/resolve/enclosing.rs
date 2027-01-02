// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Lexical scope-tower, implicit-receiver, local/anonymous class, and
//! enclosing-class lookup steps.

use std::sync::Arc;

use rustc_hash::FxHashSet;
use smallvec::{SmallVec, smallvec};
use smol_str::SmolStr;
use vlie_hir_queries::{BindingId, BodyWithSourceMap, FunctionLoc, ImplicitReceiverKind, ScopeIdx};
use vlie_item_tree::Name;
use vlie_salsa::{Db, DeclOrigin, FileId, Language, TypeId};

use crate::import_map::FileImportMap;
use crate::receivers;
use crate::types::{Namespace, ResolvedName};

use super::member_closure::{
    members_over_type_closure_impl, members_over_type_closure_instance, supertypes_of,
};
use super::visibility::{is_enum_constant_member, member_is_visible, type_is_visible};
use super::{ResolutionFacts, UseSite, kotlin_scopes, lookup, shared};
pub use vlie_declaration_resolution::enclosing_type_ids;

/// Step 1: the binding named `name` of the nearest scope that is `scope` or
/// encloses it, is in force under `facts`, and satisfies `takes`.
///
/// Reads the body's name-indexed scope table (`BodyScopes::variables_named`),
/// so lookups remain O(1)/O(log k) at any scope depth (REQ-7424). A Java
/// `Pattern` scope carrying `introduced_by` is judged lazily with
/// `introduction_in_force`. Passing `takes` into the walk ensures that a
/// conditional binding rejected by a caller predicate falls through to outer
/// bindings of the same name.
pub(super) fn walk_scope_tower_locals<'db>(
    db: &'db dyn Db,
    site: &super::UseSite<'_, 'db>,
    name: &str,
    facts: &dyn ResolutionFacts<'db>,
    takes: &dyn Fn(&ResolvedName<'db>) -> bool,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    let is_enhanced = |switch| facts.switch_is_enhanced(db, site.func, switch);
    crate::completion::local_named_in_force_matching(
        db,
        site.imports,
        site.func,
        site.body,
        site.scope,
        name,
        &is_enhanced,
        &|binding| takes(&ResolvedName::Local(binding)),
    )
    .map(|binding| smallvec![ResolvedName::Local(binding)])
    .unwrap_or_default()
}

/// Step 2: the members named `name` of the first Kotlin implicit receiver in
/// force at `scope` that has any.
///
/// The receivers come from `receivers::compute_static_receivers` and are
/// filtered by `receivers::receivers_in_force`, which hides outer receivers
/// sharing an accumulated `@DslMarker` annotation (REQ-2524..REQ-2526).
pub(super) fn walk_implicit_receivers<'db>(
    db: &'db dyn Db,
    site: &UseSite<'_, 'db>,
    name: &str,
    enforce_visibility: bool,
    kotlin_call_classifiers: bool,
    select: &dyn Fn(SmallVec<[ResolvedName<'db>; 1]>) -> SmallVec<[ResolvedName<'db>; 1]>,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    let from_file = site.func.file(db);
    let from_package = shared::package_to_string(&site.imports.package);
    let static_receivers = receivers::compute_static_receivers(db, site.imports, site.func);
    for receiver in
        receivers::receivers_in_force(db, from_file, site.body, site.scope, &static_receivers)
    {
        let owner = receiver.type_id;
        // A dispatch receiver's inherited members are the enclosing class's,
        // checked in the next step.
        if receiver.kind == ImplicitReceiverKind::Extension {
            let found: SmallVec<[ResolvedName<'db>; 1]> =
                members_over_type_closure_instance(db, owner, name, from_file, enforce_visibility)
                    .into_iter()
                    .filter(|member| !is_enum_constant_member(db, from_file, member))
                    .filter_map(|member| match member {
                        ResolvedName::Member {
                            owner,
                            member_index,
                        } => Some(ResolvedName::Extension {
                            receiver: owner,
                            member_index,
                        }),
                        _ => None,
                    })
                    .collect();
            let found = select(found);
            if !found.is_empty() {
                return found;
            }
            continue;
        }
        if kotlin_call_classifiers {
            let mut raw =
                members_over_type_closure_impl(db, owner, name, from_file, enforce_visibility);
            extend_nested_types(
                db,
                owner,
                name,
                from_file,
                &from_package,
                enforce_visibility,
                &mut raw,
            );
            let found = select(raw);
            if !found.is_empty() {
                return found;
            }
            continue;
        }
        let decl = vlie_declaration_index::type_decl_from(db, from_file, owner);
        let found: SmallVec<[ResolvedName<'db>; 1]> = decl
            .members_named_in(db, site.imports.language, &Name::new(name))
            .iter()
            .filter(|m| {
                !enforce_visibility
                    || member_is_visible(db, owner, m.member_index, from_file, &from_package)
            })
            .map(|m| ResolvedName::Member {
                owner,
                member_index: m.member_index,
            })
            .collect();
        let found = select(found);
        if !found.is_empty() {
            return found;
        }
    }
    SmallVec::new()
}

/// The scopes between a method of an anonymous or local class and the classes
/// around it, innermost first (JLS 6.5.6.1, 8.1.3, 15.9.5): the class's own
/// members, inherited members, declared/inherited nested types, and (for Java)
/// the locals of the declaring body in scope at the class's declaration.
///
/// Walks nested body-local/anonymous classes iteratively with a cycle guard so
/// deeply nested declarations never overflow the stack (REQ-9889).
pub(super) fn anonymous_class_scope<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    func: FunctionLoc<'db>,
    name: &str,
    mode: lookup::Mode,
    facts: &dyn ResolutionFacts<'db>,
    keep: &dyn Fn(SmallVec<[ResolvedName<'db>; 1]>) -> SmallVec<[ResolvedName<'db>; 1]>,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    use vlie_hir_queries::InnerClass;
    let enforce_visibility = mode.check_access();
    let ns = mode.namespace();
    let include_types = ns != Namespace::Value;
    let want_values = ns != Namespace::Type;
    let kotlin_call_classifiers = mode == lookup::Mode::KotlinCallee(Namespace::Both);
    let is_kotlin = file_import_map.language.is_kotlin();
    let file = func.file(db);
    let package = shared::package_to_string(&file_import_map.package);

    let mut current = func;
    let mut visited = FxHashSet::default();
    while let Some(class) = current.inner_class(db) {
        if !visited.insert(current) {
            break;
        }
        let creator = vlie_hir_queries::declaring_function(db, current);
        let creator_body = vlie_hir_queries::function_body(db, creator);

        let mut outermost = class;
        for layer in class_layers(&creator_body.body, class) {
            let owner = match layer {
                InnerClass::Anonymous(anon_idx) => Some(vlie_hir_queries::anonymous_class_type_id(
                    db, creator, anon_idx,
                )),
                InnerClass::Local(local_index) => vlie_hir_queries::local_class_type_id(
                    db,
                    &creator_body.body,
                    creator,
                    local_index,
                ),
            };
            if let Some(owner) = owner {
                if is_kotlin && want_values && !kotlin_call_classifiers {
                    let found = keep(members_over_type_closure_instance(
                        db,
                        owner,
                        name,
                        file,
                        enforce_visibility,
                    ));
                    if !found.is_empty() {
                        return found;
                    }
                }
                let mut found = if want_values {
                    members_over_type_closure_impl(db, owner, name, file, enforce_visibility)
                } else {
                    SmallVec::new()
                };
                if include_types {
                    let nested = crate::resolved_nested_types(
                        db,
                        owner,
                        vlie_salsa::Name::new(db, SmolStr::new(name)),
                    );
                    for &nested_tid in nested.iter() {
                        if !enforce_visibility
                            || matches!(nested_tid.origin(db), DeclOrigin::Local { .. })
                            || type_is_visible(db, nested_tid, file, package.as_str())
                        {
                            found.push(ResolvedName::Type(nested_tid));
                        }
                    }
                }
                let found = keep(found);
                if !found.is_empty() {
                    return found;
                }
                if want_values {
                    let companions =
                        companion_members(db, owner, name, file, enforce_visibility, keep);
                    if !companions.is_empty() {
                        return companions;
                    }
                }
            }
            outermost = layer;
        }

        // In Kotlin, `Lookup::captured` already searched every enclosing
        // body's locals ahead of class layers. In Java, a captured variable
        // or parameter in `creator_body` precedes a same-named local class
        // in `creator_body` for expression / `Namespace::Both` lookups
        // (JLS 6.5.2), while `Namespace::Type` (or `Namespace::Both` with no
        // captured value) falls through to the local class below.
        if !is_kotlin && want_values {
            let scope = capture_scope(&creator_body, outermost);
            let is_enhanced = |switch| facts.switch_is_enhanced(db, creator, switch);
            let captured = crate::completion::local_named_in_force_matching(
                db,
                file_import_map,
                creator,
                &creator_body,
                scope,
                name,
                &is_enhanced,
                &|binding| {
                    !keep(smallvec![ResolvedName::Captured {
                        owner: creator,
                        binding,
                    }])
                    .is_empty()
                },
            )
            .map(|binding| {
                keep(smallvec![ResolvedName::Captured {
                    owner: creator,
                    binding,
                }])
            })
            .unwrap_or_default();
            if !captured.is_empty() {
                return captured;
            }
        }

        // Local classes declared in `creator_body` in scope at `outermost`'s
        // declaration shadow outer enclosing classes and imports (JLS 6.3, 6.5.5).
        if include_types && !creator_body.body.local_classes.is_empty() {
            let scope = capture_scope(&creator_body, outermost);
            let at = match outermost {
                InnerClass::Anonymous(index) => creator_body
                    .body
                    .anonymous_classes
                    .get(index as usize)
                    .and_then(|info| info.declaration_site.as_ref())
                    .map(|site| site.start_in_body()),
                InnerClass::Local(index) => creator_body
                    .body
                    .local_classes
                    .get(index as usize)
                    .map(|info| info.declaration_site.start_in_body()),
            };
            let mut best: Option<(ScopeIdx<'db>, vlie_salsa::TypeId<'db>)> = None;
            for (index, local_cls) in creator_body.body.local_classes.iter().enumerate() {
                if local_cls.name != name
                    || local_cls.parent_local_index.is_some()
                    || local_cls.parent_anonymous_index.is_some()
                {
                    continue;
                }
                if let Some(at) = at
                    && local_cls.declaration_site.start_in_body() > at
                {
                    continue;
                }
                let Some(block) = creator_body
                    .scopes
                    .local_class_scopes
                    .get(index)
                    .and_then(|&s| creator_body.scopes.block_scope(s))
                else {
                    continue;
                };
                if block != scope && !creator_body.scopes.strictly_encloses(block, scope) {
                    continue;
                }
                let Ok(idx_u32) = u32::try_from(index) else {
                    continue;
                };
                let Some(tid) =
                    vlie_hir_queries::local_class_type_id(db, &creator_body.body, creator, idx_u32)
                else {
                    continue;
                };
                if best.is_none_or(|(prev_block, _)| {
                    creator_body.scopes.strictly_encloses(prev_block, block)
                }) {
                    best = Some((block, tid));
                }
            }
            if let Some((_, tid)) = best {
                let found = keep(smallvec![ResolvedName::Type(tid)]);
                if !found.is_empty() {
                    return found;
                }
            }
        }
        current = creator;
    }
    SmallVec::new()
}

/// The scope of `creator_body` whose locals a class declared in it captures:
/// the scope `outermost` (the outermost local or anonymous class around the
/// body reading them) is declared in, or the body's root when lowering
/// recorded none.
pub fn capture_scope<'db>(
    creator_body: &BodyWithSourceMap<'db>,
    outermost: vlie_hir_queries::InnerClass,
) -> ScopeIdx<'db> {
    use vlie_hir_queries::InnerClass;
    let scope = match outermost {
        InnerClass::Anonymous(index) => creator_body
            .body
            .anonymous_classes
            .get(index as usize)
            .and_then(|info| info.declaration_site.as_ref())
            .and_then(|ptr| creator_body.source_map.expr_for_source(ptr))
            .and_then(|e| creator_body.scopes.expr_scopes.get(e).copied()),
        InnerClass::Local(index) => creator_body
            .scopes
            .local_class_scopes
            .get(index as usize)
            .copied(),
    };
    scope.unwrap_or(creator_body.scopes.root)
}

/// Where a class declared in a body captures that body's locals.
pub struct CaptureSite<'db> {
    /// The body that declares the class.
    pub owner: FunctionLoc<'db>,
    /// That body, lowered.
    pub body: Arc<BodyWithSourceMap<'db>>,
    /// The outermost class around the member within that body.
    pub class: vlie_hir_queries::InnerClass,
    /// The scope at that class's declaration.
    pub scope: ScopeIdx<'db>,
}

/// Where the local or anonymous class `func` is a member of captures the
/// locals of the body declaring it (JLS 6.3, 15.9.5). `None` for a member of
/// a class the item tree declares.
pub fn capture_site<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> Option<CaptureSite<'db>> {
    let class = func.inner_class(db)?;
    let owner = vlie_hir_queries::declaring_function(db, func);
    let body = vlie_hir_queries::function_body(db, owner);
    let class = *class_layers(&body.body, class).last()?;
    let scope = capture_scope(&body, class);
    Some(CaptureSite {
        owner,
        body,
        class,
        scope,
    })
}

/// A local of a body around the class a member body belongs to, which a
/// simple name in that member body names (JLS 6.3, 15.9.5).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct CapturedLocal<'db> {
    /// The body that declares the local.
    pub owner: FunctionLoc<'db>,
    /// The local, a binding of `owner`'s body.
    pub binding: BindingId<'db>,
}

/// The nearest local variable `name` of the bodies around the class `func` is a
/// member of, in scope where that class is declared, innermost body first.
/// `None` when `func` is no member of a class declared in a body, or no
/// body around it declares such a value. A local value of `func`'s own body
/// hides every one this returns; the caller checks that first.
pub fn captured_local<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    name: &str,
) -> Option<CapturedLocal<'db>> {
    let mut inner = func;
    let mut visited = FxHashSet::default();
    while visited.insert(inner)
        && let Some(site) = capture_site(db, inner)
    {
        let named = site.body.scopes.variables_named(site.scope, name).next();
        if let Some((_, binding)) = named {
            return Some(CapturedLocal {
                owner: site.owner,
                binding,
            });
        }
        inner = site.owner;
    }
    None
}

/// `class` and each class enclosing it within the method body, innermost
/// first: a local member type's owners up to the outermost one, then the
/// anonymous class whose body that one is declared in, if any.
pub fn class_layers(
    body: &vlie_hir_queries::Body<'_>,
    class: vlie_hir_queries::InnerClass,
) -> Vec<vlie_hir_queries::InnerClass> {
    use vlie_hir_queries::InnerClass;
    let mut layers = vec![class];
    let InnerClass::Local(mut index) = class else {
        return layers;
    };
    let mut seen = FxHashSet::default();
    seen.insert(index);
    while let Some(info) = body.local_classes.get(index as usize) {
        match (info.parent_local_index, info.parent_anonymous_index) {
            (Some(parent), _) => {
                if !seen.insert(parent) {
                    break;
                }
                layers.push(InnerClass::Local(parent));
                index = parent;
            }
            (None, Some(anon)) => {
                layers.push(InnerClass::Anonymous(anon));
                break;
            }
            (None, None) => break,
        }
    }
    layers
}

/// Step 3: members and nested types of the function's enclosing classes,
/// visibility-filtered.
///
/// A simple name means a member or nested type of the innermost enclosing
/// class that has one, own or inherited, and only when none has one the next
/// class out (JLS 6.5.5.1, 6.5.6.1, 15.12.1).
pub(super) fn enclosing_class_members<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    name: &str,
    ns: Namespace,
    enforce_visibility: bool,
    kotlin_call_classifiers: bool,
    keep: &dyn Fn(SmallVec<[ResolvedName<'db>; 1]>) -> SmallVec<[ResolvedName<'db>; 1]>,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    members_of_enclosing(
        db,
        func.file(db),
        &enclosing_type_ids(db, func),
        name,
        ns,
        enforce_visibility,
        kotlin_call_classifiers,
        keep,
    )
}

/// The members and nested types named `name` of the first of `enclosing`,
/// innermost first, that has any, own or inherited.
#[expect(
    clippy::too_many_arguments,
    reason = "internal helper shared by body and class-scope entry points"
)]
pub(super) fn members_of_enclosing<'db>(
    db: &'db dyn Db,
    from_file: FileId,
    enclosing: &[TypeId<'db>],
    name: &str,
    ns: Namespace,
    enforce_visibility: bool,
    kotlin_call_classifiers: bool,
    keep: &dyn Fn(SmallVec<[ResolvedName<'db>; 1]>) -> SmallVec<[ResolvedName<'db>; 1]>,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    let source = db.lookup_file(from_file);
    let is_kotlin = source.is_some_and(|sf| sf.language(db).is_kotlin());
    let include_types = ns != Namespace::Value;
    let want_values = ns != Namespace::Type;
    let from_package = source
        .map(|sf| shared::package_to_string(&vlie_item_tree::queries::file_header(db, sf).package))
        .unwrap_or_default();

    for &owner in enclosing {
        if is_kotlin && want_values && !kotlin_call_classifiers {
            let found = keep(members_over_type_closure_instance(
                db,
                owner,
                name,
                from_file,
                enforce_visibility,
            ));
            if !found.is_empty() {
                return found;
            }
        }
        let mut raw = if want_values {
            members_over_type_closure_impl(db, owner, name, from_file, enforce_visibility)
        } else {
            SmallVec::new()
        };
        if include_types {
            extend_nested_types(
                db,
                owner,
                name,
                from_file,
                &from_package,
                enforce_visibility,
                &mut raw,
            );
        }
        let found = keep(raw);
        if !found.is_empty() {
            return found;
        }
        if want_values {
            let found = companion_members(db, owner, name, from_file, enforce_visibility, keep);
            if !found.is_empty() {
                return found;
            }
        }
        if is_kotlin && include_types {
            let alias = vlie_item_tree::TypeRef::named([], vlie_item_tree::Name::new(name));
            let found = vlie_declarations_kotlin::enclosing_type_alias_named(
                db,
                from_file,
                &[owner],
                &alias,
            )
            .filter(|&alias| {
                !kotlin_call_classifiers
                    || vlie_declarations_kotlin::type_alias_api_availability(db, from_file, alias)
                        .available_at(
                            vlie_salsa::kotlin_api_version(db, from_file),
                            vlie_declaration_index::KotlinApiUseSite::Read,
                        )
            })
            .and_then(|alias| kotlin_scopes::aliased_class(db, from_file, alias))
            .map(|class| smallvec![ResolvedName::Type(class)])
            .map(keep)
            .unwrap_or_default();
            if !found.is_empty() {
                return found;
            }
        }
    }
    SmallVec::new()
}

/// Append declared or inherited nested types of `owner` named `name`, filtered
/// by visibility when `enforce_visibility` is set.
fn extend_nested_types<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    name: &str,
    from_file: FileId,
    from_package: &str,
    enforce_visibility: bool,
    out: &mut SmallVec<[ResolvedName<'db>; 1]>,
) {
    let view = vlie_declaration_index::ClassViewKey::of_file(db, from_file);
    let nested: SmallVec<[TypeId<'db>; 1]> = if let Some(own) =
        vlie_declaration_index::declared_nested_type_id_in(db, view, owner, name)
    {
        smallvec![own]
    } else {
        crate::inherited_nested_types_in(db, view, owner, name)
            .into_iter()
            .map(|(class, _)| class)
            .collect()
    };
    out.extend(
        nested
            .into_iter()
            .filter(|&class| {
                !enforce_visibility || type_is_visible(db, class, from_file, from_package)
            })
            .map(ResolvedName::Type),
    );
}

/// The members named `name` a Kotlin class's code sees through companion
/// objects: those of the class's own companion, or else of the nearest
/// superclass or interface whose companion has any `keep` leaves.
fn companion_members<'db>(
    db: &'db dyn Db,
    class: TypeId<'db>,
    name: &str,
    from_file: FileId,
    enforce_visibility: bool,
    keep: &dyn Fn(SmallVec<[ResolvedName<'db>; 1]>) -> SmallVec<[ResolvedName<'db>; 1]>,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    let kotlin = db
        .lookup_file(from_file)
        .is_some_and(|file| matches!(file.language(db), Language::Kotlin | Language::KotlinScript));
    if !kotlin {
        return SmallVec::new();
    }
    let view = vlie_declaration_index::ClassViewKey::of_file(db, from_file);
    let mut seen = FxHashSet::default();
    let mut level = vec![class];
    while !level.is_empty() {
        let mut above = Vec::new();
        for class in level {
            if !seen.insert(class) {
                continue;
            }
            if let Some(companion) = vlie_declaration_index::companion_type_id_in(db, view, class) {
                let found = keep(members_over_type_closure_impl(
                    db,
                    companion,
                    name,
                    from_file,
                    enforce_visibility,
                ));
                if !found.is_empty() {
                    return found;
                }
            }
            above.extend(supertypes_of(db, from_file, class));
        }
        level = above;
    }
    SmallVec::new()
}
