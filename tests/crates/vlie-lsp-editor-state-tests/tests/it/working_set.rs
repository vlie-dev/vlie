// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which files and modules the working set of each workspace root includes
//! (REQ-9907).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rustc_hash::FxHashMap;
use salsa::Setter as _;
use serde_json::json;
use tempfile::TempDir;
use vlie_core::FileId;
use vlie_lsp_editor_state::working_set::{ModuleWorkingSets, WorkingSets};
use vlie_project_model::ProjectConfig;
use vlie_salsa::{CompilerOptions, ModuleAssignments, VlieDatabase};
use vlie_vfs::{FileLanguage, Vfs};
use vlie_workspace::{RootModules, SourceLayout, WorkingSet};

const FILE: FileId = FileId::new(7);

/// The working set of a model with `modules` that `patterns` select.
fn selection(modules: &[&str], patterns: &[&str]) -> WorkingSet {
    let modules: Vec<_> = modules
        .iter()
        .map(|id| json!({"id": id, "source_roots": []}))
        .collect();
    let model: ProjectConfig = serde_json::from_value(json!({
        "version": 4,
        "working_set": patterns,
        "modules": modules,
    }))
    .unwrap();
    WorkingSet::from_config(&model)
}

/// The ownership a root recorded for [`FILE`]: its module, or `None` when
/// only the catch-all indexed it.
fn owned_by(module: Option<&str>) -> RootModules {
    RootModules::from_map(FxHashMap::from_iter([(FILE, module.map(Into::into))]))
}

/// Folders that exist, because the deepest root is found by physical path.
struct Folders(TempDir);

impl Folders {
    fn new(folders: &[&str]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        for folder in folders {
            std::fs::create_dir_all(dir.path().join(folder)).unwrap();
        }
        Self(dir)
    }

    fn at(&self, path: &str) -> PathBuf {
        self.0.path().join(path)
    }
}

/// Whether `sets` includes [`FILE`] at `path`, with an empty database.
fn contains(sets: &WorkingSets, path: &Path) -> bool {
    sets.contains_file(&VlieDatabase::new(), FILE, path, FileLanguage::Java)
}

fn install(sets: &mut WorkingSets, root: PathBuf, selection: WorkingSet, files: RootModules) {
    sets.push(root, selection, files, SourceLayout::default());
}

#[test]
fn a_workspace_without_a_working_set_includes_everything() {
    let folders = Folders::new(&["w"]);
    let mut sets = WorkingSets::default();
    let file = folders.at("w/A.java");
    assert!(contains(&sets, &file), "no root");
    install(
        &mut sets,
        folders.at("w"),
        selection(&[":app"], &[]),
        owned_by(None),
    );
    assert!(contains(&sets, &file), "an unrestricted root");
    let modules = sets.module_selection();
    assert!(modules.contains_module(Some(":app"), None));
    assert!(modules.contains_module(None, Some(&file)));
    assert!(ModuleWorkingSets::default().contains_module(None, None));
}

#[test]
fn a_bootstrapped_file_follows_the_module_its_root_recorded() {
    let folders = Folders::new(&["w"]);
    for (module, included) in [
        (Some(":core"), true),
        (Some(":app"), false),
        (Some(":core:deep"), false),
        (None, false),
    ] {
        let mut sets = WorkingSets::default();
        install(
            &mut sets,
            folders.at("w"),
            selection(&[":app", ":core", ":core:deep"], &[":core"]),
            owned_by(module),
        );
        assert_eq!(
            contains(&sets, &folders.at("w/A.java")),
            included,
            "{module:?}"
        );
    }
}

/// A working set that selects no module is no missing working set.
#[test]
fn a_pattern_that_matches_nothing_excludes_every_file() {
    let folders = Folders::new(&["w"]);
    let mut sets = WorkingSets::default();
    install(
        &mut sets,
        folders.at("w"),
        selection(&[":app"], &[":gone"]),
        owned_by(Some(":app")),
    );
    assert!(!contains(&sets, &folders.at("w/A.java")));
    let modules = sets.module_selection();
    assert!(!modules.contains_module(Some(":app"), None));
}

/// The outer root records the file under a module it selects, and the nested
/// root under one it doesn't; only the nested root's word counts.
#[test]
fn the_deepest_root_decides_in_either_folder_order() {
    let folders = Folders::new(&["w/nested"]);
    for nested_first in [false, true] {
        let mut roots = [
            (folders.at("w"), ":outer", ":outer"),
            (folders.at("w/nested"), ":app", ":inner"),
        ];
        if nested_first {
            roots.reverse();
        }
        let mut sets = WorkingSets::default();
        for (root, module, selected) in roots {
            install(
                &mut sets,
                root,
                selection(&[":outer", ":app", ":inner"], &[selected]),
                owned_by(Some(module)),
            );
        }
        let case = format!("nested first: {nested_first}");
        assert!(contains(&sets, &folders.at("w/A.java")), "{case}");
        assert!(!contains(&sets, &folders.at("w/nested/A.java")), "{case}");
    }
}

#[test]
fn an_unrestricted_nested_root_lifts_the_outer_restriction() {
    let folders = Folders::new(&["w/nested", "elsewhere"]);
    let mut sets = WorkingSets::default();
    for (root, patterns) in [("w", &[":core"][..]), ("w/nested", &[])] {
        install(
            &mut sets,
            folders.at(root),
            selection(&[":app", ":core"], patterns),
            owned_by(Some(":app")),
        );
    }
    assert!(!contains(&sets, &folders.at("w/A.java")));
    assert!(contains(&sets, &folders.at("w/nested/A.java")));
    assert!(
        contains(&sets, &folders.at("elsewhere/A.java")),
        "no root's working set speaks for a file outside all of them"
    );
}

/// A root's recorded files are those of its scan. A file created later is
/// placed by the claims of the root's source layout.
#[test]
fn a_file_created_after_the_scan_follows_the_layouts_claims() {
    let folders = Folders::new(&["w/app/src", "w/core/src", "w/loose"]);
    let root = folders.at("w").canonicalize().unwrap();
    let source_root = |path: &str| json!([{"path": path, "kind": "source", "language": "java"}]);
    let model = json!({
        "version": 4,
        "build_system": "gradle",
        "working_set": [":core"],
        "modules": [
            {"id": ":app", "source_roots": source_root("app/src")},
            {"id": ":core", "source_roots": source_root("core/src")},
        ],
    });
    std::fs::create_dir(root.join(".vlie")).unwrap();
    std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();
    let report =
        vlie_workspace::bootstrap_workspace(&mut VlieDatabase::new(), &mut Vfs::new(), &root);
    let mut sets = WorkingSets::default();
    sets.push(
        root.clone(),
        report.working_set,
        report.file_modules,
        report.layout,
    );
    assert!(contains(&sets, &root.join("core/src/New.java")));
    assert!(!contains(&sets, &root.join("app/src/New.java")));
    assert!(
        !contains(&sets, &root.join("loose/New.java")),
        "the catch-all is no module of the working set"
    );
}

/// A file no claim of its root holds follows the workspace's assignments,
/// whose key names a folder when two folders have a module of one name.
#[test]
fn an_unclaimed_file_follows_the_workspaces_module_assignment() {
    let folders = Folders::new(&["w"]);
    let mut sets = WorkingSets::default();
    install(
        &mut sets,
        folders.at("w"),
        selection(&[":app", ":core"], &[":core"]),
        RootModules::default(),
    );
    let file = folders.at("w/A.java");
    assert!(!contains(&sets, &file), "no module owns the file");

    let assigned = |key: &str, names: &[(&str, &str)]| {
        let mut db = VlieDatabase::new();
        let by_file = BTreeMap::from([(FILE, key.into())]);
        let assignments = ModuleAssignments::new(&db, by_file, BTreeMap::new());
        db.set_module_assignments(assignments);
        if !names.is_empty() {
            let options = CompilerOptions::new(
                &db,
                BTreeMap::new(),
                BTreeMap::new(),
                Default::default(),
                BTreeMap::new(),
                Default::default(),
            );
            let names = names
                .iter()
                .map(|&(key, name)| (key.into(), name.into()))
                .collect();
            options.set_module_names(&mut db).to(names);
            db.set_compiler_options(options);
        }
        sets.contains_file(&db, FILE, &file, FileLanguage::Java)
    };
    assert!(assigned(":core", &[]));
    assert!(!assigned(":app", &[]));
    assert!(!assigned("w2/:core", &[]), "no name is known for the key");
    assert!(assigned("w2/:core", &[("w2/:core", ":core")]));
    assert!(!assigned("w2/:app", &[("w2/:app", ":app")]));
}

/// Two folders have a module `:app`, and only the first folder selects it.
#[test]
fn a_modules_descriptor_decides_between_folders_with_one_module_name() {
    let folders = Folders::new(&["a/nested/sub", "b/app", "elsewhere"]);
    let mut sets = WorkingSets::default();
    for (root, modules, patterns) in [
        ("a", &[":app"][..], &[":app"][..]),
        ("a/nested", &[":sub"], &[]),
        ("b", &[":app", ":core"], &[":core"]),
    ] {
        install(
            &mut sets,
            folders.at(root),
            selection(modules, patterns),
            RootModules::default(),
        );
    }
    let modules = sets.module_selection();
    for (module, descriptor, included) in [
        (Some(":app"), Some("a/app/pom.xml"), true),
        (Some(":sub"), Some("a/pom.xml"), false),
        (Some(":sub"), Some("a/nested/sub/pom.xml"), true),
        (Some(":app"), Some("b/app/pom.xml"), false),
        (Some(":core"), Some("b/pom.xml"), true),
        (None, Some("b/pom.xml"), false),
        (Some(":app"), Some("elsewhere/pom.xml"), true),
        // Without a descriptor, any folder's selection is enough, and the
        // nested folder selects every module.
        (Some(":app"), None, true),
        (Some(":unknown"), None, true),
        (None, None, true),
    ] {
        let path = descriptor.map(|path| folders.at(path));
        assert_eq!(
            modules.contains_module(module, path.as_deref()),
            included,
            "{module:?} at {descriptor:?}"
        );
    }
}

#[test]
fn a_module_without_a_descriptor_needs_one_folder_that_selects_it() {
    let folders = Folders::new(&["a", "b"]);
    let mut sets = WorkingSets::default();
    for (root, patterns) in [("a", [":app"]), ("b", [":core"])] {
        install(
            &mut sets,
            folders.at(root),
            selection(&[":app", ":core", ":tool"], &patterns),
            RootModules::default(),
        );
    }
    let modules = sets.module_selection();
    assert!(modules.contains_module(Some(":app"), None));
    assert!(modules.contains_module(Some(":core"), None));
    assert!(!modules.contains_module(Some(":tool"), None));
    assert!(!modules.contains_module(None, None));
}

#[test]
fn patterns_are_listed_root_by_root() {
    let mut sets = WorkingSets::default();
    for (root, patterns) in [
        ("/b", &[":z", ":app*"][..]),
        ("/free", &[]),
        ("/a", &[":a"]),
    ] {
        install(
            &mut sets,
            PathBuf::from(root),
            selection(&[":app"], patterns),
            RootModules::default(),
        );
    }
    assert_eq!(sets.patterns(), [":z", ":app*", ":a"]);
}

/// A reload forgets the old selection, and a job that captured it keeps it.
#[test]
fn clearing_lifts_every_restriction_but_not_a_captured_one() {
    let folders = Folders::new(&["w"]);
    let mut sets = WorkingSets::default();
    install(
        &mut sets,
        folders.at("w"),
        selection(&[":app", ":core"], &[":core"]),
        owned_by(Some(":app")),
    );
    let captured = sets.module_selection();
    sets.clear();
    assert!(contains(&sets, &folders.at("w/A.java")));
    assert!(sets.patterns().is_empty());
    assert!(sets.module_selection().contains_module(Some(":app"), None));
    assert!(!captured.contains_module(Some(":app"), None));
    install(
        &mut sets,
        folders.at("w"),
        selection(&[":app"], &[":app"]),
        owned_by(None),
    );
    assert_eq!(sets.patterns(), [":app"]);
    assert!(!contains(&sets, &folders.at("w/A.java")));
}
