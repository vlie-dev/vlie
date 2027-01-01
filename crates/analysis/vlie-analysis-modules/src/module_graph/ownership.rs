// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which module owns a class or a package one Java file names, as the
//! file's compilation reads it: a workspace module, a JDK module, a module
//! of the module path, or the unnamed module of the class path and of the
//! sources no descriptor places (JLS 7.7.5).

use smol_str::SmolStr;
use vlie_salsa::{Db, DeclOrigin, FileId, SourceFile, TypeId};

use super::membership::{FileModules, Membership, patched_module};
use super::module_path::ModulePath;
use super::{ModuleGraph, PackageDir, module_exists};

/// Where a module the checks name a type's owner as comes from.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum ModuleKind {
    /// A module the workspace's sources declare.
    Workspace,
    /// A module of the JDK.
    Jdk,
    /// A module of the compilation's module path.
    ModulePath,
}

/// A named module a check names as a type's or a package's owner.
#[derive(Copy, Clone)]
pub(super) struct ModuleRef<'a> {
    pub(super) name: &'a SmolStr,
    /// Its `exports`; `None` for an automatic module, which exports every
    /// package.
    pub(super) exports: Option<&'a [PackageDir]>,
    pub(super) kind: ModuleKind,
}

impl ModuleRef<'_> {
    /// Whether it exports `package` to the named module `reader`, by its
    /// descriptor or by `--add-exports`.
    pub(super) fn exports_to(
        &self,
        package: &str,
        reader: &str,
        options: &vlie_salsa::JavacOptions,
    ) -> bool {
        self.exports.is_none_or(|exports| {
            exports.iter().any(|e| {
                e.package == package
                    && (e.targets.is_empty() || e.targets.iter().any(|t| t == reader))
            })
        }) || options.exports_to(self.name, package, reader)
    }

    /// Whether it exports `package` to the unnamed module: to all modules,
    /// or by `--add-exports ...=ALL-UNNAMED`.
    pub(super) fn exports_to_unnamed(
        &self,
        package: &str,
        options: &vlie_salsa::JavacOptions,
    ) -> bool {
        self.exports.is_none_or(|exports| {
            exports
                .iter()
                .any(|e| e.package == package && e.targets.is_empty())
        }) || options.exports_to_unnamed(self.name, package)
    }
}

/// The JDK module of `graph` holding `package`, as a check's owner.
pub(super) fn jdk_owner<'a>(graph: &'a ModuleGraph, package: &str) -> Option<ModuleRef<'a>> {
    graph.jdk_module_of_package(package).map(|jdk| ModuleRef {
        name: &jdk.name,
        exports: Some(&jdk.exports),
        kind: ModuleKind::Jdk,
    })
}

/// The module named `name` of the workspace, the JDK, or the module path,
/// in that order.
pub(super) fn module_named<'a>(
    graph: &'a ModuleGraph,
    path: &'a ModulePath,
    name: &str,
) -> Option<ModuleRef<'a>> {
    if let Some(node) = graph.by_name(name) {
        return Some(ModuleRef {
            name: &node.name,
            exports: Some(&node.exports),
            kind: ModuleKind::Workspace,
        });
    }
    external_module_named(graph, path, name)
}

/// The external descriptor selected for a module name. A workspace module
/// that the unnamed compilation reads must have a module-path entry.
pub(super) fn external_module_named<'a>(
    graph: &'a ModuleGraph,
    path: &'a ModulePath,
    name: &str,
) -> Option<ModuleRef<'a>> {
    if let Some(jdk) = graph.jdk_module(name) {
        return Some(ModuleRef {
            name: &jdk.name,
            exports: Some(&jdk.exports),
            kind: ModuleKind::Jdk,
        });
    }
    path.named(name).map(|m| ModuleRef {
        name: &m.name,
        exports: m.exports.as_deref(),
        kind: ModuleKind::ModulePath,
    })
}

/// The module a class a file reads belongs to.
pub(super) enum ClassModule<'a> {
    Named(ModuleRef<'a>),
    /// A class of the class path, which javac reads into the unnamed
    /// module.
    ClassPath,
    /// A class of a source file no named module declares.
    UnnamedSource(FileId),
    /// A class whose module the analysis doesn't know.
    Unknown,
}

/// The module of class `tid` as `file` reads it: a source class's from its
/// placement or descriptor, a class file's from the archive the file's
/// class view reads it from.
pub(super) fn class_module<'a>(
    db: &dyn Db,
    file: FileId,
    tid: TypeId<'_>,
    modules: &'a FileModules<'_>,
) -> ClassModule<'a> {
    let (graph, path) = (modules.graph, &*modules.path);
    match tid.origin(db) {
        DeclOrigin::Source(target) => {
            if let Some(name) = patched_module(db, target, graph) {
                // The unnamed module reads another compilation's classes
                // from its class path, where a class that compilation
                // patches into a module is the unnamed module's own: javac
                // compiles an import of a class another build module
                // patches into `sun.nio.ch`, as the fixture
                // `PackageNotExportedToUnnamed_type_patched_by_another_compilation_negative`
                // pins. A source of the file's own compilation never gets
                // here, because one patched source compiles them all into
                // its module.
                if matches!(modules.membership, Membership::Unnamed) {
                    return ClassModule::UnnamedSource(target);
                }
                return match module_named(graph, path, &name) {
                    Some(module) => ClassModule::Named(module),
                    None => ClassModule::Unknown,
                };
            }
            let Some(source) = db.lookup_file(target) else {
                return ClassModule::Unknown;
            };
            match graph.owning_module(db, source) {
                Some(node) => ClassModule::Named(ModuleRef {
                    name: &node.name,
                    exports: Some(&node.exports),
                    kind: ModuleKind::Workspace,
                }),
                None => ClassModule::UnnamedSource(target),
            }
        }
        DeclOrigin::Bytecode => {
            let Some(copy) = vlie_declaration_index::class_copy_from(db, file, tid) else {
                return ClassModule::Unknown;
            };
            // A patch archive's classes are its module's, whatever archive
            // the module's own classes come from, so a package only the
            // patch holds is the patched module's too (`--patch-module`).
            if let Some(patched) = patch_target(db, file, copy.jar_index) {
                return match module_named(graph, path, &patched) {
                    Some(module) => ClassModule::Named(module),
                    None => ClassModule::Unknown,
                };
            }
            if let Some(module) = path.of_archive(copy.jar_index) {
                return ClassModule::Named(ModuleRef {
                    name: &module.name,
                    exports: module.exports.as_deref(),
                    kind: ModuleKind::ModulePath,
                });
            }
            let is_platform = db
                .classpath()
                .and_then(|classpath| classpath.jars(db).get(copy.jar_index as usize).cloned())
                .is_some_and(|entry| entry.jdk_platform);
            if is_platform {
                return match jdk_owner(graph, &tid.fqn(db).package) {
                    Some(jdk) => ClassModule::Named(jdk),
                    None => ClassModule::Unknown,
                };
            }
            ClassModule::ClassPath
        }
        _ => ClassModule::Unknown,
    }
}

/// The archives the `--patch-module` of `file`'s compilation puts into a
/// module, each as its position in the classpath pool with that module.
fn patch_archives(db: &dyn Db, file: FileId) -> Vec<(u32, SmolStr)> {
    let Some(compilations) = db.file_compilations() else {
        return Vec::new();
    };
    let Some(id) = compilations.compilation_of(db, file) else {
        return Vec::new();
    };
    let table = compilations.compilations(db);
    let Some(compilation) = table.get(&id) else {
        return Vec::new();
    };
    if compilation.patches.is_empty() {
        return Vec::new();
    }
    let Some(classpath) = db.classpath() else {
        return Vec::new();
    };
    let jars = classpath.jars(db);
    compilation
        .patches
        .iter()
        .filter_map(|patch| {
            let index = jars.iter().position(|jar| jar.path == patch.path)?;
            Some((index as u32, patch.module.clone()))
        })
        .collect()
}

/// The module the `--patch-module` of `file`'s compilation puts classpath
/// archive `jar_index` into, or `None` for an archive it doesn't patch with.
fn patch_target(db: &dyn Db, file: FileId, jar_index: u32) -> Option<SmolStr> {
    patch_archives(db, file)
        .into_iter()
        .find_map(|(index, module)| (index == jar_index).then_some(module))
}

/// Whether classpath archive `entry` declares a class directly in `package`.
fn archive_holds(db: &dyn Db, entry: &vlie_salsa::JarEntry, package: &str) -> bool {
    vlie_library_index::jar_class_index(db, entry.jar_id(db))
        .iter()
        .any(|(fqn, _)| fqn.rsplit_once('.').is_some_and(|(pkg, _)| pkg == package))
}

/// Which workspace modules [`package_owners`] counts as holding a package.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum WorkspaceOwners {
    /// Only the modules the file's compilation observes (REQ-6964), as a
    /// named module's checks read them.
    Observed,
    /// Every module the workspace declares, as the unnamed module's checks
    /// read them, an unresolved one standing for a class-path entry.
    All,
}

/// The named modules that hold `package`: the workspace's modules `which`
/// selects, the module path's, first of each name, and the JDK's.
pub(super) fn package_owners<'a>(
    db: &dyn Db,
    file: SourceFile,
    modules: &'a FileModules<'_>,
    package: &str,
    which: WorkspaceOwners,
) -> Vec<ModuleRef<'a>> {
    let (graph, path) = (modules.graph, &*modules.path);
    let mut owners: Vec<ModuleRef<'_>> = graph
        .modules
        .iter()
        .filter(|m| m.packages.iter().any(|p| p == package))
        .filter(|m| which == WorkspaceOwners::All || module_exists(db, graph, file, &m.name))
        .map(|m| ModuleRef {
            name: &m.name,
            exports: Some(&m.exports),
            kind: ModuleKind::Workspace,
        })
        .collect();
    for module in path.in_order() {
        if module.packages.iter().any(|p| p == package)
            && path
                .named(&module.name)
                .is_some_and(|first| std::ptr::eq(first, module))
            && !owners.iter().any(|o| o.name == &module.name)
        {
            owners.push(ModuleRef {
                name: &module.name,
                exports: module.exports.as_deref(),
                kind: ModuleKind::ModulePath,
            });
        }
    }
    if let Some(jdk) = jdk_owner(graph, package)
        && !owners.iter().any(|o| o.name == jdk.name)
    {
        owners.push(jdk);
    }
    // A package a patch archive holds is the patched module's, though the
    // module's own descriptor doesn't list it.
    let file_id = file.file_id(db);
    let patches = patch_archives(db, file_id);
    if let Some(classpath) = db.classpath().filter(|_| !patches.is_empty()) {
        let jars = classpath.jars(db);
        for (index, patched) in &patches {
            if let Some(module) = module_named(graph, path, patched)
                && !owners.iter().any(|o| o.name == module.name)
                && jars
                    .get(*index as usize)
                    .is_some_and(|entry| archive_holds(db, entry, package))
            {
                owners.push(module);
            }
        }
    }
    owners
}

/// Whether a source of the unnamed module `file` sees, or a class-path
/// archive of its class view, declares types directly in `package`.
pub(super) fn unnamed_module_holds(
    db: &dyn Db,
    file: FileId,
    modules: &FileModules<'_>,
    package: &str,
) -> bool {
    let scoped = vlie_declaration_index::ScopedTypeIndex::new(db, file);
    let in_sources = scoped.types_in_package(package).iter().any(|(_, tid)| {
        matches!(
            class_module(db, file, *tid, modules),
            ClassModule::UnnamedSource(_)
        )
    });
    if in_sources {
        return true;
    }
    let Some(classpath) = db.classpath() else {
        return false;
    };
    let jars = classpath.jars(db);
    let patches = patch_archives(db, file);
    vlie_declaration_index::archives_in(db, vlie_declaration_index::ClassViewKey::of_file(db, file))
        .into_iter()
        .filter(|&index| modules.path.of_archive(index).is_none())
        .filter(|&index| !patches.iter().any(|(patch, _)| *patch == index))
        .filter_map(|index| jars.get(index as usize))
        .filter(|entry| !entry.jdk_platform)
        .any(|entry| archive_holds(db, entry, package))
}

/// Whether `package` is visible in the module `from`: one of its own, or
/// one that a module it reads exports to it (JLS 7.4.3). A module whose
/// descriptor isn't read, `from` or the JDK's, is a missing fact, which
/// answers "visible" (REQ-9784).
pub(super) fn package_visible_to(
    db: &dyn Db,
    file: SourceFile,
    modules: &FileModules<'_>,
    from: &str,
    package: &str,
) -> bool {
    let (graph, path) = (modules.graph, &*modules.path);
    let requires = graph
        .requires_of(from)
        .or_else(|| path.named(from).map(|m| m.requires.as_slice()));
    let Some(requires) = requires.filter(|_| !graph.jdk_modules.is_empty()) else {
        return true;
    };
    package_owners(db, file, modules, package, WorkspaceOwners::All)
        .iter()
        .any(|owner| {
            owner.name == from
                || graph.reads_through_with_path(
                    from,
                    requires,
                    owner.name,
                    Some(&modules.options),
                    path,
                ) && owner.exports_to(package, from, &modules.options)
        })
}
