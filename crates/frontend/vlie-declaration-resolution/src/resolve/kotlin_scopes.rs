// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The scopes of a Kotlin file outside its classes and below its named
//! imports: the file's package, the default named imports, the star imports it
//! writes and the default star imports. Every declaration of a name in one scope is a candidate of the
//! same rank, whichever file or library declares it, and a scope hides the
//! ones after it.

use smallvec::SmallVec;
use vlie_declaration_index::TypeAliasLoc;
use vlie_salsa::{Db, FileId, Language, TypeId};

use crate::import_map::FileImportMap;
use crate::types::{Namespace, ResolvedName, StarImport, StarImportSource};

use super::is_kotlin_callable_available_at;
use super::member_closure::members_over_type_closure_impl;
use super::shared;
use super::visibility::{
    is_method_member, is_resolved_name_visible, is_static_imported_member, visible_by_origin,
};

type Names<'db> = SmallVec<[ResolvedName<'db>; 1]>;

/// The scopes of one Kotlin file, and what a lookup in them asks for.
pub struct KotlinScopes<'a, 'db> {
    pub db: &'db dyn Db,
    pub map: &'a FileImportMap<'db>,
    pub from_file: FileId,
    pub from_package: &'a str,
    pub ns: Namespace,
    pub enforce_visibility: bool,
    /// Whether the default imports are scopes of the lookup.
    pub default_imports: bool,
    /// Which Kotlin API-version bounds apply to the use site.
    pub use_site: vlie_declaration_index::KotlinApiUseSite,
}

/// What one scope declares under a name.
#[derive(Default)]
struct Level<'db> {
    /// The class of the name. The first of several wins, except among the star
    /// imports the file writes ([`KotlinScopes::written_stars`]).
    class: Option<ResolvedName<'db>>,
    /// The functions, properties and enum entries of the name.
    values: Names<'db>,
}

impl<'db> KotlinScopes<'_, 'db> {
    /// The declarations of `name` in the nearest scope that has one `keep`
    /// leaves.
    pub fn resolve(&self, name: &str, keep: &dyn Fn(Names<'db>) -> Names<'db>) -> Names<'db> {
        let split = self.map.first_implicit.min(self.map.on_demand.len());
        let (written, implicit) = self.map.on_demand.split_at(split);
        let implicit = if self.default_imports { implicit } else { &[] };
        let own = || self.package(name);
        let named = || self.default_named(name);
        let written = || self.written_stars(written, name);
        let implicit = || self.stars(implicit, name);
        let levels: [&dyn Fn() -> Level<'db>; 4] = [&own, &named, &written, &implicit];
        levels
            .into_iter()
            .map(|level| keep(self.candidates(level())))
            .find(|found| !found.is_empty())
            .unwrap_or_default()
    }

    /// The candidates of one scope. A property hides a class of its name,
    /// and a function doesn't, since the class's constructors are functions
    /// too.
    fn candidates(&self, level: Level<'db>) -> Names<'db> {
        let mut names = shared::filter_ns(level.values, self.ns);
        let functions = names
            .iter()
            .all(|name| is_function(self.db, self.from_file, name));
        if functions {
            names.extend(shared::filter_ns(
                level.class.into_iter().collect(),
                self.ns,
            ));
        }
        names
    }

    /// The scope of the file's own package.
    fn package(&self, name: &str) -> Level<'db> {
        let mut level = Level::default();
        if self.ns != Namespace::Type {
            own_file_top_level_names(self.db, self.from_file, |declared, target| {
                if declared == name
                    && is_kotlin_callable_available_at(
                        self.db,
                        &target,
                        self.from_file,
                        self.use_site,
                    )
                {
                    level.values.push(target);
                }
            });
        }
        self.add_package(self.from_package, name, &mut level);
        level
    }

    /// The scope of the default named imports. Its classifiers are modeled
    /// where nothing declares them.
    fn default_named(&self, name: &str) -> Level<'db> {
        let mut level = Level::default();
        if self.default_imports
            && let Some(package) = vlie_core::kotlin_default_named_import(name)
        {
            self.add_package(package, name, &mut level);
            if self.ns != Namespace::Value && level.class.is_none() {
                level.class = vlie_declaration_index::kotlin_builtin_type_id_from(
                    self.db,
                    self.from_file,
                    name,
                )
                .map(ResolvedName::Type)
                .filter(|class| self.is_visible(class));
            }
        }
        level
    }

    /// The class the default named import of `name` brings in.
    pub fn default_named_class(&self, name: &str) -> Option<TypeId<'db>> {
        match self.default_named(name).class {
            Some(ResolvedName::Type(class)) => Some(class),
            _ => None,
        }
    }

    /// The scope of the star imports the file writes. None hides another, so
    /// a name that several of them give a class has no class there.
    fn written_stars(&self, stars: &[StarImport<'db>], name: &str) -> Level<'db> {
        let mut level = self.stars(stars, name);
        if level.class.is_none() {
            return level;
        }
        level.class =
            match vlie_declarations_kotlin::star_imported_classifier(self.db, self.from_file, name)
            {
                vlie_declarations_kotlin::ClassifierLookup::Class { type_id, .. } => {
                    Some(ResolvedName::Type(type_id)).filter(|class| self.is_visible(class))
                }
                vlie_declarations_kotlin::ClassifierLookup::Alias(alias) => {
                    self.class_of_alias(alias)
                }
                vlie_declarations_kotlin::ClassifierLookup::Ambiguous => None,
                _ => level.class,
            };
        level
    }

    /// The class a use of the typealias `alias` means, `None` where the file's
    /// Kotlin API version doesn't have the alias for a call.
    fn class_of_alias(&self, alias: TypeAliasLoc<'db>) -> Option<ResolvedName<'db>> {
        let available = self.ns == Namespace::Type
            || vlie_declarations_kotlin::type_alias_api_availability(
                self.db,
                self.from_file,
                alias,
            )
            .available_at(
                vlie_salsa::kotlin_api_version(self.db, self.from_file),
                vlie_declaration_index::KotlinApiUseSite::Read,
            );
        available
            .then(|| aliased_class(self.db, self.from_file, alias))
            .flatten()
            .map(ResolvedName::Type)
    }

    /// The scope a run of star imports makes.
    fn stars(&self, stars: &[StarImport<'db>], name: &str) -> Level<'db> {
        let mut level = Level::default();
        for star in stars {
            match &star.source {
                StarImportSource::Package(package) => {
                    self.add_package(&shared::join_package(package), name, &mut level);
                }
                // A class brings in its nested classes, its enum entries and
                // a Java class's static members, and nothing that takes an
                // instance.
                StarImportSource::Type(class) | StarImportSource::Static(class) => {
                    if self.ns != Namespace::Type {
                        let members = members_over_type_closure_impl(
                            self.db,
                            *class,
                            name,
                            self.from_file,
                            self.enforce_visibility,
                        );
                        for member in members {
                            if is_static_imported_member(self.db, self.from_file, &member)
                                && is_kotlin_callable_available_at(
                                    self.db,
                                    &member,
                                    self.from_file,
                                    self.use_site,
                                )
                            {
                                level.values.push(member);
                            }
                        }
                    }
                    if self.ns != Namespace::Value && level.class.is_none() {
                        let view =
                            vlie_declaration_index::ClassViewKey::of_file(self.db, self.from_file);
                        level.class = vlie_declaration_index::declared_nested_type_id_in(
                            self.db, view, *class, name,
                        )
                        .map(ResolvedName::Type)
                        .filter(|nested| self.is_visible(nested));
                        if level.class.is_none()
                            && let Some(alias) = vlie_declarations_kotlin::declared_type_alias(
                                self.db, view, *class, name,
                            )
                            && (!self.enforce_visibility
                                || vlie_declarations_kotlin::type_alias_decl(
                                    self.db,
                                    self.from_file,
                                    alias,
                                )
                                .is_none_or(|decl| {
                                    visible_by_origin(
                                        self.db,
                                        *class,
                                        decl.visibility,
                                        self.from_file,
                                        self.from_package,
                                    )
                                }))
                        {
                            level.class = self.class_of_alias(alias);
                        }
                    }
                }
            }
        }
        level
    }

    /// Add what `package` declares under `name` in source and on the
    /// classpath, except what the file itself declares in it.
    fn add_package(&self, package: &str, name: &str, level: &mut Level<'db>) {
        let db = self.db;
        if self.ns != Namespace::Value && level.class.is_none() {
            level.class = vlie_declaration_index::ScopedTypeIndex::new(db, self.from_file)
                .lookup(package, name)
                .iter()
                .copied()
                .map(ResolvedName::Type)
                .find(|class| self.is_visible(class))
                .or_else(|| {
                    vlie_declaration_index::classpath_type_id_from(
                        db,
                        self.from_file,
                        package,
                        name,
                    )
                    .map(ResolvedName::Type)
                    .filter(|class| self.is_visible(class))
                })
                .or_else(|| {
                    vlie_declarations_kotlin::package_type_alias(db, self.from_file, package, name)
                        .and_then(|alias| self.class_of_alias(alias))
                });
        }
        if self.ns == Namespace::Type {
            return;
        }
        let source =
            vlie_declaration_index::source_package_members(db, self.from_file, package, name)
                .into_iter()
                .filter(|m| {
                    package != self.from_package
                        || !vlie_salsa::same_declaring_file(db, m.file, self.from_file)
                })
                .map(|m| {
                    if m.is_function {
                        ResolvedName::TopLevelFn {
                            file: m.file,
                            item_index: m.item_index,
                        }
                    } else {
                        ResolvedName::Member {
                            owner: m.facade,
                            member_index: m.item_index,
                        }
                    }
                })
                .filter(|found| {
                    is_kotlin_callable_available_at(db, found, self.from_file, self.use_site)
                        && self.is_visible(found)
                });
        level.values.extend(source);
        // The members of the library's file facades. An ordinary Java class's
        // static method isn't in its package's scope.
        let view = vlie_declaration_index::ClassViewKey::of_file(db, self.from_file);
        level.values.extend(
            vlie_declaration_index::classpath_package_members(db, view, package, name)
                .map(|(owner, member_index)| ResolvedName::Member {
                    owner,
                    member_index,
                })
                .filter(|found| {
                    is_kotlin_callable_available_at(db, found, self.from_file, self.use_site)
                }),
        );
    }

    fn is_visible(&self, name: &ResolvedName<'db>) -> bool {
        is_resolved_name_visible(
            self.db,
            name,
            self.from_file,
            self.from_package,
            self.enforce_visibility,
        )
    }
}

fn is_function<'db>(db: &'db dyn Db, from: FileId, name: &ResolvedName<'db>) -> bool {
    matches!(name, ResolvedName::TopLevelFn { .. }) || is_method_member(db, from, name)
}

/// The class `package.name` names in the file `from`: one the package
/// declares, or in Kotlin the one a typealias of the package stands for.
pub fn package_class<'db>(
    db: &'db dyn Db,
    from: FileId,
    package: &str,
    name: &str,
) -> Option<TypeId<'db>> {
    vlie_declaration_index::resolve_type_id_from(db, from, package, name).or_else(|| {
        let kotlin = db.lookup_file(from)?.language(db).is_kotlin();
        kotlin
            .then(|| vlie_declarations_kotlin::package_type_alias(db, from, package, name))
            .flatten()
            .and_then(|alias| aliased_class(db, from, alias))
    })
}

/// Like [`package_class`], for Kotlin constructor call position: skips a
/// package typealias whose `@SinceKotlin` requirement exceeds `from`'s
/// effective Kotlin API version.
pub fn package_callable_class<'db>(
    db: &'db dyn Db,
    from: FileId,
    package: &str,
    name: &str,
) -> Option<TypeId<'db>> {
    vlie_declaration_index::resolve_type_id_from(db, from, package, name).or_else(|| {
        let kotlin = db.lookup_file(from)?.language(db).is_kotlin();
        if !kotlin {
            return None;
        }
        let alias = vlie_declarations_kotlin::package_type_alias(db, from, package, name)?;
        let api = vlie_salsa::kotlin_api_version(db, from);
        if !vlie_declarations_kotlin::type_alias_api_availability(db, from, alias)
            .available_at(api, vlie_declaration_index::KotlinApiUseSite::Read)
        {
            return None;
        }
        aliased_class(db, from, alias)
    })
}

/// The class the typealias `alias` stands for, `None` for a function type.
pub fn aliased_class<'db>(
    db: &'db dyn Db,
    from: FileId,
    alias: TypeAliasLoc<'db>,
) -> Option<TypeId<'db>> {
    vlie_declarations_kotlin::expanded_alias_decl(db, from, alias)?
        .body
        .class_id()
}

/// A resolution to a member of a Kotlin source facade, in the form the rest
/// of resolution reads: a function as [`ResolvedName::TopLevelFn`], since a
/// top-level function has no class item to read it from.
pub fn source_facade_member_as_name<'db>(
    db: &'db dyn Db,
    name: ResolvedName<'db>,
) -> ResolvedName<'db> {
    let ResolvedName::Member {
        owner,
        member_index,
    } = name
    else {
        return name;
    };
    let vlie_salsa::DeclOrigin::Source(file) = owner.origin(db) else {
        return name;
    };
    if !vlie_declaration_index::type_decl(db, owner).is_kotlin_file_facade(db) {
        return name;
    }
    let is_function = db.lookup_file(file).is_some_and(|sf| {
        matches!(
            vlie_item_tree::queries::item_tree(db, sf)
                .items
                .get(member_index as usize),
            Some(vlie_item_tree::Item::Function(_))
        )
    });
    if is_function {
        ResolvedName::TopLevelFn {
            file,
            item_index: member_index,
        }
    } else {
        name
    }
}

/// Visit the value declarations owned by this Kotlin file. A script has
/// its own item tree but no JVM file facade.
pub fn own_file_top_level_names<'db>(
    db: &'db dyn Db,
    file: FileId,
    mut visit: impl FnMut(&str, ResolvedName<'db>),
) {
    use vlie_item_tree::{Item, Modifiers, queries::item_tree};
    let Some(sf) = db.lookup_file(file) else {
        return;
    };
    let script = sf.language(db) == Language::KotlinScript;
    let mut facade: Option<Option<TypeId<'db>>> = None;
    for (idx, item) in item_tree(db, sf).items.iter().enumerate() {
        let Ok(item_index) = u32::try_from(idx) else {
            break;
        };
        match item {
            Item::Function(f) => {
                if f.modifiers.contains(Modifiers::EXPECT | Modifiers::ACTUAL)
                    && vlie_declaration_index::top_level_callable_is_represented(
                        db, file, file, f.ast_id,
                    )
                {
                    continue;
                }
                visit(
                    f.name.as_str(),
                    ResolvedName::TopLevelFn { file, item_index },
                );
            }
            Item::Property(p) => {
                if p.modifiers.contains(Modifiers::EXPECT | Modifiers::ACTUAL)
                    && vlie_declaration_index::top_level_callable_is_represented(
                        db, file, file, p.ast_id,
                    )
                {
                    continue;
                }
                let target = if script {
                    ResolvedName::ScriptProperty { file, item_index }
                } else if let Some(owner) =
                    *facade.get_or_insert_with(|| vlie_declaration_index::source_facade(db, sf))
                {
                    ResolvedName::Member {
                        owner,
                        member_index: item_index,
                    }
                } else {
                    continue;
                };
                visit(p.name.as_str(), target);
            }
            _ => {}
        }
    }
}
