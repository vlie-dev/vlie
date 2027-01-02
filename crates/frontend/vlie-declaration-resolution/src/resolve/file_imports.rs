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
    is_resolved_name_visible,
};
use super::{is_kotlin_callable_available_at, kotlin_scopes};

/// What one simple name can denote.
type Names<'db> = SmallVec<[ResolvedName<'db>; 1]>;

/// What a lookup through a file's imports asks of them.
#[derive(Clone, Copy)]
pub struct ImportLookup {
    /// The namespace of the name.
    pub ns: Namespace,
    /// Whether a declaration hidden from the file drops out.
    pub enforce_visibility: bool,
    /// Whether a Kotlin file's default imports are a scope.
    pub default_imports: bool,
    pub use_site: vlie_declaration_index::KotlinApiUseSite,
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
            use_site: vlie_declaration_index::KotlinApiUseSite::Read,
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
///
/// In Java a variable or method and a type of one name are found apart (JLS
/// 6.4.1, 6.5.2), so neither hides the other in a later step: the answer is the
/// values of the first step that has any and then the types of the first that
/// has any, which is the order an ambiguous name is read in (JLS 6.4.2).
pub fn resolve_name_via_import_map<'db>(
    db: &'db dyn Db,
    map: &FileImportMap<'db>,
    from_file: FileId,
    name: &str,
    asks: ImportLookup,
    keep: &dyn Fn(Names<'db>) -> Names<'db>,
) -> Names<'db> {
    let ImportLookup {
        ns,
        enforce_visibility,
        default_imports,
        use_site,
    } = asks;
    let from_package = shared::package_to_string(&map.package);
    let mut single = Names::new();
    if let Some(targets) = map.explicit.get(name) {
        let kotlin_api = map
            .language
            .is_kotlin()
            .then(|| vlie_salsa::kotlin_api_version(db, from_file));
        let results: Names<'db> = targets
            .iter()
            .filter(|target| {
                if let (Some(api), ImportTarget::TypeAlias(alias)) = (kotlin_api, target)
                    && ns != Namespace::Type
                {
                    return vlie_declarations_kotlin::type_alias_api_availability(
                        db, from_file, *alias,
                    )
                    .available_at(api, vlie_declaration_index::KotlinApiUseSite::Read);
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
        single = keep(shared::filter_ns(results, ns));
    }

    if map.language.is_kotlin() {
        if !single.is_empty() {
            return single;
        }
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

    let (types, mut found): (Names<'db>, Names<'db>) = single.into_iter().partition(is_type);
    let file = JavaFile::new(db, from_file, &from_package);
    if ns != Namespace::Type && found.is_empty() {
        found = file.star_values(map, name, enforce_visibility, keep);
    }
    if ns != Namespace::Value {
        found.extend(if types.is_empty() {
            file.type_in_scope(map, name, enforce_visibility, keep)
        } else {
            types
        });
    }
    found
}

fn is_type(name: &ResolvedName<'_>) -> bool {
    matches!(name, ResolvedName::Type(_))
}

/// What the simple name `name` denotes in the Java file of `map` where no
/// inner scope declares it: the values its single or else its static on-demand
/// imports bring in, and then the types of its single imports, its package, its
/// on-demand imports or its module imports, the first of them that has any
/// (JLS 6.4.1, 7.5).
///
/// Unlike lookup, which finds no type where on-demand imports give two, this
/// returns every distinct candidate of the winning tier, so an import rewrite
/// can detect ambiguity changes.
pub fn java_file_scope<'db>(
    db: &'db dyn Db,
    map: &FileImportMap<'db>,
    name: &str,
    ns: Namespace,
) -> Names<'db> {
    let from = map.file;
    let from_package = shared::package_to_string(&map.package);
    let visible =
        |r: &ResolvedName<'db>| is_resolved_name_visible(db, r, from, &from_package, true);
    let single: Names<'db> = map
        .explicit
        .get(name)
        .into_iter()
        .flatten()
        .filter_map(|target| import_target_to_resolved(db, from, target))
        .filter(visible)
        .collect();
    let (mut types, mut found): (Names<'db>, Names<'db>) =
        shared::filter_ns(single, ns).into_iter().partition(is_type);
    let file = JavaFile::new(db, from, &from_package);
    if ns != Namespace::Type && found.is_empty() {
        found = file.star_values(map, name, true, &|members| members);
    }
    if ns != Namespace::Value && types.is_empty() {
        types = file.package_types_named(name, true);
        if types.is_empty() {
            types = [&map.on_demand, &map.module_on_demand]
                .into_iter()
                .map(|stars| file.star_types(stars, name, true))
                .find(|types| !types.is_empty())
                .unwrap_or_default()
                .into_iter()
                .map(ResolvedName::Type)
                .collect();
        }
    }
    found.extend(types);
    found
}

/// The Java file that looks a name up in its package and its on-demand
/// imports.
struct JavaFile<'a, 'db> {
    db: &'db dyn Db,
    file: FileId,
    package: &'a str,
    view: vlie_declaration_index::ClassViewKey<'db>,
    index: vlie_declaration_index::ScopedTypeIndex<'db>,
}

impl<'a, 'db> JavaFile<'a, 'db> {
    fn new(db: &'db dyn Db, file: FileId, package: &'a str) -> Self {
        Self {
            db,
            file,
            package,
            view: vlie_declaration_index::ClassViewKey::of_file(db, file),
            index: vlie_declaration_index::ScopedTypeIndex::new(db, file),
        }
    }

    /// The top-level types `name` of `package` that `usable` accepts: those
    /// of workspace source, or else the one of the classpath.
    fn package_types(
        &self,
        package: &str,
        name: &str,
        usable: &dyn Fn(TypeId<'db>) -> bool,
    ) -> SmallVec<[TypeId<'db>; 1]> {
        let source: SmallVec<[TypeId<'db>; 1]> = self
            .index
            .lookup(package, name)
            .iter()
            .copied()
            .filter(|&class| usable(class))
            .collect();
        if !source.is_empty() {
            return source;
        }
        vlie_declaration_index::classpath_type_id_from(self.db, self.file, package, name)
            .filter(|&class| usable(class))
            .into_iter()
            .collect()
    }

    /// Whether an on-demand import of this file brings `class` in, which the
    /// whole package has to be able to use (JLS 7.5.2, 7.5.4, 6.6.2).
    fn imports(&self, class: TypeId<'db>) -> bool {
        crate::type_imports::is_java_importable_type(self.db, self.view, class, self.package)
    }

    /// The types `name` that the on-demand imports `stars` name, once each,
    /// without `importable_only` those that the file can't use too.
    fn star_types(
        &self,
        stars: &[StarImport<'db>],
        name: &str,
        importable_only: bool,
    ) -> SmallVec<[TypeId<'db>; 1]> {
        let usable = |class: TypeId<'db>| !importable_only || self.imports(class);
        let mut found: SmallVec<[TypeId<'db>; 1]> = SmallVec::new();
        for star in stars {
            let types: SmallVec<[TypeId<'db>; 1]> = match &star.source {
                StarImportSource::Package(package) => {
                    self.package_types(&shared::join_package(package), name, &usable)
                }
                // A type-import-on-demand brings in the member types its type
                // declares (JLS 7.5.2).
                StarImportSource::Type(owner) => {
                    vlie_declaration_index::declared_nested_type_id_in(
                        self.db, self.view, *owner, name,
                    )
                    .into_iter()
                    .collect()
                }
                // A static one brings in the inherited ones too (JLS 7.5.4).
                StarImportSource::Static(owner) => {
                    crate::import_map::static_types_of(self.db, self.view, *owner, name)
                }
                StarImportSource::Alias(_) => SmallVec::new(),
            };
            for class in types {
                if usable(class) && !found.contains(&class) {
                    found.push(class);
                }
            }
        }
        found
    }

    /// The fields and methods `name` that `star` brings in: the accessible
    /// static ones its type declares or inherits (JLS 7.5.4).
    fn star_members(
        &self,
        star: &StarImport<'db>,
        name: &str,
        enforce_visibility: bool,
    ) -> Names<'db> {
        let StarImportSource::Static(owner) = star.source else {
            return SmallVec::new();
        };
        let mut members =
            members_over_type_closure_impl(self.db, owner, name, self.file, enforce_visibility);
        members
            .retain(|member| is_java_static_importable(self.db, self.file, self.package, member));
        members
    }

    /// The one type `name` that the on-demand imports of `map` bring in.
    /// `None` where they bring in two, which makes a use of the name ambiguous
    /// (JLS 6.5.5.1). A module import is asked last, because every other one
    /// shadows it (JLS 6.4.1). With `hidden`, a type the file can't use is the
    /// answer where no import gives one it can.
    fn on_demand_type(
        &self,
        map: &FileImportMap<'db>,
        name: &str,
        hidden: bool,
    ) -> Option<TypeId<'db>> {
        let mut unusable = None;
        for stars in [&map.on_demand, &map.module_on_demand] {
            let types = self.star_types(stars, name, !hidden);
            let mut usable = types
                .iter()
                .filter(|&&class| !hidden || self.imports(class));
            match (usable.next(), usable.next()) {
                (Some(&class), None) => return Some(class),
                (Some(_), Some(_)) => return None,
                (None, _) => unusable = unusable.or(types.first().copied()),
            }
        }
        unusable
    }

    /// The types `name` of the file's own package.
    fn package_types_named(&self, name: &str, enforce_visibility: bool) -> Names<'db> {
        self.package_types(self.package, name, &|class| {
            is_resolved_name_visible(
                self.db,
                &ResolvedName::Type(class),
                self.file,
                self.package,
                enforce_visibility,
            )
        })
        .into_iter()
        .map(ResolvedName::Type)
        .collect()
    }

    /// The types `name` that the file's package declares, or else the one its
    /// on-demand imports bring in, as far as `keep` takes them.
    fn type_in_scope(
        &self,
        map: &FileImportMap<'db>,
        name: &str,
        enforce_visibility: bool,
        keep: &dyn Fn(Names<'db>) -> Names<'db>,
    ) -> Names<'db> {
        let own = keep(self.package_types_named(name, enforce_visibility));
        if !own.is_empty() {
            return own;
        }
        self.on_demand_type(map, name, !enforce_visibility)
            .map(|class| keep(smallvec![ResolvedName::Type(class)]))
            .unwrap_or_default()
    }

    /// The fields and then the methods `name` that the static on-demand
    /// imports of `map` bring in. Two fields make a use of the name ambiguous,
    /// and the methods of every import overload each other (JLS 15.12.1).
    ///
    /// `keep` sees what each import gives apart, so a caller can reject a field
    /// and still be offered a later import's method.
    fn star_values(
        &self,
        map: &FileImportMap<'db>,
        name: &str,
        enforce_visibility: bool,
        keep: &dyn Fn(Names<'db>) -> Names<'db>,
    ) -> Names<'db> {
        let mut fields = Names::new();
        let mut methods = Names::new();
        for star in &map.on_demand {
            for member in keep(self.star_members(star, name, enforce_visibility)) {
                let found = if is_method_member(self.db, self.file, &member) {
                    &mut methods
                } else {
                    &mut fields
                };
                if !found.contains(&member) {
                    found.push(member);
                }
            }
        }
        fields.extend(methods);
        fields
    }
}
