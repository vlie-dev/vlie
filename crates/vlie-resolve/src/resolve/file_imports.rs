// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! File-level import-map, same-package, on-demand star, implicit, and module
//! import lookups (steps 5-7 of simple-name resolution).

use smallvec::SmallVec;
use vlie_salsa::{Db, FileId, Language};

use crate::import_map::FileImportMap;
use crate::types::{Namespace, ResolvedName, StarImport, StarImportSource};

use super::kotlin_scopes;
use super::member_closure::members_over_type_closure_impl;
use super::shared;
use super::visibility::{
    import_target_to_resolved, is_method_member, is_resolved_name_visible,
    is_static_imported_member,
};

/// What a lookup through a file's imports asks of them.
#[derive(Clone, Copy)]
pub(super) struct ImportLookup {
    /// The namespace of the name.
    pub(super) ns: Namespace,
    /// Whether a declaration hidden from the file drops out.
    pub(super) enforce_visibility: bool,
    /// Whether a Kotlin file's default imports are a scope.
    pub(super) default_imports: bool,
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
    } = asks;
    let from_package = shared::package_to_string(&map.package);
    if let Some(targets) = map.explicit.get(name) {
        let results: SmallVec<[ResolvedName<'db>; 1]> = targets
            .iter()
            .filter_map(|target| import_target_to_resolved(db, from_file, target))
            .map(|r| kotlin_scopes::source_facade_member_as_name(db, r))
            .filter(|r| {
                is_resolved_name_visible(db, r, from_file, &from_package, enforce_visibility)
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
        &index,
    ));
    if !results.is_empty() {
        return results;
    }

    keep(resolve_name_on_demand(
        db,
        map,
        from_file,
        &from_package,
        name,
        ns,
        enforce_visibility,
        &index,
    ))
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
            false,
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
                false,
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
    index: &vlie_def::ScopedTypeIndex<'db>,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    if ns == Namespace::Value {
        return SmallVec::new();
    }
    let hits = index.lookup(package, name);
    let results: SmallVec<[ResolvedName<'db>; 1]> = hits
        .iter()
        .map(|t| ResolvedName::Type(*t))
        .filter(|r| is_resolved_name_visible(db, r, from_file, from_package, enforce_visibility))
        .collect();
    if !results.is_empty() {
        return results;
    }
    vlie_def::classpath_type_id_from(db, from_file, package, name)
        .map(ResolvedName::Type)
        .filter(|r| is_resolved_name_visible(db, r, from_file, from_package, enforce_visibility))
        .into_iter()
        .collect()
}

/// Candidates contributed by a single Java on-demand or module star import.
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
    ambiguous_java_type: bool,
    index: &vlie_def::ScopedTypeIndex<'db>,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    match &star.source {
        StarImportSource::Package(_) if ambiguous_java_type || ns == Namespace::Value => {
            SmallVec::new()
        }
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
                index,
            )
        }
        StarImportSource::Type(type_id) => {
            // JLS 7.5.2: a Java non-static type-import-on-demand imports
            // accessible declared member types only.
            if ambiguous_java_type || ns == Namespace::Value {
                return SmallVec::new();
            }
            let view = vlie_def::ClassViewKey::of_file(db, from_file);
            vlie_def::declared_nested_type_id_in(db, view, *type_id, name)
                .map(ResolvedName::Type)
                .filter(|r| {
                    is_resolved_name_visible(db, r, from_file, from_package, enforce_visibility)
                })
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
                members.retain(|r| is_static_imported_member(db, from_file, r));
                members
            } else {
                SmallVec::new()
            };
            if !ambiguous_java_type && ns != Namespace::Value {
                let view = vlie_def::ClassViewKey::of_file(db, from_file);
                if let Some(nested) = crate::resolve_nested_type_in(db, view, *type_id, name)
                    .type_id()
                    .map(ResolvedName::Type)
                    .filter(|r| {
                        is_static_imported_member(db, from_file, r)
                            && is_resolved_name_visible(
                                db,
                                r,
                                from_file,
                                from_package,
                                enforce_visibility,
                            )
                    })
                {
                    results.push(nested);
                }
            }
            shared::filter_ns(results, ns)
        }
    }
}

/// The `on_demand` tiers of `resolve_name_via_import_map`: star imports,
/// implicit imports, and module imports.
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
) -> SmallVec<[ResolvedName<'db>; 1]> {
    let ambiguous_java_type = map.language == Language::Java
        && ns != Namespace::Value
        && crate::on_demand_types(db, map, name).len() > 1;
    let mut static_methods: SmallVec<[ResolvedName<'db>; 1]> = SmallVec::new();
    for star in &map.on_demand {
        let results = star_import_candidates(
            db,
            star,
            from_file,
            from_package,
            name,
            ns,
            enforce_visibility,
            ambiguous_java_type,
            index,
        );
        if results.is_empty() {
            continue;
        }
        if matches!(star.source, StarImportSource::Static(_))
            && results.iter().all(|r| is_method_member(db, from_file, r))
        {
            static_methods.extend(results);
        } else {
            return results;
        }
    }

    // JLS 7.5.5: a type a module import brings in, searched last because
    // every other import shadows it.
    if static_methods.is_empty() && !ambiguous_java_type && ns != Namespace::Value {
        for star in &map.module_on_demand {
            let results = star_import_candidates(
                db,
                star,
                from_file,
                from_package,
                name,
                ns,
                enforce_visibility,
                false,
                index,
            );
            if !results.is_empty() {
                return results;
            }
        }
    }

    static_methods
}
