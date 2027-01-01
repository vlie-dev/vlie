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
use vlie_core::{FileId, Language};
use vlie_salsa::{Db, JarId, SourceFile};
use vlie_binary_archives::{ModuleExports, ModuleRequires};

use vlie_item_tree::item_tree::{Item, Modifiers, PackageName};
use vlie_item_tree::queries::item_tree;

/// The descriptor facts needed to determine ownership and imported packages.
#[derive(Clone, Debug, PartialEq, Eq)]
struct WorkspaceModuleDescriptor {
    file: FileId,
    name: SmolStr,
    root_dir: SmolStr,
    compilation: Option<vlie_salsa::CompilationId>,
    /// Whether that compilation compiles tests, as the project model marks it.
    test: bool,
    requires: Box<[ModuleRequires]>,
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
        if !vlie_parse_queries::is_java_module_info_path(path)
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
    test: bool,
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
                test: vlie_salsa::is_test_source(db, file_id),
            });
    }
    Arc::new(WorkspacePackageInfos { by_package })
}

/// The `package-info.java` file declaring `package` for the Java source file
/// `from`. When `from` belongs to a known compilation, only a descriptor in
/// that same compilation is returned so an unrelated marked split package
/// never alters another compilation's nullness defaults.
pub fn package_info_file(db: &dyn Db, from: FileId, package: &str) -> Option<FileId> {
    if package.is_empty() {
        return None;
    }
    let infos = workspace_package_info_files(db).by_package.get(package)?;
    let compilation = db
        .file_compilations()
        .and_then(|c| c.compilation_of(db, from));
    if let Some(comp) = compilation.as_ref() {
        return infos
            .iter()
            .find(|info| info.compilation.as_ref() == Some(comp))
            .map(|info| info.file);
    }
    infos
        .iter()
        .filter(|info| info.compilation.is_none())
        .min_by_key(|info| info.test)
        .map(|info| info.file)
}

/// The archive module named `name` visible to `from`'s compilation, selecting
/// the first matching archive in [`crate::ClassViewKey`] search order.
pub fn archive_module_named(
    db: &dyn Db,
    from: FileId,
    name: &str,
) -> Option<Arc<vlie_binary_archives::JarModule>> {
    archive_module_entry_named(db, from, name).map(|(_, module)| module)
}

/// The packages `import module <module>;` brings into scope for a compilation
/// unit in `from` (JLS 7.5.5, JEP 511).
///
/// Resolves `module` across workspace `module-info.java` descriptors,
/// compilation-visible classpath archives (explicit `module-info.class` and
/// automatic-module JARs), and JDK module descriptors, following
/// `requires transitive` edges in deterministic breadth-first order, reading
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
    let root = name.text(db);
    let mut queue = VecDeque::from([root.clone()]);
    let mut seen = FxHashSet::default();
    let mut packages = Vec::new();

    while let Some(current) = queue.pop_front() {
        if !seen.insert(current.clone()) {
            continue;
        }

        let sources = descriptors_read(&workspace, owner.as_ref(), &current);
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
        } else if let Some((jar, module)) = archive_module_entry_named(db, from, &current) {
            if let Some(desc) = &module.descriptor {
                include(&desc.requires, &desc.exports);
            } else {
                packages.extend(automatic_module_packages(db, jar));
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
    let classpath = db.classpath()?;
    let jars = classpath.jars(db);
    crate::archives_in(db, crate::ClassViewKey::of_file(db, from))
        .into_iter()
        .filter_map(|index| jars.get(index as usize))
        .filter(|entry| {
            !entry.jdk_platform
                && !vlie_binary_archives::is_ct_sym_path(&entry.path)
                && (entry.path.extension().is_some_and(|e| e == "jar") || entry.path.is_dir())
        })
        .filter_map(|entry| {
            let jar_id = entry.jar_id(db);
            let module = vlie_library_index::jar_module(db, jar_id)?;
            Some((jar_id, module))
        })
        .find(|(_, module)| module.name == name)
}

fn automatic_module_packages(db: &dyn Db, jar_id: JarId<'_>) -> BTreeSet<SmolStr> {
    let index = vlie_library_index::jar_class_index(db, jar_id);
    let mut pkgs = BTreeSet::new();
    for (fqn, _) in index.iter() {
        let Some((pkg, _)) = fqn.rsplit_once('.') else {
            continue;
        };
        if !pkg.is_empty() && !pkg.starts_with("META-INF") {
            pkgs.insert(SmolStr::new(pkg));
        }
    }
    pkgs
}

fn export_visible_to(targets: &[SmolStr], importing: Option<&str>) -> bool {
    targets.is_empty() || importing.is_some_and(|imp| targets.iter().any(|t| t == imp))
}

fn module_root_dir(path: &str) -> SmolStr {
    if path == "module-info.java" {
        return SmolStr::default();
    }
    if path == "/module-info.java" {
        return SmolStr::new_static("/");
    }
    match path.strip_suffix("/module-info.java") {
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
    path == dir
        || (path.len() > dir.len() && path.as_bytes()[dir.len()] == b'/' && path.starts_with(dir))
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

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use vlie_salsa::TestDb;

    #[test]
    fn project_module_exports_transitive_and_qualified() {
        let mut db = TestDb::new();
        db.add_file_at(
            "/w/core/module-info.java",
            "module mod.core { exports com.core.api; exports com.core.friend to mod.app; }",
            Language::Java,
        );
        db.add_file_at(
            "/w/mid/module-info.java",
            "module mod.mid { requires transitive mod.core; exports com.mid.api; }",
            Language::Java,
        );
        db.add_file_at(
            "/w/app/module-info.java",
            "module mod.app { requires mod.mid; }",
            Language::Java,
        );
        let (_, app_file) = db.add_file_at(
            "/w/app/Use.java",
            "import module mod.mid; class Use {}",
            Language::Java,
        );
        db.add_file_at(
            "/w/other/module-info.java",
            "module mod.other { requires mod.mid; }",
            Language::Java,
        );
        let (_, other_file) = db.add_file_at(
            "/w/other/Use.java",
            "import module mod.mid; class Use {}",
            Language::Java,
        );
        let (_, unnamed_file) = db.add_file_at(
            "/w/unnamed/Use.java",
            "import module mod.mid; class Use {}",
            Language::Java,
        );
        db.seal_workspace();

        let app_pkgs = module_import_packages(db.db(), app_file, "mod.mid")
            .expect("mod.mid resolves for mod.app");
        assert_eq!(
            app_pkgs.as_ref(),
            &[
                SmolStr::new("com.mid.api"),
                SmolStr::new("com.core.api"),
                SmolStr::new("com.core.friend"),
            ]
        );

        let other_pkgs = module_import_packages(db.db(), other_file, "mod.mid")
            .expect("mod.mid resolves for mod.other");
        assert_eq!(
            other_pkgs.as_ref(),
            &[SmolStr::new("com.mid.api"), SmolStr::new("com.core.api")]
        );

        let unnamed_pkgs = module_import_packages(db.db(), unnamed_file, "mod.mid")
            .expect("mod.mid resolves for unnamed");
        assert_eq!(
            unnamed_pkgs.as_ref(),
            &[SmolStr::new("com.mid.api"), SmolStr::new("com.core.api")]
        );
    }

    #[test]
    fn cyclic_transitive_requires_terminates() {
        let mut db = TestDb::new();
        db.add_file_at(
            "/w/a/module-info.java",
            "module a { requires transitive b; exports pa; }",
            Language::Java,
        );
        db.add_file_at(
            "/w/b/module-info.java",
            "module b { requires transitive a; exports pb; }",
            Language::Java,
        );
        let (_, use_file) = db.add_file_at("/w/u/Use.java", "class Use {}", Language::Java);
        db.seal_workspace();

        let pkgs = module_import_packages(db.db(), use_file, "a").expect("module a resolves");
        assert_eq!(pkgs.as_ref(), &[SmolStr::new("pa"), SmolStr::new("pb")]);
    }

    #[test]
    fn module_descriptor_edit_updates_packages_and_body_edit_backdates() {
        let mut db = TestDb::new();
        let (mod_sf, _) = db.add_file_at(
            "/w/lib/module-info.java",
            "module my.lib { exports com.lib.a; }",
            Language::Java,
        );
        let (code_sf, code_file) = db.add_file_at(
            "/w/app/Use.java",
            "class Use { void f() { int x = 1; } }",
            Language::Java,
        );
        db.seal_workspace();

        let desc_before = workspace_module_descriptors(db.db());
        assert_eq!(
            module_import_packages(db.db(), code_file, "my.lib").as_deref(),
            Some(&[SmolStr::new("com.lib.a")][..])
        );

        // Editing a non-module-info source file leaves descriptors equal.
        let before = module_import_packages(db.db(), code_file, "my.lib").unwrap();
        db.set_file_text(code_sf, "class Use { void f() { int x = 2; } }");
        assert_eq!(desc_before, workspace_module_descriptors(db.db()));
        let after = module_import_packages(db.db(), code_file, "my.lib").unwrap();
        assert!(
            Arc::ptr_eq(&before, &after),
            "a body edit recomputed the export closure"
        );

        // Editing module-info.java updates exported packages immediately.
        db.set_file_text(
            mod_sf,
            "module my.lib { exports com.lib.a; exports com.lib.b; }",
        );
        assert_eq!(
            module_import_packages(db.db(), code_file, "my.lib").as_deref(),
            Some(&[SmolStr::new("com.lib.a"), SmolStr::new("com.lib.b")][..])
        );
    }

    /// REQ-2856: `import module` of another module brings in what its main
    /// descriptor exports, and in a test source of the module itself what
    /// the test descriptor it is compiled against exports.
    #[test]
    fn a_test_descriptors_exports_reach_only_its_own_compilation() {
        let mut db = TestDb::new();
        let (_, main) = db.add_file_at(
            "/w/a/main/module-info.java",
            "module a { exports a.api; }",
            Language::Java,
        );
        let (_, test) = db.add_file_at(
            "/w/a/test/module-info.java",
            "module a { requires transitive kit; exports a.testkit; }",
            Language::Java,
        );
        let (_, test_use) = db.add_file_at("/w/a/test/T.java", "import module a;", Language::Java);
        db.add_file_at(
            "/w/kit/module-info.java",
            "module kit { exports kit; }",
            Language::Java,
        );
        db.add_file_at(
            "/w/b/module-info.java",
            "module b { requires a; }",
            Language::Java,
        );
        let (_, dependent) = db.add_file_at("/w/b/B.java", "import module a;", Language::Java);
        db.seal_workspace();
        let id = |name: &str| vlie_salsa::CompilationId {
            module: SmolStr::new(":a"),
            name: SmolStr::new(name),
        };
        let by_file = BTreeMap::from([
            (main, id("main")),
            (test, id("test")),
            (test_use, id("test")),
        ]);
        let compilations = BTreeMap::from([
            (id("main"), vlie_salsa::Compilation::default()),
            (id("test"), vlie_salsa::Compilation::default()),
        ]);
        let table = vlie_salsa::FileCompilations::builder(by_file, compilations)
            .tests(BTreeSet::from([id("test")]))
            .new(db.db());
        db.db_mut().set_file_compilations(table);

        let packages = |from| {
            module_import_packages(db.db(), from, "a")
                .expect("module a resolves")
                .to_vec()
        };
        assert_eq!(packages(dependent), ["a.api"]);
        assert_eq!(packages(test_use), ["a.testkit", "kit"]);
    }

    /// REQ-2856: a source its placement puts into a module reads the module
    /// through its own compilation's descriptor of it, and one whose
    /// compilation holds none through the main descriptors.
    #[test]
    fn a_placed_source_imports_through_its_own_compilations_descriptor() {
        let mut db = TestDb::new();
        let mut by_file = BTreeMap::new();
        let mut add = |path: &str, text: &str, compilation: &str| {
            let (_, file) = db.add_file_at(path, text, Language::Java);
            let id = vlie_salsa::CompilationId {
                module: SmolStr::new(":a"),
                name: SmolStr::new(compilation),
            };
            by_file.insert(file, id);
            file
        };
        const MAIN: &str = "module a { exports a.api; }";
        const TEST: &str = "module a { exports a.testkit; }";
        const USE: &str = "import module a;";
        add("/w/a/main/module-info.java", MAIN, "main");
        add("/w/a/test/module-info.java", TEST, "test");
        let own = add("/w/a/test/T.java", USE, "test");
        let elsewhere = add("/w/a/generated/G.java", USE, "test");
        let bare = add("/w/a/it/I.java", USE, "integrationTest");
        db.seal_workspace();
        let ids: BTreeSet<_> = by_file.values().cloned().collect();
        let tests = ids.iter().filter(|id| id.name == "test").cloned().collect();
        let compilations = ids
            .into_iter()
            .map(|id| (id, vlie_salsa::Compilation::default()))
            .collect();
        let table = vlie_salsa::FileCompilations::builder(by_file, compilations)
            .tests(tests)
            .new(db.db());
        db.db_mut().set_file_compilations(table);
        let patch = vlie_salsa::ModulePlacement::Patch {
            name: SmolStr::new("a"),
        };
        let placed = [own, elsewhere, bare].map(|file| (file, patch.clone()));
        let placements = vlie_salsa::ModulePlacements::new(db.db(), BTreeMap::from(placed));
        vlie_salsa::Db::set_module_placements(db.db_mut(), placements);

        let packages = |from| {
            module_import_packages(db.db(), from, "a")
                .expect("module a resolves")
                .to_vec()
        };
        assert_eq!(packages(own), ["a.testkit"]);
        assert_eq!(packages(elsewhere), ["a.testkit"]);
        assert_eq!(packages(bare), ["a.api"]);
    }

    #[test]
    fn package_info_file_does_not_leak_across_compilations() {
        let mut db = TestDb::new();
        let mut by_file = BTreeMap::new();
        let mut add = |path: &str, text: &str, module: &str| {
            let (_, file) = db.add_file_at(path, text, Language::Java);
            let id = vlie_salsa::CompilationId {
                module: SmolStr::new(module),
                name: SmolStr::new("main"),
            };
            by_file.insert(file, id);
            file
        };
        let marked_pkg_info = add(
            "/w/mod_a/pkg/package-info.java",
            "@org.jspecify.annotations.NullMarked\npackage pkg;\n",
            ":a",
        );
        let marked_cls = add(
            "/w/mod_a/pkg/Marked.java",
            "package pkg; class Marked {}",
            ":a",
        );
        let unmarked_cls = add(
            "/w/mod_b/pkg/Unmarked.java",
            "package pkg; class Unmarked {}",
            ":b",
        );
        db.seal_workspace();
        let compilations = by_file
            .values()
            .cloned()
            .map(|id| (id, vlie_salsa::Compilation::default()))
            .collect();
        let table = vlie_salsa::FileCompilations::builder(by_file, compilations).new(db.db());
        db.db_mut().set_file_compilations(table);

        assert_eq!(
            package_info_file(db.db(), marked_cls, "pkg"),
            Some(marked_pkg_info)
        );
        assert_eq!(package_info_file(db.db(), unmarked_cls, "pkg"), None);
    }

    #[test]
    fn source_path_package_info_is_excluded() {
        let mut db = TestDb::new();
        let (_, sp_pkg_info) = db.add_file_at(
            "/w/sp/pkg/package-info.java",
            "@org.jspecify.annotations.NullMarked\npackage pkg;\n",
            Language::Java,
        );
        let (_, use_file) = db.add_file_at(
            "/w/app/pkg/Use.java",
            "package pkg; class Use {}",
            Language::Java,
        );
        let (_, root_mod) = db.add_file_at(
            "module-info.java",
            "module root.mod { exports pkg; }",
            Language::Java,
        );
        let (_, sub_mod) = db.add_file_at(
            "sub/module-info.java",
            "module sub.mod { exports sub; }",
            Language::Java,
        );
        let (_, root_rel) = db.add_file_at(
            "pkg/Root.java",
            "package pkg; class Root {}",
            Language::Java,
        );
        let (_, sub_rel) =
            db.add_file_at("sub/Sub.java", "package sub; class Sub {}", Language::Java);
        db.seal_workspace();

        let source_paths = vlie_salsa::SourcePaths::new(
            db.db(),
            BTreeMap::new(),
            None,
            BTreeSet::from([sp_pkg_info]),
        );
        db.db_mut().set_source_paths(source_paths);

        assert_eq!(package_info_file(db.db(), use_file, "pkg"), None);
        assert_eq!(owning_module_info_file(db.db(), root_rel), Some(root_mod));
        assert_eq!(owning_module_info_file(db.db(), sub_rel), Some(sub_mod));
        assert_eq!(owning_module_info_file(db.db(), use_file), None);
    }
}
