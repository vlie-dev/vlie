// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Lower-layer JPMS module descriptors and `import module M;` export closures.
//!
//! Reads workspace `module-info.java` files via [`vlie_item_tree::queries::item_tree`],
//! compilation-visible classpath archives via [`vlie_library_index::jar_module`] and
//! [`vlie_library_index::jar_class_index`], and JDK descriptors via
//! [`vlie_library_index::jdk_module_descriptors_for_file`] — all below `vlie-name-resolution` and
//! without symbol resolution (`REQ-1000`, `REQ-2800`).

use std::cmp::Reverse;
use std::collections::{BTreeSet, VecDeque};
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;
use smol_str::SmolStr;
use vlie_binary_archives::{ModuleExports, ModuleRequires};
use vlie_core::{FileId, Language};
use vlie_salsa::{Db, JarEntry, JarId, SourceFile};

use vlie_item_tree::item_tree::{Item, Modifiers, PackageName};
use vlie_item_tree::queries::item_tree;

use crate::module_path::path_modules;

/// The descriptor facts needed to determine ownership and imported packages.
#[derive(Clone, Debug, PartialEq, Eq)]
struct WorkspaceModuleDescriptor {
    /// File containing this descriptor.
    file: FileId,
    /// Module name.
    name: SmolStr,
    /// Directory that owns this module.
    root_dir: SmolStr,
    /// The compilation that owns this module.
    compilation: Option<vlie_salsa::CompilationId>,
    /// Whether that compilation compiles tests, as the project model marks it.
    test: bool,
    /// Explicit requires directives.
    requires: Box<[ModuleRequires]>,
    /// Exported packages.
    exports: Box<[ModuleExports]>,
}

/// Every compiled workspace `module-info.java` descriptor, extracted from
/// [`item_tree`] without full parses or symbol resolution.
#[salsa::tracked(returns(clone))]
fn workspace_module_descriptors(db: &dyn Db) -> Arc<[WorkspaceModuleDescriptor]> {
    let Some(workspace) = db.workspace() else {
        return Arc::default();
    };
    let files = workspace.files(db).clone();
    let compilations = db.file_compilations();
    let default_build = db.default_build();

    let mut out = Vec::new();
    for &file_id in files.iter() {
        let Some(sf) = db.lookup_file(file_id) else {
            continue;
        };
        if sf.language(db) != Language::Java {
            continue;
        }
        let path = sf.path(db);
        if !vlie_core::is_java_module_info_path(path)
            || vlie_salsa::is_source_path_file(db, file_id)
            || default_build.is_some_and(|b| !b.builds(db, file_id))
        {
            continue;
        }
        let tree = item_tree(db, sf);
        let root_dir = module_root_dir(path);
        let compilation = compilations.and_then(|c| c.compilation_of(db, file_id));
        let test = vlie_salsa::is_test_source(db, file_id);
        for item in tree.items.iter() {
            let Item::Module(module) = item else {
                continue;
            };
            if module.name.as_str().is_empty() {
                continue;
            }
            let requires = module
                .requires
                .iter()
                .map(|r| ModuleRequires {
                    name: join_package(&r.module_name),
                    transitive: r.modifiers.contains(Modifiers::TRANSITIVE),
                    is_static: r.modifiers.contains(Modifiers::STATIC),
                })
                .collect();
            let exports = module
                .exports
                .iter()
                .map(|e| ModuleExports {
                    package: join_package(&e.package),
                    targets: e.to.iter().map(join_package).collect(),
                })
                .collect();
            out.push(WorkspaceModuleDescriptor {
                file: file_id,
                name: SmolStr::new(module.name.as_str()),
                root_dir: root_dir.clone(),
                compilation: compilation.clone(),
                test,
                requires,
                exports,
            });
        }
    }
    Arc::from(out)
}

/// The named JPMS module a file is compiled into.
struct OwningModule {
    name: SmolStr,
    /// The position among [`workspace_module_descriptors`] of the descriptor
    /// the file is compiled against; `None` for a file its placement puts
    /// into the module, whose compilation holds no descriptor of it.
    descriptor: Option<usize>,
}

/// The named JPMS module owning `from` among `descriptors`, or `None` when
/// `from` belongs to the unnamed module.
///
/// An explicit [`vlie_salsa::ModulePlacements`] entry names the module. The
/// descriptor is the one the file's compilation holds, of that module when a
/// placement names it, and otherwise the one whose root directory is the
/// longest whole-segment prefix of the file's path, which for a placed file
/// counts only when its compilation is unknown (REQ-2856).
fn owning_module(
    db: &dyn Db,
    from: FileId,
    descriptors: &[WorkspaceModuleDescriptor],
) -> Option<OwningModule> {
    let compilation = db
        .file_compilations()
        .and_then(|compilations| compilations.compilation_of(db, from));
    let placed = db
        .module_placements()
        .and_then(|placements| placements.placement_of(db, from))
        .map(|placement| match placement {
            vlie_salsa::ModulePlacement::Patch { name }
            | vlie_salsa::ModulePlacement::SourcePath { name, .. } => name,
        });
    let candidates = || {
        descriptors
            .iter()
            .enumerate()
            .filter(|(_, d)| placed.as_ref().is_none_or(|name| d.name == *name))
    };
    let compiled = compilation.as_ref().and_then(|compilation| {
        candidates().find(|(_, d)| d.compilation.as_ref() == Some(compilation))
    });
    let by_path = || {
        let file = db.lookup_file(from)?;
        let path = file.path(db);
        candidates()
            .filter(|(_, d)| path_under(path, &d.root_dir))
            .min_by_key(|(_, d)| (Reverse(d.root_dir.len()), d.test))
    };
    let descriptor = match compiled {
        None if placed.is_none() || compilation.is_none() => by_path(),
        compiled => compiled,
    }
    .map(|(index, _)| index);
    let name = placed.or_else(|| descriptor.map(|index| descriptors[index].name.clone()))?;
    Some(OwningModule { name, descriptor })
}

/// The descriptors a file of module `importing` reads module `name` through:
/// for its own module the one it is compiled against, and for another module
/// its main descriptors, because javac compiles a test root's descriptor as a
/// separate compilation no dependent one reads (REQ-2856). A module only
/// tests declare is read through their descriptors.
fn descriptors_read<'a>(
    descriptors: &'a [WorkspaceModuleDescriptor],
    importing: Option<&OwningModule>,
    name: &str,
) -> Vec<&'a WorkspaceModuleDescriptor> {
    if let Some(own) = importing
        .filter(|own| own.name == name)
        .and_then(|own| own.descriptor)
    {
        return vec![&descriptors[own]];
    }
    let (tests, mains): (Vec<_>, Vec<_>) = descriptors
        .iter()
        .filter(|d| d.name == name)
        .partition(|d| d.test);
    if mains.is_empty() { tests } else { mains }
}

/// The `module-info.java` file owning `from`, if `from` belongs to a
/// workspace JPMS module with a source descriptor.
pub fn owning_module_info_file(db: &dyn Db, from: FileId) -> Option<FileId> {
    let descriptors = workspace_module_descriptors(db);
    let owning = owning_module(db, from, &descriptors)?;
    Some(descriptors[owning.descriptor?].file)
}

/// One workspace Java `package-info.java` file indexed by its compilation
/// membership.
#[derive(Clone, Debug, PartialEq, Eq)]
struct WorkspacePackageInfo {
    file: FileId,
    compilation: Option<vlie_salsa::CompilationId>,
}

#[derive(Default, PartialEq, Eq)]
struct WorkspacePackageInfos {
    by_package: FxHashMap<SmolStr, SmallVec<[WorkspacePackageInfo; 1]>>,
}

#[salsa::tracked(returns(ref))]
fn workspace_package_info_files(db: &dyn Db) -> Arc<WorkspacePackageInfos> {
    let Some(workspace) = db.workspace() else {
        return Arc::default();
    };
    let files = workspace.files(db).clone();
    let compilations = db.file_compilations();
    let default_build = db.default_build();

    let mut by_package: FxHashMap<SmolStr, SmallVec<[WorkspacePackageInfo; 1]>> =
        FxHashMap::default();
    for &file_id in files.iter() {
        let Some(sf) = db.lookup_file(file_id) else {
            continue;
        };
        if sf.language(db) != Language::Java {
            continue;
        }
        let path = sf.path(db);
        if !(path == "package-info.java" || path.ends_with("/package-info.java"))
            || vlie_salsa::is_source_path_file(db, file_id)
            || default_build.is_some_and(|b| !b.builds(db, file_id))
        {
            continue;
        }
        let tree = item_tree(db, sf);
        let Some(pkg) = tree.package.as_ref() else {
            continue;
        };
        let package = join_package(pkg);
        if package.is_empty() {
            continue;
        }
        by_package
            .entry(package)
            .or_default()
            .push(WorkspacePackageInfo {
                file: file_id,
                compilation: compilations.and_then(|c| c.compilation_of(db, file_id)),
            });
    }
    Arc::new(WorkspacePackageInfos { by_package })
}

/// The `package-info.java` file declaring `package` for the Java source file
/// `from`. When `from` belongs to a known compilation, only a descriptor in
/// that same compilation is returned so an unrelated marked split package
/// never alters another compilation's nullness defaults, and a file of no
/// known compilation reads only a descriptor of none.
pub fn package_info_file(db: &dyn Db, from: FileId, package: &str) -> Option<FileId> {
    if package.is_empty() {
        return None;
    }
    let infos = workspace_package_info_files(db).by_package.get(package)?;
    let compilation = db
        .file_compilations()
        .and_then(|c| c.compilation_of(db, from));
    infos
        .iter()
        .find(|info| info.compilation == compilation)
        .map(|info| info.file)
}

/// The archive module named `name` visible to `from`'s compilation, selecting
/// the first matching archive on its module path. Without compiler options,
/// the class view supplies the available module descriptors.
pub fn archive_module_named(
    db: &dyn Db,
    from: FileId,
    name: &str,
) -> Option<Arc<vlie_binary_archives::JarModule>> {
    if let Some(options) = db.compiler_options() {
        return path_modules(db, &options.of_file(db, from).module_path)
            .named(name)
            .map(|module| Arc::clone(&module.archive));
    }
    archive_module_entry_named(db, from, name).map(|(_, module)| module)
}

/// The packages `import module <module>;` brings into scope for a compilation
/// unit in `from` (JLS 7.5.5, JEP 511).
///
/// Resolves `module` across workspace `module-info.java` descriptors,
/// compilation-visible classpath archives (explicit `module-info.class` and
/// automatic-module JARs), and JDK module descriptors, following
/// `requires transitive` edges in deterministic breadth-first order, from an
/// automatic module to every other one on the module path, reading
/// another module's main descriptors and never a test compilation's, and
/// honoring qualified `exports ... to` clauses and `--add-exports` options.
/// Returns `None` when no workspace, archive, or JDK module matches `module`.
pub fn module_import_packages(db: &dyn Db, from: FileId, module: &str) -> Option<Arc<[SmolStr]>> {
    let file = db.lookup_file(from)?;
    let name = vlie_salsa::Name::new(db, SmolStr::new(module));
    imported_packages(db, file, name)
}

#[salsa::tracked(returns(clone))]
fn imported_packages<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    name: vlie_salsa::Name<'db>,
) -> Option<Arc<[SmolStr]>> {
    let from = file.file_id(db);
    let workspace = workspace_module_descriptors(db);
    let owner = owning_module(db, from, &workspace);
    let importing = owner.as_ref().map(|own| own.name.as_str());
    let options = vlie_salsa::javac_options_of(db, from);
    let module_path = db
        .compiler_options()
        .map(|_| path_modules(db, &options.module_path));
    let root = name.text(db);
    let mut queue = VecDeque::from([root.clone()]);
    let mut seen = FxHashSet::default();
    let mut packages = Vec::new();
    let mut automatic_queued = false;

    while let Some(current) = queue.pop_front() {
        if !seen.insert(current.clone()) {
            continue;
        }

        let sources = descriptors_read(&workspace, owner.as_ref(), &current);
        let mut automatic = false;
        let mut include = |requires: &[ModuleRequires], exports: &[ModuleExports]| {
            queue.extend(
                requires
                    .iter()
                    .filter(|r| r.transitive)
                    .map(|r| r.name.clone()),
            );
            packages.extend(
                exports
                    .iter()
                    .filter(|e| export_visible_to(&e.targets, importing))
                    .map(|e| e.package.clone()),
            );
        };
        if !sources.is_empty() {
            for source in sources {
                include(&source.requires, &source.exports);
            }
        } else if let Some(path) = module_path.as_ref()
            && let Some(module) = path.named(&current)
        {
            if let Some(desc) = &module.archive.descriptor {
                include(&desc.requires, &desc.exports);
            } else {
                packages.extend(module.packages.iter().cloned());
                automatic = true;
            }
        } else if module_path.is_none()
            && let Some((jar, module)) = archive_module_entry_named(db, from, &current)
        {
            if let Some(desc) = &module.descriptor {
                include(&desc.requires, &desc.exports);
            } else {
                packages.extend(automatic_module_packages(db, jar));
                automatic = true;
            }
        } else if let Some(desc) = vlie_library_index::jdk_module_descriptors_for_file(db, from)
            .iter()
            .find(|d| d.name == current)
        {
            include(&desc.requires, &desc.exports);
        } else if current == root {
            return None;
        } else {
            continue;
        }

        if automatic && !std::mem::replace(&mut automatic_queued, true) {
            // Every workspace descriptor takes precedence over archives of
            // its name, including for automatic-module closure.
            let source_names: FxHashSet<_> = workspace
                .iter()
                .map(|module| module.name.as_str())
                .collect();
            if let Some(path) = module_path.as_ref() {
                queue.extend(
                    path.selected()
                        .filter(|m| m.is_automatic() && !source_names.contains(m.name.as_str()))
                        .map(|m| m.name.clone()),
                );
            } else {
                let mut selected = FxHashSet::default();
                queue.extend(
                    visible_archive_modules(db, from)
                        .filter(|(_, _, module)| selected.insert(module.name.clone()))
                        .filter(|(_, _, module)| {
                            module.descriptor.is_none()
                                && !source_names.contains(module.name.as_str())
                        })
                        .map(|(_, _, module)| module.name.clone()),
                );
            }
        }

        let target = importing.unwrap_or("ALL-UNNAMED");
        for added in &options.add_exports {
            if added.module == current && added.targets.iter().any(|t| t == target) {
                packages.push(added.package.clone());
            }
        }
    }

    let mut unique = FxHashSet::default();
    packages.retain(|p| !p.is_empty() && unique.insert(p.clone()));
    Some(Arc::from(packages))
}

fn archive_module_entry_named<'db>(
    db: &'db dyn Db,
    from: FileId,
    name: &str,
) -> Option<(JarId<'db>, Arc<vlie_binary_archives::JarModule>)> {
    visible_archive_modules(db, from)
        .find(|(_, _, module)| module.name == name)
        .map(|(_, jar, module)| (jar, module))
}

/// The modules among the library archives `from` reads, in search order.
fn visible_archive_modules(
    db: &dyn Db,
    from: FileId,
) -> impl Iterator<Item = (&JarEntry, JarId<'_>, Arc<vlie_binary_archives::JarModule>)> {
    let jars = db
        .classpath()
        .map_or(&[][..], |classpath| classpath.jars(db));
    crate::archives_in(db, crate::ClassViewKey::of_file(db, from))
        .into_iter()
        .filter_map(move |index| jars.get(index as usize))
        .filter(|entry| !entry.jdk_platform)
        .filter_map(|entry| {
            let jar_id = entry.jar_id(db);
            let module = vlie_library_index::jar_module(db, jar_id)?;
            Some((entry, jar_id, module))
        })
}

fn automatic_module_packages(db: &dyn Db, jar_id: JarId<'_>) -> BTreeSet<SmolStr> {
    let index = vlie_library_index::jar_class_index(db, jar_id);
    let mut pkgs = BTreeSet::new();
    for (fqn, _) in index.iter() {
        let Some((pkg, _)) = fqn.rsplit_once('.') else {
            continue;
        };
        if !pkg.starts_with("META-INF") {
            pkgs.insert(SmolStr::new(pkg));
        }
    }
    pkgs
}

fn export_visible_to(targets: &[SmolStr], importing: Option<&str>) -> bool {
    targets.is_empty() || importing.is_some_and(|imp| targets.iter().any(|t| t == imp))
}

/// The directory of the descriptor at `path`, empty for the relative root.
fn module_root_dir(path: &str) -> SmolStr {
    match path.strip_suffix("/module-info.java") {
        Some("") => SmolStr::new_static("/"),
        Some(dir) => SmolStr::new(dir),
        None => SmolStr::default(),
    }
}

fn path_under(path: &str, dir: &str) -> bool {
    if dir.is_empty() {
        return !path.is_empty() && !path.starts_with('/');
    }
    if dir == "/" {
        return path.starts_with('/');
    }
    path.strip_prefix(dir)
        .is_some_and(|rest| rest.starts_with('/'))
}

fn join_package(pkg: &PackageName) -> SmolStr {
    let mut out = String::new();
    for (i, seg) in pkg.segments().iter().enumerate() {
        if i > 0 {
            out.push('.');
        }
        out.push_str(seg.as_str());
    }
    SmolStr::new(out)
}
