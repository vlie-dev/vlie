// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! File-level import-map, same-package, on-demand star, implicit, and module
//! import lookups (steps 5-7 of simple-name resolution).

use smallvec::{SmallVec, smallvec};
use vlie_salsa::{Db, FileId, TypeId};

use crate::import_map::FileImportMap;
use crate::types::{ImportTarget, Namespace, ResolvedName, StarImport, StarImportSource};

use super::member_closure::members_over_type_closure_impl;
use super::shared;
use super::visibility::{
    import_target_to_resolved, is_java_static_importable, is_method_member,
    is_resolved_name_visible, is_static_imported_member,
};
use super::{is_kotlin_callable_available_at, kotlin_scopes};

/// What a lookup through a file's imports asks of them.
#[derive(Clone, Copy)]
pub(super) struct ImportLookup {
    /// The namespace of the name.
    pub(super) ns: Namespace,
    /// Whether a declaration hidden from the file drops out.
    pub(super) enforce_visibility: bool,
    /// Whether a Kotlin file's default imports are a scope.
    pub(super) default_imports: bool,
    pub(super) use_site: vlie_def::KotlinApiUseSite,
}

/// Resolve a simple type name `name` in Kotlin constructor-call position
/// (`C(...)`) through `map`'s imports, package, and star imports, skipping
/// any typealias whose `@SinceKotlin` requirement exceeds `from_file`'s
/// effective Kotlin API version.
pub fn resolve_callable_type_name<'db>(
    db: &'db dyn Db,
    map: &FileImportMap<'db>,
    from_file: FileId,
    name: &str,
) -> Option<TypeId<'db>> {
    resolve_name_via_import_map(
        db,
        map,
        from_file,
        name,
        ImportLookup {
            ns: Namespace::Both,
            enforce_visibility: false,
            default_imports: true,
            use_site: vlie_def::KotlinApiUseSite::Read,
        },
        &|c| shared::filter_ns(c, Namespace::Type),
    )
    .into_iter()
    .find_map(|resolved| match resolved {
        ResolvedName::Type(tid) => Some(tid),
        _ => None,
    })
}

/// Steps 5-7: explicit imports, same-package declarations, then `on_demand`
/// (star and implicit imports) and `module_on_demand`.
pub(super) fn resolve_name_via_import_map<'db>(
    db: &'db dyn Db,
    map: &FileImportMap<'db>,
    from_file: FileId,
    name: &str,
    asks: ImportLookup,
    keep: &dyn Fn(SmallVec<[ResolvedName<'db>; 1]>) -> SmallVec<[ResolvedName<'db>; 1]>,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    let ImportLookup {
        ns,
        enforce_visibility,
        default_imports,
        use_site,
    } = asks;
    let from_package = shared::package_to_string(&map.package);
    if let Some(targets) = map.explicit.get(name) {
        let kotlin_api = map
            .language
            .is_kotlin()
            .then(|| vlie_salsa::kotlin_api_version(db, from_file));
        let results: SmallVec<[ResolvedName<'db>; 1]> = targets
            .iter()
            .filter(|target| {
                if let (Some(api), ImportTarget::TypeAlias(alias)) = (kotlin_api, target)
                    && ns != Namespace::Type
                {
                    return vlie_def::type_alias_api_availability(db, from_file, *alias)
                        .available_at(api, vlie_def::KotlinApiUseSite::Read);
                }
                true
            })
            .filter_map(|target| import_target_to_resolved(db, from_file, target))
            .map(|r| kotlin_scopes::source_facade_member_as_name(db, r))
            .filter(|r| {
                is_kotlin_callable_available_at(db, r, from_file, use_site)
                    && is_resolved_name_visible(db, r, from_file, &from_package, enforce_visibility)
            })
            .collect();
        let results = keep(shared::filter_ns(results, ns));
        if !results.is_empty() {
            return results;
        }
    }

    if map.language.is_kotlin() {
        return kotlin_scopes::KotlinScopes {
            db,
            map,
            from_file,
            from_package: &from_package,
            ns,
            enforce_visibility,
            default_imports,
            use_site,
        }
        .resolve(name, keep);
    }

    let index = vlie_def::ScopedTypeIndex::new(db, from_file);
    let results = keep(java_package_types(
        db,
        from_file,
        &from_package,
        &from_package,
        name,
        ns,
        enforce_visibility,
        false,
        &index,
    ));
    if !results.is_empty() {
        return results;
    }

    resolve_name_on_demand(
        db,
        map,
        from_file,
        &from_package,
        name,
        ns,
        enforce_visibility,
        &index,
        keep,
    )
}

/// What the simple name `name` denotes in the Java file of `map` where no
/// inner scope declares it: its single imports, then the types of its
/// package, then all candidates of every on-demand import, then all candidates
/// of every module import (JLS 6.4.1, 7.5).
///
/// Unlike lookup, which stops at the first matching import or suppresses
/// ambiguous on-demand types, this returns every distinct candidate in the
/// winning tier so an import rewrite can detect ambiguity changes.
pub fn java_file_scope<'db>(
    db: &'db dyn Db,
    map: &FileImportMap<'db>,
    name: &str,
    ns: Namespace,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    let from = map.file;
    let from_package = shared::package_to_string(&map.package);
    let visible =
        |r: &ResolvedName<'db>| is_resolved_name_visible(db, r, from, &from_package, true);
    if let Some(targets) = map.explicit.get(name) {
        let results = shared::filter_ns(
            targets
                .iter()
                .filter_map(|target| import_target_to_resolved(db, from, target))
                .filter(|r| visible(r))
                .collect(),
            ns,
        );
        if !results.is_empty() {
            return results;
        }
    }
    let index = vlie_def::ScopedTypeIndex::new(db, from);
    let package_types = java_package_types(
        db,
        from,
        &from_package,
        &from_package,
        name,
        ns,
        true,
        false,
        &index,
    );
    if !package_types.is_empty() {
        return package_types;
    }
    let mut found: SmallVec<[ResolvedName<'db>; 1]> = SmallVec::new();
    for star in &map.on_demand {
        for candidate in star_import_candidates(
            db,
            star,
            from,
            &from_package,
            name,
            ns,
            true,
            true,
            &index,
        ) {
            if !found.contains(&candidate) {
                found.push(candidate);
            }
        }
    }
    if found.is_empty() && ns != Namespace::Value {
        for star in &map.module_on_demand {
            for candidate in star_import_candidates(
                db,
                star,
                from,
                &from_package,
                name,
                ns,
                true,
                true,
                &index,
            ) {
                if !found.contains(&candidate) {
                    found.push(candidate);
                }
            }
        }
    }
    found
}

/// Whether `class` is visible to a Java import or same-package lookup.
///
/// On-demand and module imports (`on_demand = true`) enforce JLS 7.5.2 / 7.5.4
/// / 6.6.2 importability (via [`crate::type_imports::is_java_importable_type`]),
/// rejecting cross-package `protected` member types while accepting JVM-public
/// Kotlin `internal` source classes. Same-package lookups use file visibility.
fn java_type_eligible<'db>(
    db: &'db dyn Db,
    from_file: FileId,
    from_package: &str,
    class: TypeId<'db>,
    enforce_visibility: bool,
    on_demand: bool,
) -> bool {
    if !enforce_visibility {
        return true;
    }
    if on_demand {
        let view = vlie_def::ClassViewKey::of_file(db, from_file);
        crate::type_imports::is_java_importable_type(db, view, class, from_package)
    } else {
        is_resolved_name_visible(
            db,
            &ResolvedName::Type(class),
            from_file,
            from_package,
            true,
        )
    }
}

/// Top-level types named `name` in `package` visible to `from_file`: workspace
/// source declarations first, then classpath declarations.
#[expect(
    clippy::too_many_arguments,
    reason = "internal helper threading package lookup context"
)]
fn java_package_types<'db>(
    db: &'db dyn Db,
    from_file: FileId,
    from_package: &str,
    package: &str,
    name: &str,
    ns: Namespace,
    enforce_visibility: bool,
    on_demand: bool,
    index: &vlie_def::ScopedTypeIndex<'db>,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    if ns == Namespace::Value {
        return SmallVec::new();
    }
    let hits = index.lookup(package, name);
    let results: SmallVec<[ResolvedName<'db>; 1]> = hits
        .iter()
        .copied()
        .filter(|&t| {
            java_type_eligible(
                db,
                from_file,
                from_package,
                t,
                enforce_visibility,
                on_demand,
            )
        })
        .map(ResolvedName::Type)
        .collect();
    if !results.is_empty() {
        return results;
    }
    vlie_def::classpath_type_id_from(db, from_file, package, name)
        .filter(|&t| {
            java_type_eligible(
                db,
                from_file,
                from_package,
                t,
                enforce_visibility,
                on_demand,
            )
        })
        .map(ResolvedName::Type)
        .into_iter()
        .collect()
}

/// Candidates contributed by a single Java on-demand or module star import.
///
/// When `collect_all_types` is `true`, ambiguous inherited static member types
/// are all returned so callers can detect ambiguity; when `false`, only a
/// unique static member type is returned.
#[expect(
    clippy::too_many_arguments,
    reason = "internal helper shared by resolve_name_on_demand and java_file_scope"
)]
fn star_import_candidates<'db>(
    db: &'db dyn Db,
    star: &StarImport<'db>,
    from_file: FileId,
    from_package: &str,
    name: &str,
    ns: Namespace,
    enforce_visibility: bool,
    collect_all_types: bool,
    index: &vlie_def::ScopedTypeIndex<'db>,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    match &star.source {
        StarImportSource::Package(_) if ns == Namespace::Value => SmallVec::new(),
        StarImportSource::Package(pkg) => {
            let pkg_str = shared::join_package(pkg);
            java_package_types(
                db,
                from_file,
                from_package,
                &pkg_str,
                name,
                ns,
                enforce_visibility,
                true,
                index,
            )
        }
        StarImportSource::Type(type_id) => {
            // JLS 7.5.2: a Java non-static type-import-on-demand imports
            // accessible declared member types only.
            if ns == Namespace::Value {
                return SmallVec::new();
            }
            let view = vlie_def::ClassViewKey::of_file(db, from_file);
            vlie_def::declared_nested_type_id_in(db, view, *type_id, name)
                .filter(|&t| {
                    java_type_eligible(db, from_file, from_package, t, enforce_visibility, true)
                })
                .map(ResolvedName::Type)
                .into_iter()
                .collect()
        }
        StarImportSource::Static(type_id) => {
            // JLS 7.5.4: a static-import-on-demand imports all accessible
            // declared and inherited static members, including static member
            // types.
            let mut results: SmallVec<[ResolvedName<'db>; 1]> = if ns != Namespace::Type {
                let mut members = members_over_type_closure_impl(
                    db,
                    *type_id,
                    name,
                    from_file,
                    enforce_visibility,
                );
                members.retain(|r| is_java_static_importable(db, from_file, from_package, r));
                members
            } else {
                SmallVec::new()
            };
            if ns != Namespace::Value {
                let view = vlie_def::ClassViewKey::of_file(db, from_file);
                let nested: SmallVec<[TypeId<'db>; 1]> = if let Some(own) =
                    vlie_def::declared_nested_type_id_in(db, view, *type_id, name)
                {
                    smallvec![own]
                } else {
                    crate::inherited_nested_types_in(db, view, *type_id, name)
                        .into_iter()
                        .map(|(class, _)| class)
                        .collect()
                };
                let eligible: SmallVec<[ResolvedName<'db>; 1]> = nested
                    .into_iter()
                    .filter(|&t| {
                        is_static_imported_member(db, from_file, &ResolvedName::Type(t))
                            && java_type_eligible(
                                db,
                                from_file,
                                from_package,
                                t,
                                enforce_visibility,
                                true,
                            )
                    })
                    .map(ResolvedName::Type)
                    .collect();
                if collect_all_types || eligible.len() == 1 {
                    results.extend(eligible);
                }
            }
            shared::filter_ns(results, ns)
        }
    }
}

/// The Java `on_demand` tiers of `resolve_name_via_import_map`: star imports,
/// implicit imports, and module imports, scanned in a single pass with inline
/// JLS 6.4.1 / 7.5.2 / 7.5.5 ambiguity tracking.
///
/// Applies `keep` per star import so candidates rejected by the caller (for
/// example, a static field rejected by Java callee lookup) do not prevent a
/// later star import from supplying a matching candidate.
#[expect(
    clippy::too_many_arguments,
    reason = "parameters not yet grouped; #865"
)]
fn resolve_name_on_demand<'db>(
    db: &'db dyn Db,
    map: &FileImportMap<'db>,
    from_file: FileId,
    from_package: &str,
    name: &str,
    ns: Namespace,
    enforce_visibility: bool,
    index: &vlie_def::ScopedTypeIndex<'db>,
    keep: &dyn Fn(SmallVec<[ResolvedName<'db>; 1]>) -> SmallVec<[ResolvedName<'db>; 1]>,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    if ns == Namespace::Value {
        let mut static_methods: SmallVec<[ResolvedName<'db>; 1]> = SmallVec::new();
        for star in &map.on_demand {
            if !matches!(star.source, StarImportSource::Static(_)) {
                continue;
            }
            let results = keep(star_import_candidates(
                db,
                star,
                from_file,
                from_package,
                name,
                ns,
                enforce_visibility,
                false,
                index,
            ));
            if results.is_empty() {
                continue;
            }
            if results.iter().all(|r| is_method_member(db, from_file, r)) {
                static_methods.extend(results);
            } else {
                return results;
            }
        }
        return static_methods;
    }

    let mut static_methods: SmallVec<[ResolvedName<'db>; 1]> = SmallVec::new();
    let mut first_value: Option<(usize, SmallVec<[ResolvedName<'db>; 1]>)> = None;
    let mut first_type: Option<(usize, TypeId<'db>)> = None;
    let mut importable_types: SmallVec<[TypeId<'db>; 1]> = SmallVec::new();
    let mut ambiguous_type = false;
    let view = (!enforce_visibility).then(|| vlie_def::ClassViewKey::of_file(db, from_file));

    for (idx, star) in map.on_demand.iter().enumerate() {
        let candidates = star_import_candidates(
            db,
            star,
            from_file,
            from_package,
            name,
            ns,
            enforce_visibility,
            true,
            index,
        );
        if candidates.is_empty() {
            continue;
        }
        let mut values: SmallVec<[ResolvedName<'db>; 1]> = SmallVec::new();
        for candidate in candidates {
            match candidate {
                ResolvedName::Type(tid) => {
                    if first_type.is_none() {
                        first_type = Some((idx, tid));
                    }
                    let importable = match view {
                        None => true,
                        Some(v) => crate::type_imports::is_java_importable_type(
                            db,
                            v,
                            tid,
                            from_package,
                        ),
                    };
                    if importable && !importable_types.contains(&tid) {
                        importable_types.push(tid);
                        if importable_types.len() > 1 {
                            ambiguous_type = true;
                        }
                    }
                }
                other => values.push(other),
            }
        }
        if !values.is_empty() {
            let kept = keep(values);
            if !kept.is_empty() {
                if matches!(star.source, StarImportSource::Static(_))
                    && kept.iter().all(|r| is_method_member(db, from_file, r))
                {
                    static_methods.extend(kept);
                } else if first_value.is_none() {
                    first_value = Some((idx, kept));
                }
            }
        }
    }

    let winning_type = (!ambiguous_type)
        .then_some(first_type)
        .flatten()
        .and_then(|(idx, tid)| {
            let kept = keep(smallvec![ResolvedName::Type(tid)]);
            (!kept.is_empty()).then_some((idx, kept))
        });

    match (first_value, winning_type) {
        (Some((v_idx, mut vals)), Some((t_idx, types))) => {
            if v_idx == t_idx {
                vals.extend(types);
                return vals;
            }
            return if t_idx < v_idx { types } else { vals };
        }
        (Some((_, vals)), None) => return vals,
        (None, Some((_, types))) => return types,
        (None, None) => {}
    }

    if !static_methods.is_empty() {
        return static_methods;
    }

    // JLS 7.5.5: a type a module import brings in, searched last because
    // every other import shadows it.
    if !importable_types.is_empty() {
        return SmallVec::new();
    }

    let mut module_first: Option<TypeId<'db>> = None;
    let mut module_importable: SmallVec<[TypeId<'db>; 1]> = SmallVec::new();
    for star in &map.module_on_demand {
        for candidate in star_import_candidates(
            db,
            star,
            from_file,
            from_package,
            name,
            ns,
            enforce_visibility,
            true,
            index,
        ) {
            let ResolvedName::Type(tid) = candidate else {
                continue;
            };
            if module_first.is_none() {
                module_first = Some(tid);
            }
            let importable = match view {
                None => true,
                Some(v) => {
                    crate::type_imports::is_java_importable_type(db, v, tid, from_package)
                }
            };
            if importable && !module_importable.contains(&tid) {
                module_importable.push(tid);
                if module_importable.len() > 1 {
                    return SmallVec::new();
                }
            }
        }
    }
    module_first
        .map(|tid| keep(smallvec![ResolvedName::Type(tid)]))
        .unwrap_or_default()
}
