// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The workspace's top-level Kotlin declarations by package and name, by
//! name across packages and by receiver (SPC-0270).
//!
//! Each module has two tables. [`unit_top_levels`] holds its functions,
//! properties and typealiases by name and reads what each file declares
//! alone, so name resolution can use it. [`unit_extensions`] holds its
//! extensions by erased receiver class. Finding that class resolves a type
//! reference, which can expand a typealias from the first table, so one
//! query for both would depend on itself. An archive's declarations are in
//! neither: they are the `callables` of its `vlie_stubs::LibrarySymbolIndex`,
//! which no edit of a source file reaches.

mod file;

use rustc_hash::FxHashMap;
use smol_str::{SmolStr, format_smolstr};
use vlie_common::Language;
use vlie_salsa::{Db, FileId, Name, SourceFile, TypeId};
use vlie_stubs::ANY_RECEIVER;

use crate::decl_provider::resolve_type_ref_to_id;
use crate::decl_queries::{compilation_sees, source_facade};
use crate::item_tree::{Item, TypeParam, TypeRef, Visibility};
use crate::module_units::{SymbolUnit, symbol_units, unit_files};
use crate::queries::{file_header, item_tree};
use crate::type_aliases::TypeAliasLoc;

use self::file::{FileTopLevel, TopLevelKind, file_top_levels};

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

/// The top-level typealiases named `name` that Kotlin source, scripts
/// included, declares in `package`, one for each view of its file.
pub(crate) fn source_package_aliases<'db>(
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

/// The top-level extensions Kotlin source declares on the class whose
/// [`receiver_key`](vlie_stubs::receiver_key) is `receiver`, each with its
/// name, module by module: those named `name`, or all of them without one.
/// It asks nothing about who sees them.
pub fn source_extensions_on<'db>(
    db: &'db dyn Db,
    receiver: &str,
    name: Option<&str>,
) -> Vec<(&'db str, SourceTopLevel<'db>)> {
    let receiver = Name::new(db, SmolStr::new(receiver));
    let mut found = Vec::new();
    for &unit in symbol_units(db).iter() {
        let members = &unit_top_levels(db, unit).members;
        let Some(positions) = unit_extensions(db, unit).by_receiver.get(&receiver) else {
            continue;
        };
        let at = |&position: &u32| members.get(position as usize);
        // The members are sorted by name, so the positions are too.
        let positions = match name {
            Some(name) => {
                let named = |p: &u32| at(p).map(|(declared, _)| &**declared);
                let start = positions.partition_point(|p| named(p) < Some(name));
                let rest = &positions[start..];
                &rest[..rest.partition_point(|p| named(p) == Some(name))]
            }
            None => positions,
        };
        found.extend(
            positions
                .iter()
                .filter_map(at)
                .map(|(name, member)| (&**name, *member)),
        );
    }
    found
}

/// The extensions of one module by erased receiver class.
#[derive(Debug, PartialEq, Eq, salsa::SalsaValue)]
struct ModuleExtensions<'db> {
    /// The positions of each receiver's extensions in the module's
    /// [`ModuleTopLevels::members`], in that order.
    by_receiver: FxHashMap<Name<'db>, Vec<u32>>,
}

/// The extensions of `unit` by receiver. A receiver's class can come from
/// any file, so an edit that changes how a type name resolves recomputes the
/// table, and one that leaves every receiver alone backdates it.
#[salsa::tracked(returns(ref))]
fn unit_extensions<'db>(db: &'db dyn Db, unit: SymbolUnit<'db>) -> ModuleExtensions<'db> {
    let mut by_receiver: FxHashMap<Name<'db>, Vec<u32>> = FxHashMap::default();
    for (at, (_, member)) in unit_top_levels(db, unit).members.iter().enumerate() {
        if member.is_extension
            && let Some(source) = db.lookup_file(member.file)
            && let Some(receiver) = declared_receiver(db, source, member.item_index)
        {
            by_receiver
                .entry(Name::new(db, receiver))
                .or_default()
                .push(at as u32);
        }
    }
    ModuleExtensions { by_receiver }
}

/// The receiver key of the extension at `item_index` of `file`, or `None`
/// when its receiver names no class, which leaves it with no value to be
/// called on.
fn declared_receiver(db: &dyn Db, file: SourceFile, item_index: u32) -> Option<SmolStr> {
    let (receiver, type_params) = match item_tree(db, file).items.get(item_index as usize)? {
        Item::Function(f) => (f.receiver_type.as_ref()?, &f.type_params),
        Item::Property(p) => (p.receiver_type.as_ref()?, &p.type_params),
        _ => return None,
    };
    erased_receiver(db, file, receiver, type_params)
}

/// The class `receiver` erases to, spelled as the archive tables spell it:
/// a type parameter is `kotlin.Any`, whatever its bound.
fn erased_receiver(
    db: &dyn Db,
    file: SourceFile,
    receiver: &TypeRef,
    type_params: &[TypeParam],
) -> Option<SmolStr> {
    match receiver.unannotated() {
        TypeRef::DefinitelyNonNull(inner) => erased_receiver(db, file, inner, type_params),
        TypeRef::Named {
            qualifier, name, ..
        } if qualifier.is_empty() && type_params.iter().any(|p| p.name == *name) => {
            Some(SmolStr::new_static(ANY_RECEIVER))
        }
        named => {
            let header = file_header(db, file);
            let class = resolve_type_ref_to_id(db, &header, named, &[])?;
            Some(receiver_key(db, class))
        }
    }
}

/// The key `class` has as an extension receiver, the one its name has in the
/// archive tables too ([`vlie_stubs::receiver_key`]). A file without the
/// standard library resolves `String` to `java.lang.String`, and the
/// extension is on `kotlin.String` all the same.
pub fn receiver_key(db: &dyn Db, class: TypeId<'_>) -> SmolStr {
    vlie_stubs::receiver_key(&class_source_name(db, class))
}

/// The qualified name of `class` as source spells it,
/// `java.util.Map.Entry`.
pub fn class_source_name(db: &dyn Db, class: TypeId<'_>) -> SmolStr {
    let fqn = class.fqn(db);
    let classes = fqn.class_path.join(".");
    if fqn.package.is_empty() {
        SmolStr::from(classes)
    } else {
        format_smolstr!("{}.{classes}", fqn.package)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use parking_lot::Mutex;
    use vlie_salsa::{ClasspathInput, JarEntry, ModuleAssignments, TestDb, VlieDatabase};

    use super::*;

    /// The queries a database runs, recorded while it holds a list.
    type Logs = Arc<Mutex<Option<Vec<String>>>>;

    /// The names of the declarations `name` finds, each with its package and
    /// what it is.
    fn found(db: &VlieDatabase, name: &str) -> Vec<(SmolStr, &'static str)> {
        source_callables_named(db, name)
            .into_iter()
            .map(|callable| match callable {
                SourceCallable::Member(m) => {
                    let kind = match (m.is_function, m.is_extension) {
                        (true, false) => "fun",
                        (true, true) => "extension fun",
                        (false, false) => "property",
                        (false, true) => "extension property",
                    };
                    (m.package.text(db), kind)
                }
                SourceCallable::TypeAlias(a) => (a.package.text(db), "typealias"),
            })
            .collect()
    }

    fn on(db: &VlieDatabase, receiver: &str) -> Vec<String> {
        source_extensions_on(db, receiver, None)
            .into_iter()
            .map(|(name, _)| name.to_owned())
            .collect()
    }

    /// A database over `files`, each a module, a path and its text, whose
    /// classpath is the fixture library and the slice of the standard
    /// library.
    fn workspace(files: &[(&str, &str, &str)]) -> (TestDb, Vec<SourceFile>, Logs) {
        let logs = Arc::new(Mutex::new(None));
        let mut db = TestDb::with_logs(logs.clone());
        let mut sources = Vec::new();
        let mut modules = BTreeMap::new();
        for (module, path, text) in files {
            let (source, file) = db.add_file_at(path, text, Language::Kotlin);
            sources.push(source);
            modules.insert(file, SmolStr::new(module));
        }
        db.seal_workspace();
        let assignments = ModuleAssignments::new(db.db(), modules, BTreeMap::new());
        db.db_mut().set_module_assignments(assignments);
        let jars = ["stdlib-slice.jar", "kotlin-callables.jar"].map(|name| {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../vlie-stubs/tests/fixtures")
                .join(name);
            let hash = *vlie_common::ContentHash::of_archive(&path)
                .unwrap()
                .as_bytes();
            JarEntry::new(path, hash)
        });
        let classpath = ClasspathInput::new(db.db(), Arc::from(jars));
        db.db_mut().set_classpath(classpath);
        (db, sources, logs)
    }

    #[test]
    fn a_name_is_found_in_every_package_that_declares_it() {
        let (db, ..) = workspace(&[
            (
                "a",
                "a/A.kt",
                "package p\nval String.size2: Int get() = 1\ntypealias Rows = List<Int>\n\
                 fun open() {}\nclass Rows2 { fun open() {} }\n",
            ),
            (
                "b",
                "b/B.kt",
                "package q.r\nval size2 = 1\ntypealias Rows = Set<Int>\nfun Int.open() {}\n",
            ),
        ]);
        let db = db.db();
        assert_eq!(
            found(db, "size2"),
            [
                ("p".into(), "extension property"),
                ("q.r".into(), "property")
            ]
        );
        assert_eq!(
            found(db, "Rows"),
            [("p".into(), "typealias"), ("q.r".into(), "typealias")]
        );
        assert_eq!(
            found(db, "open"),
            [("p".into(), "fun"), ("q.r".into(), "extension fun")]
        );
        assert!(found(db, "Rows2").is_empty());
        assert!(found(db, "").is_empty());
    }

    /// A source receiver erases to the key the archive tables give the same
    /// type: through typealiases and imports, without its arguments and
    /// nullability.
    #[test]
    fn a_receiver_erases_to_its_class() {
        let text = "package p\nimport lib.calls.Box as Crate\nimport lib.calls.Names\n\
            typealias Text = String\ntypealias Action = () -> Unit\n\
            class Outer { class Inner }\n\
            fun String.a() {}\nval String?.b: Int get() = 1\nfun Text.c() {}\n\
            fun <T> T.e() {}\nfun <T : Comparable<T>> T.f() {}\nfun <T> (T & Any).g() {}\n\
            fun Any?.h() {}\nfun Outer.Inner.i() {}\nfun p.Outer.j() {}\n\
            fun Crate<Int>.k() {}\nfun Names.l() {}\nfun Action.m() {}\n\
            fun (Int.(Int) -> Int).n() {}\nfun (suspend (Int) -> Int).o() {}\n\
            fun <K, V> Map.Entry<K, V>.q() {}\nfun Missing.r() {}\n";
        let (db, ..) = workspace(&[("a", "a/A.kt", text)]);
        let db = db.db();
        for (receiver, names) in [
            ("kotlin.String", vec!["a", "b", "c"]),
            (ANY_RECEIVER, vec!["e", "f", "g", "h"]),
            ("p.Outer.Inner", vec!["i"]),
            ("p.Outer", vec!["j"]),
            ("lib.calls.Box", vec!["k"]),
            ("kotlin.collections.List", vec!["l"]),
            ("kotlin.Function0", vec!["m"]),
            ("kotlin.Function2", vec!["n"]),
            ("kotlin.coroutines.SuspendFunction1", vec!["o"]),
            ("kotlin.collections.Map.Entry", vec!["q"]),
            ("Missing", vec![]),
        ] {
            assert_eq!(on(db, receiver), names, "{receiver}");
        }
        let named = |name| source_extensions_on(db, "kotlin.String", Some(name)).len();
        assert_eq!(["a", "b", "c", "d", ""].map(named), [1, 1, 1, 0, 0]);
        assert_eq!(found(db, "r"), [("p".into(), "extension fun")]);
    }

    /// A JVM class Kotlin maps has the key of the Kotlin type, whether the
    /// receiver spells it or `String` resolves to it for want of a standard
    /// library. Any other class keeps its own name.
    #[test]
    fn a_mapped_jvm_receiver_has_the_kotlin_key() {
        let Some(jdk) = vlie_stubs::jdk_jar_entry().cloned() else {
            vlie_common::testing::lacks("a JDK (JAVA_HOME)", false);
            return;
        };
        let mut db = TestDb::new();
        db.add_kotlin(
            "fun java.lang.String.a() {}\nfun String.d() {}\nfun java.util.List<Int>.b() {}\n\
             fun java.util.Date.c() {}\nfun java.lang.Integer.e() {}\n\
             fun java.io.Serializable.f() {}\n",
        );
        db.seal_workspace();
        let classpath = ClasspathInput::new(db.db(), Arc::from([jdk]));
        db.db_mut().set_classpath(classpath);
        for (receiver, names) in [
            ("kotlin.String", vec!["a", "d"]),
            ("kotlin.collections.List", vec!["b"]),
            ("java.util.Date", vec!["c"]),
            ("kotlin.Int", vec!["e"]),
            ("java.lang.Integer", vec![]),
            ("java.io.Serializable", vec!["f"]),
        ] {
            assert_eq!(on(db.db(), receiver), names, "{receiver}");
        }
    }

    /// REQ-8357, REQ-8601: a body edit recomputes neither the module's
    /// tables nor an archive's index, and a declaration edit rebuilds the
    /// tables of its own module alone.
    #[test]
    fn an_edit_rebuilds_the_tables_of_its_own_module_alone() {
        let before = "package p\nfun String.a(): Int { return 1 }\n";
        let (mut db, sources, logs) = workspace(&[
            ("a", "a/A.kt", before),
            ("b", "b/B.kt", "package q\nfun String.b() {}\n"),
        ]);
        let ask = |db: &TestDb| {
            let db = db.db();
            let archives = db.classpath().unwrap().jars(db);
            let library: usize = archives
                .iter()
                .filter_map(|jar| vlie_stubs::jar_callable_index(db, jar.jar_id(db)))
                .map(|index| index.callables().named("shout").count())
                .sum();
            assert_eq!(library, 1);
            (found(db, "c").len(), on(db, "kotlin.String"))
        };
        assert_eq!(ask(&db), (0, vec!["a".to_owned(), "b".to_owned()]));

        let reran = |db: &TestDb| {
            *logs.lock() = Some(Vec::new());
            let answer = ask(db);
            let ran = logs.lock().take().unwrap();
            let count = |query: &str| ran.iter().filter(|q| q.contains(query)).count();
            assert_eq!(count("jar_symbol_index"), 0, "{ran:#?}");
            assert_eq!(count("jar_class_index"), 0, "{ran:#?}");
            let tables = (count("unit_top_levels"), count("unit_extensions"));
            assert!(count("item_tree") > 0, "the edit was seen: {ran:#?}");
            (answer, tables)
        };
        db.set_file_text(
            sources[0],
            "package p\nfun String.a(): Int { return 2 + 3 }\n",
        );
        let (answer, tables) = reran(&db);
        assert_eq!(answer, (0, vec!["a".to_owned(), "b".to_owned()]));
        assert_eq!(tables, (0, 0));

        db.set_file_text(
            sources[0],
            "package p\nfun String.a(): Int { return 2 }\nval String.c: Int get() = 1\n",
        );
        let (answer, tables) = reran(&db);
        assert_eq!(
            answer,
            (1, vec!["a".to_owned(), "c".to_owned(), "b".to_owned()])
        );
        assert_eq!(tables, (1, 1));
    }

    /// A library's `suspend () -> T` has no continuation parameter, though its
    /// metadata records the JVM function type, which has one.
    #[test]
    fn a_library_suspend_function_type_is_read_as_kotlin_declares_it() {
        let (db, ..) = workspace(&[]);
        let db = db.db();
        let view = crate::ClassViewKey::POOL;
        let (facade, index) = crate::classpath_package_members(db, view, "lib.calls", "begin")
            .next()
            .expect("begin");
        let receiver = crate::type_decl(db, facade).kotlin_receiver_type(index);
        let Some(TypeRef::Function {
            params,
            ret,
            suspend: true,
            ..
        }) = receiver
        else {
            panic!("{receiver:?}");
        };
        assert!(params.is_empty(), "{params:?}");
        assert!(
            matches!(&*ret, TypeRef::Named { name, .. } | TypeRef::TypeVariable { name, .. }
                if name.as_str() == "T"),
            "{ret:?}"
        );
    }

    /// The members of a package come by facade class whichever modules hold
    /// their files, so an overload set has one order.
    #[test]
    fn a_package_split_over_modules_gives_its_members_by_facade() {
        let (db, sources, _) = workspace(&[
            ("z", "z/A.kt", "package p\nfun f(a: Int) {}\n"),
            ("m", "m/B.kt", "package p\nfun f(b: Int) {}\n"),
            ("m", "m/C.kt", "package other\nfun f(c: Int) {}\n"),
        ]);
        let db = db.db();
        let files: Vec<FileId> = source_package_members(db, sources[0].file_id(db), "p", "f")
            .iter()
            .map(|m| m.file)
            .collect();
        assert_eq!(files, [sources[0].file_id(db), sources[1].file_id(db)]);
        assert!(source_package_members(db, sources[0].file_id(db), "none", "f").is_empty());
    }
}
