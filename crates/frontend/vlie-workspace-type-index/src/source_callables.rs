// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The workspace's top-level Kotlin declarations by package and name, and
//! by name across packages (SPC-0270).
//!
//! `unit_top_levels` holds a module's functions, properties and typealiases
//! by name and reads what each file declares alone, so name resolution can use it.
//! The declaration index holds a separate table of extensions by erased receiver
//! class. Finding that class resolves a type reference, which can expand a typealias
//! from the first table, so one query for both would depend on itself. An archive's declarations are in
//! neither: they are the `callables` of its `vlie_library_index::LibrarySymbolIndex`,
//! which no edit of a source file reaches.

mod file;

use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_salsa::{Db, FileId, Name, SourceFile, TypeId};

use crate::source_facades::source_facade;
use vlie_declaration_types::TypeAliasLoc;
use vlie_declaration_visibility::compilation_sees;
use vlie_item_tree::item_tree::{FileAstId, Visibility};
use vlie_item_tree::module_units::{SymbolUnit, symbol_units, unit_files};

use self::file::{FileTopLevel, TopLevelKind, file_kotlin_facade, file_top_levels};

/// A top-level function or property declared in Kotlin source, as a member
/// of its file's facade class (ADR-0453).
#[derive(Copy, Clone, Debug, PartialEq, Eq, salsa::SalsaValue)]
pub struct SourceTopLevel<'db> {
    /// The facade class of the declaring file.
    pub facade: TypeId<'db>,
    /// The package that declares it.
    pub package: Name<'db>,
    /// The declaring file.
    pub file: FileId,
    /// The declaration's index among the file's top-level items, which is
    /// its member index on the facade.
    pub item_index: u32,
    /// A function, as opposed to a property.
    pub is_function: bool,
    /// The declared visibility: a private one is visible only in its own
    /// file (REQ-2527).
    pub visibility: Visibility,
    /// Declares an extension receiver.
    pub is_extension: bool,
    // The declaration node for matching a source-set implementation.
    paired_ast_id: Option<u32>,
}

impl SourceTopLevel<'_> {
    /// The declaration node for expect/actual matching, when applicable.
    pub fn paired_ast_id(self) -> Option<FileAstId> {
        self.paired_ast_id.map(FileAstId)
    }
}

/// A top-level typealias declared in Kotlin source.
#[derive(Copy, Clone, Debug, PartialEq, Eq, salsa::SalsaValue)]
pub struct SourceTypeAlias<'db> {
    /// The package that declares it.
    pub package: Name<'db>,
    /// The declaring file.
    pub file: FileId,
    /// The alias's index among the file's top-level items.
    pub item_index: u32,
    /// The declared visibility.
    pub visibility: Visibility,
}

impl<'db> SourceTypeAlias<'db> {
    /// Where the alias is declared.
    pub fn loc(&self) -> TypeAliasLoc<'db> {
        TypeAliasLoc::Source {
            file: self.file,
            item_index: self.item_index,
        }
    }
}

/// A top-level declaration of Kotlin source.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum SourceCallable<'db> {
    /// A function or a property.
    Member(SourceTopLevel<'db>),
    /// A typealias.
    TypeAlias(SourceTypeAlias<'db>),
}

/// Declarations sorted by name, those of one name in table order.
type ByName<T> = Box<[(Box<str>, T)]>;

/// The top-level Kotlin declarations of one module.
#[derive(Debug, PartialEq, Eq, salsa::SalsaValue)]
struct ModuleTopLevels<'db> {
    /// The functions and properties, those of one name by facade class and
    /// then in declaration order.
    members: ByName<SourceTopLevel<'db>>,
    /// The typealiases, those of one name in workspace order.
    aliases: ByName<SourceTypeAlias<'db>>,
}

/// The run of `table` that holds the declarations named `name`.
fn named<'a, T>(
    table: &'a [(Box<str>, T)],
    name: &str,
) -> impl Iterator<Item = &'a T> + use<'a, T> {
    let start = table.partition_point(|(key, _)| &**key < name);
    let rest = &table[start..];
    let len = rest.partition_point(|(key, _)| &**key == name);
    rest[..len].iter().map(|(_, declaration)| declaration)
}

/// The top-level Kotlin declarations of `unit`. It reads what each of its
/// own files declares ([`file_top_levels`]), so a body edit leaves it valid
/// and a declaration edit rebuilds the table of one module.
#[salsa::tracked(returns(ref))]
fn unit_top_levels<'db>(db: &'db dyn Db, unit: SymbolUnit<'db>) -> ModuleTopLevels<'db> {
    let mut aliases: Vec<(Box<str>, SourceTypeAlias<'db>)> = Vec::new();
    let mut facades = Vec::new();
    for &file in unit_files(db, unit).iter() {
        let Some(source) = db.lookup_file(file).filter(|s| s.language(db).is_kotlin()) else {
            continue;
        };
        let Some(declared) = file_top_levels(db, source) else {
            continue;
        };
        let package = Name::new(db, declared.package.clone());
        let is_alias = |d: &&FileTopLevel| d.kind == TopLevelKind::TypeAlias;
        for alias in declared.declarations.iter().filter(is_alias) {
            let loc = SourceTypeAlias {
                package,
                file,
                item_index: alias.item_index,
                visibility: alias.visibility,
            };
            aliases.push((alias.name.as_str().into(), loc));
        }
        // Several views of one shared file declare one facade.
        if !declared.declarations.iter().all(|d| is_alias(&d))
            && vlie_salsa::declaring_file(db, file) == file
            && let Some(facade) = source_facade(db, source)
        {
            let compilation = db
                .file_compilations()
                .and_then(|table| table.compilation_of(db, file))
                .map(|id| id.name);
            // The order the parts of a facade class are joined in, so no
            // lookup depends on the order the workspace lists its files in.
            let class = facade.fqn(db).class_path.first().cloned();
            let order = (
                package.text(db),
                class,
                compilation,
                declared.multifile,
                source.path(db).clone(),
                file,
            );
            facades.push((order, declared, package, facade));
        }
    }
    facades.sort_by(|(a, ..), (b, ..)| a.cmp(b));
    let mut members: Vec<(Box<str>, SourceTopLevel<'db>)> = Vec::new();
    for ((.., file), declared, package, facade) in facades {
        for declaration in &declared.declarations {
            let (is_function, is_extension) = match declaration.kind {
                TopLevelKind::Function { is_extension } => (true, is_extension),
                TopLevelKind::Property { is_extension } => (false, is_extension),
                TopLevelKind::TypeAlias => continue,
            };
            let member = SourceTopLevel {
                facade,
                package,
                file,
                item_index: declaration.item_index,
                is_function,
                visibility: declaration.visibility,
                is_extension,
                paired_ast_id: declaration.paired_ast_id,
            };
            members.push((declaration.name.as_str().into(), member));
        }
    }
    // Both sorts are stable, which keeps the orders above among equal names.
    members.sort_by(|(a, _), (b, _)| a.cmp(b));
    aliases.sort_by(|(a, _), (b, _)| a.cmp(b));
    ModuleTopLevels {
        members: members.into(),
        aliases: aliases.into(),
    }
}

/// The modules that declare something at the top level of each package,
/// sorted by package and then module, so a lookup in a package probes the
/// tables of its own modules alone.
#[salsa::tracked(returns(ref))]
fn package_units<'db>(db: &'db dyn Db) -> ByName<Box<[SymbolUnit<'db>]>> {
    let mut units: FxHashMap<Name<'db>, Vec<SymbolUnit<'db>>> = FxHashMap::default();
    for &unit in symbol_units(db).iter() {
        let table = unit_top_levels(db, unit);
        let members = table.members.iter().map(|(_, m)| m.package);
        for package in members.chain(table.aliases.iter().map(|(_, a)| a.package)) {
            let declaring = units.entry(package).or_default();
            if declaring.last() != Some(&unit) {
                declaring.push(unit);
            }
        }
    }
    by_package(db, units)
}

/// The modules of each package, packages and modules in name order.
fn by_package<'db>(
    db: &'db dyn Db,
    units: FxHashMap<Name<'db>, Vec<SymbolUnit<'db>>>,
) -> ByName<Box<[SymbolUnit<'db>]>> {
    let mut packages: Vec<(Box<str>, Box<[SymbolUnit<'db>]>)> = units
        .into_iter()
        .map(|(package, mut units)| {
            units.sort_by(|a, b| a.module(db).cmp(b.module(db)));
            (package.text(db).as_str().into(), units.into())
        })
        .collect();
    packages.sort_by(|(a, _), (b, _)| a.cmp(b));
    packages.into()
}

/// Whether Kotlin source declares a function, a property or a type alias in
/// `package` or in a subpackage of it.
pub fn source_declares_top_level_under(db: &dyn Db, package: &str) -> bool {
    let units = package_units(db);
    let subpackages = format!("{package}.");
    let first = units.partition_point(|(key, _)| **key < *subpackages);
    named(units, package).next().is_some()
        || units
            .get(first)
            .is_some_and(|(key, _)| key.starts_with(&subpackages))
}

/// The tables of the modules that declare something in `package`.
fn package_tables<'db>(
    db: &'db dyn Db,
    package: &str,
) -> impl Iterator<Item = &'db ModuleTopLevels<'db>> + use<'db> {
    named(package_units(db), package)
        .flatten()
        .map(move |&unit| unit_top_levels(db, unit))
}

/// The top-level functions and properties named `name` that Kotlin source
/// declares in `package` and the compilation of the file `from` sees
/// ([`compilation_sees`]), extensions among them, each a member of its
/// declaring file's facade (ADR-0453). A common source set sees nothing a
/// source set refining it declares, another target's `actual` never competes
/// with the reader's own, and a module whose edges the model states sees
/// another module's declarations only through an edge to it.
pub fn source_package_members<'db>(
    db: &'db dyn Db,
    from: FileId,
    package: &str,
    name: &str,
) -> Vec<SourceTopLevel<'db>> {
    let mut tables = package_tables(db, package).peekable();
    if tables.peek().is_none() {
        return Vec::new();
    }
    let package = Name::new(db, SmolStr::new(package));
    let mut members: Vec<SourceTopLevel<'db>> = tables
        .flat_map(|table| named(&table.members, name))
        .filter(|member| member.package == package && compilation_sees(db, from, member.file))
        .copied()
        .collect();
    // The modules come in name order. The files of one facade class come
    // together, whichever modules hold them.
    if members.len() > 1 {
        members.sort_by_cached_key(|m| m.facade.fqn(db).class_path.first().cloned());
    }
    members
}

/// One Kotlin source file entry in a module's tracked facade table.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct FacadeFileEntry {
    package: Box<str>,
    facade_name: Box<str>,
    file: FileId,
}

/// The Kotlin source files of one module indexed by package and facade class
/// simple name, built from [`file_kotlin_facade`] so body edits backdate.
#[derive(Debug, PartialEq, Eq, salsa::SalsaValue)]
struct ModuleKotlinFacades {
    /// Sorted by `(package, facade_name, file)`.
    entries: Box<[FacadeFileEntry]>,
}

/// Per-module table of Kotlin source file facades, built from the tracked
/// [`file_kotlin_facade`] projection without touching live item trees.
#[salsa::tracked(returns(ref))]
fn unit_kotlin_facades<'db>(db: &'db dyn Db, unit: SymbolUnit<'db>) -> ModuleKotlinFacades {
    let mut entries = Vec::new();
    for &file in unit_files(db, unit).iter() {
        let Some(source) = db.lookup_file(file).filter(|s| s.language(db).is_kotlin()) else {
            continue;
        };
        let facade = file_kotlin_facade(db, source);
        entries.push(FacadeFileEntry {
            package: facade.package.as_str().into(),
            facade_name: facade.facade_name.as_str().into(),
            file,
        });
    }
    entries.sort();
    ModuleKotlinFacades {
        entries: entries.into(),
    }
}

/// The modules that contain at least one Kotlin source file in each package,
/// sorted by package so facade lookup probes only modules declaring that package.
#[salsa::tracked(returns(ref))]
fn package_facade_units<'db>(db: &'db dyn Db) -> ByName<Box<[SymbolUnit<'db>]>> {
    let mut units: FxHashMap<Name<'db>, Vec<SymbolUnit<'db>>> = FxHashMap::default();
    for &unit in symbol_units(db).iter() {
        let table = unit_kotlin_facades(db, unit);
        // The entries come by package, so each package starts one run.
        for run in table.entries.chunk_by(|a, b| a.package == b.package) {
            let name = Name::new(db, SmolStr::new(&run[0].package));
            units.entry(name).or_default().push(unit);
        }
    }
    by_package(db, units)
}

/// Whether the Kotlin file `source` carries `@file:JvmMultifileClass`,
/// read via [`file_top_levels`] so archived trees stay unmaterialized and
/// body or class edits backdate.
pub(crate) fn source_file_is_multifile(db: &dyn Db, source: SourceFile) -> bool {
    file_top_levels(db, source)
        .as_ref()
        .is_some_and(|declared| declared.multifile)
}

/// Workspace Kotlin source files in `package` whose JVM facade simple name is
/// `facade_name`, probed from the tracked per-module, per-package table.
pub fn source_files_for_facade(db: &dyn Db, package: &str, facade_name: &str) -> Vec<FileId> {
    let mut files = Vec::new();
    for &unit in named(package_facade_units(db), package).flatten() {
        let table = unit_kotlin_facades(db, unit);
        let start = table.entries.partition_point(|entry| {
            (entry.package.as_ref(), entry.facade_name.as_ref()) < (package, facade_name)
        });
        for entry in &table.entries[start..] {
            if entry.package.as_ref() != package || entry.facade_name.as_ref() != facade_name {
                break;
            }
            files.push(entry.file);
        }
    }
    files
}

/// The top-level typealiases named `name` that Kotlin source, scripts
/// included, declares in `package`, one for each view of its file.
pub fn source_package_aliases<'db>(
    db: &'db dyn Db,
    package: &str,
    name: &str,
) -> impl Iterator<Item = SourceTypeAlias<'db>> + use<'db> {
    let package = SmolStr::new(package);
    let name = SmolStr::new(name);
    package_tables(db, &package)
        .flat_map(move |table| named(&table.aliases, &name))
        .filter(move |alias| alias.package.text(db) == package)
        .copied()
}

/// The top-level functions, properties and typealiases named `name` that
/// Kotlin source declares in any package, each once, module by module.
///
/// It asks nothing about who sees them. A script's typealias is left out,
/// because no other file can import it.
pub fn source_callables_named<'db>(db: &'db dyn Db, name: &str) -> Vec<SourceCallable<'db>> {
    let mut found = Vec::new();
    for &unit in symbol_units(db).iter() {
        let table = unit_top_levels(db, unit);
        found.extend(
            named(&table.members, name)
                .copied()
                .map(SourceCallable::Member),
        );
        found.extend(
            named(&table.aliases, name)
                .filter(|alias| is_importable_alias(db, alias))
                .copied()
                .map(SourceCallable::TypeAlias),
        );
    }
    found
}

/// Every top-level function and property Kotlin source declares in
/// `package`, extensions among them, each with its name. It asks nothing
/// about who sees them.
pub fn source_callables_in<'db>(
    db: &'db dyn Db,
    package: &str,
) -> Vec<(&'db str, SourceTopLevel<'db>)> {
    let name = Name::new(db, SmolStr::new(package));
    package_tables(db, package)
        .flat_map(|table| table.members.iter())
        .filter(|(_, member)| member.package == name)
        .map(|(declared, member)| (&**declared, *member))
        .collect()
}

/// The top-level functions, properties and typealiases that are no extension
/// and whose name `keep` accepts, each with its name, module by module. A
/// script's typealias is left out, as in [`source_callables_named`].
///
/// It asks nothing about who sees them.
pub fn source_callables_without_receiver<'db>(
    db: &'db dyn Db,
    keep: &dyn Fn(&str) -> bool,
) -> Vec<(&'db str, SourceCallable<'db>)> {
    let mut found = Vec::new();
    for &unit in symbol_units(db).iter() {
        let table = unit_top_levels(db, unit);
        found.extend(
            table
                .members
                .iter()
                .filter(|(name, member)| !member.is_extension && keep(name))
                .map(|(name, member)| (&**name, SourceCallable::Member(*member))),
        );
        found.extend(
            table
                .aliases
                .iter()
                .filter(|(name, alias)| keep(name) && is_importable_alias(db, alias))
                .map(|(name, alias)| (&**name, SourceCallable::TypeAlias(*alias))),
        );
    }
    found
}

/// Whether another file can import `alias`: a script's typealias can't be.
fn is_importable_alias(db: &dyn Db, alias: &SourceTypeAlias<'_>) -> bool {
    vlie_salsa::declaring_file(db, alias.file) == alias.file
        && db
            .lookup_file(alias.file)
            .is_some_and(|file| file.language(db) == Language::Kotlin)
}

/// The source members a symbol unit declares, in stable name and facade order.
/// Receiver indexing uses these same positions so it does not duplicate the raw table.
pub fn source_members_in_unit<'db>(
    db: &'db dyn Db,
    unit: SymbolUnit<'db>,
) -> &'db [(Box<str>, SourceTopLevel<'db>)] {
    &unit_top_levels(db, unit).members
}
