// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Lower-layer JPMS module descriptors and `import module M;` export closures.
//!
//! Reads workspace `module-info.java` files via [`crate::queries::item_tree`],
//! compilation-visible classpath archives via [`vlie_stubs::jar_module`] and
//! [`vlie_stubs::jar_class_index`], and JDK descriptors via
//! [`vlie_stubs::jdk_module_descriptors_for_file`] — all below `vlie-resolve` and
//! without symbol resolution (`REQ-1000`, `REQ-2800`).

use std::collections::{BTreeSet, VecDeque};
use std::sync::Arc;

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_common::{FileId, Language};
use vlie_salsa::{Db, JarId, SourceFile};
use vlie_stubs::{ModuleExports, ModuleRequires};

use crate::item_tree::{Item, Modifiers, PackageName};
use crate::queries::item_tree;

/// The descriptor facts needed to determine ownership and imported packages.
#[derive(Clone, Debug, PartialEq, Eq)]
struct WorkspaceModuleDescriptor {
    name: SmolStr,
    root_dir: SmolStr,
    compilation: Option<vlie_salsa::CompilationId>,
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
        if !is_module_info_path(path)
            || vlie_salsa::is_source_path_file(db, file_id)
            || default_build.is_some_and(|b| !b.builds(db, file_id))
        {
            continue;
        }
        let tree = item_tree(db, sf);
        let root_dir = module_root_dir(path);
        let compilation = compilations.and_then(|c| c.compilation_of(db, file_id));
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
                name: SmolStr::new(module.name.as_str()),
                root_dir: root_dir.clone(),
                compilation: compilation.clone(),
                requires,
                exports,
            });
        }
    }
    Arc::from(out)
}

/// The named JPMS module owning `from`, or `None` when `from` belongs to the
/// unnamed module.
///
/// Checks explicit [`vlie_salsa::ModulePlacements`] first, then compilation
/// membership against [`workspace_module_descriptors`], and finally longest
/// whole-segment directory prefix over `module-info.java` roots.
fn owning_module_name(db: &dyn Db, from: FileId) -> Option<SmolStr> {
    if let Some(placement) = db
        .module_placements()
        .and_then(|placements| placements.placement_of(db, from))
    {
        return Some(match placement {
            vlie_salsa::ModulePlacement::Patch { name }
            | vlie_salsa::ModulePlacement::SourcePath { name, .. } => name,
        });
    }
    let descriptors = workspace_module_descriptors(db);
    if descriptors.is_empty() {
        return None;
    }
    if let Some(compilation) = db
        .file_compilations()
        .and_then(|compilations| compilations.compilation_of(db, from))
        && let Some(found) = descriptors
            .iter()
            .find(|d| d.compilation.as_ref() == Some(&compilation))
    {
        return Some(found.name.clone());
    }
    let path = db.lookup_file(from).map(|sf| sf.path(db).clone())?;
    if path.is_empty() {
        return None;
    }
    descriptors
        .iter()
        .filter(|d| !d.root_dir.is_empty() && path_under(&path, &d.root_dir))
        .max_by_key(|d| d.root_dir.len())
        .map(|d| d.name.clone())
}

/// The archive module named `name` visible to `from`'s compilation, selecting
/// the first matching archive in [`crate::ClassViewKey`] search order.
pub fn archive_module_named(
    db: &dyn Db,
    from: FileId,
    name: &str,
) -> Option<Arc<vlie_stubs::JarModule>> {
    archive_module_entry_named(db, from, name).map(|(_, module)| module)
}

/// The packages `import module <module>;` brings into scope for a compilation
/// unit in `from` (JLS 7.5.5, JEP 511).
///
/// Resolves `module` across workspace `module-info.java` descriptors,
/// compilation-visible classpath archives (explicit `module-info.class` and
/// automatic-module JARs), and JDK module descriptors, following
/// `requires transitive` edges in deterministic breadth-first order and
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
    let importing = owning_module_name(db, from);
    let options = vlie_salsa::javac_options_of(db, from);
    let workspace = workspace_module_descriptors(db);
    let root = name.text(db);
    let mut queue = VecDeque::from([root.clone()]);
    let mut seen = FxHashSet::default();
    let mut packages = Vec::new();

    while let Some(current) = queue.pop_front() {
        if !seen.insert(current.clone()) {
            continue;
        }

        // Patched source roots of the same module contribute their union.
        let mut sources = workspace.iter().filter(|d| d.name == current).peekable();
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
                    .filter(|e| export_visible_to(&e.targets, importing.as_deref()))
                    .map(|e| e.package.clone()),
            );
        };
        if sources.peek().is_some() {
            for source in sources {
                include(&source.requires, &source.exports);
            }
        } else if let Some((jar, module)) = archive_module_entry_named(db, from, &current) {
            if let Some(desc) = &module.descriptor {
                include(&desc.requires, &desc.exports);
            } else {
                packages.extend(automatic_module_packages(db, jar));
            }
        } else if let Some(desc) = vlie_stubs::jdk_module_descriptors_for_file(db, from)
            .iter()
            .find(|d| d.name == current)
        {
            include(&desc.requires, &desc.exports);
        } else if current == root {
            return None;
        } else {
            continue;
        }

        let target = importing.as_deref().unwrap_or("ALL-UNNAMED");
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
) -> Option<(JarId<'db>, Arc<vlie_stubs::JarModule>)> {
    let classpath = db.classpath()?;
    let jars = classpath.jars(db);
    crate::archives_in(db, crate::ClassViewKey::of_file(db, from))
        .into_iter()
        .filter_map(|index| jars.get(index as usize))
        .filter(|entry| {
            !entry.jdk_platform
                && !vlie_stubs::is_ct_sym_path(&entry.path)
                && (entry.path.extension().is_some_and(|e| e == "jar") || entry.path.is_dir())
        })
        .filter_map(|entry| {
            let jar_id = entry.jar_id(db);
            let module = vlie_stubs::jar_module(db, jar_id)?;
            Some((jar_id, module))
        })
        .find(|(_, module)| module.name == name)
}

fn automatic_module_packages(db: &dyn Db, jar_id: JarId<'_>) -> BTreeSet<SmolStr> {
    let index = vlie_stubs::jar_class_index(db, jar_id);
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

fn is_module_info_path(path: &str) -> bool {
    path.rsplit('/').next() == Some("module-info.java")
}

fn module_root_dir(path: &str) -> SmolStr {
    if path == "module-info.java" {
        return SmolStr::default();
    }
    match path.strip_suffix("/module-info.java") {
        Some(dir) => SmolStr::new(dir),
        None => SmolStr::default(),
    }
}

fn path_under(path: &str, dir: &str) -> bool {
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
}
