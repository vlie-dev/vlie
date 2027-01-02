// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Whether a model run generates sources, judged from the previous model
//! and file times.

use super::super::fixture::{
    age, archive, change, fake_project, fake_reactor, first_sync, sync_mock_model,
};
use std::path::Path;
use vlie_sync_core::config::FailedBuild;
use vlie_sync_core::{ProjectConfig, SyncOptions};
use vlie_sync_maven::build::{ModelLifecycle, model_lifecycle};

/// The lifecycle the next sync of `dir` starts its model run with.
fn next_lifecycle(dir: &tempfile::TempDir) -> ModelLifecycle {
    model_lifecycle(&dir.path().canonicalize().unwrap())
}

/// Rewrites the previous model of `dir` as `edit` leaves it.
fn edit_model(dir: &tempfile::TempDir, edit: impl FnOnce(&mut ProjectConfig)) {
    let mut model = vlie_sync_core::load_project_config(dir.path())
        .unwrap()
        .unwrap();
    edit(&mut model);
    std::fs::write(
        dir.path().join(".vlie/project.json"),
        serde_json::to_string(&model).unwrap(),
    )
    .unwrap();
}

/// REQ-9511: a single module's recorded source roots count whatever else
/// its previous model lacks.
#[test]
fn an_incomplete_model_keeps_a_single_modules_recorded_roots() {
    type Edit = fn(&mut ProjectConfig);
    let edits: [(&str, Edit); 3] = [
        ("module edges", |model| {
            model.module_edges_complete = Some(false);
        }),
        ("failed build", |model| {
            model.failed_builds.push(FailedBuild {
                path: ".".into(),
                error: "unresolved".into(),
                unresolved_only: false,
                downloads: Vec::new(),
            });
        }),
        ("unlisted module", |model| {
            let mut module = model.modules[0].clone();
            module.id = ":gone".into();
            module.path = Some("gone".into());
            module.source_roots.clear();
            module.compilations.clear();
            model.modules.push(module);
        }),
    ];
    for (name, edit) in edits {
        let dir = fake_project(true);
        let root = dir.path().canonicalize().unwrap();
        let source = root.join("java/A.java");
        std::fs::create_dir(root.join("java")).unwrap();
        std::fs::write(&source, "class A {}").unwrap();
        age(&root.join("java"));
        let fixture = root.join("effective-pom.fixture");
        let pom = std::fs::read_to_string(&fixture).unwrap();
        let conventional = format!("{}/src/main/java<", root.display());
        assert!(pom.contains(&conventional), "{pom}");
        let custom = format!("{}/java<", root.display());
        std::fs::write(&fixture, pom.replace(&conventional, &custom)).unwrap();
        first_sync(&dir);
        edit_model(&dir, edit);
        assert_eq!(next_lifecycle(&dir), ModelLifecycle::Skip, "{name}");
        change(&source, "class A { int x; }");
        assert_eq!(next_lifecycle(&dir), ModelLifecycle::Generate, "{name}");
    }
}

/// REQ-9511, REQ-9523: a model left by a sync that didn't resolve every
/// module, or didn't get every declared generator output, doesn't vouch for
/// the reactor.
#[test]
fn an_incomplete_previous_model_generates() {
    type Edit = fn(&mut ProjectConfig);
    let edits: [(&str, Edit); 4] = [
        ("module edges", |model| {
            model.module_edges_complete = Some(false);
        }),
        // A Maven model that states nothing may lack sibling edges.
        ("unstated module edges", |model| {
            model.module_edges_complete = None;
        }),
        ("failed build", |model| {
            model.failed_builds.push(FailedBuild {
                path: "b".into(),
                error: "unresolved".into(),
                unresolved_only: false,
                downloads: Vec::new(),
            });
        }),
        ("generated sources", |model| {
            model.modules[1].compilations[0].generated_sources_incomplete = true;
        }),
    ];
    for (name, edit) in edits {
        let dir = fake_reactor(false);
        first_sync(&dir);
        assert_eq!(next_lifecycle(&dir), ModelLifecycle::Skip, "{name}");
        edit_model(&dir, edit);
        assert_eq!(next_lifecycle(&dir), ModelLifecycle::Generate, "{name}");
    }
}

/// REQ-9511: missing generator output outdates a single module's compile
/// records too.
#[test]
fn a_single_module_with_incomplete_generation_generates() {
    let dir = fake_project(true);
    first_sync(&dir);
    assert_eq!(next_lifecycle(&dir), ModelLifecycle::Skip);
    edit_model(&dir, |model| {
        model.modules[0].compilations[0].generated_sources_incomplete = true;
    });
    assert_eq!(next_lifecycle(&dir), ModelLifecycle::Generate);
}

/// REQ-9523: the modules of a nested build merged into the model are not
/// the reactor's, while any other module the POMs don't list is a change of
/// the module set.
#[test]
fn a_merged_nested_build_leaves_the_reactor_unchanged() {
    for nested in [true, false] {
        let dir = fake_reactor(false);
        first_sync(&dir);
        std::fs::create_dir(dir.path().join("tool")).unwrap();
        if nested {
            std::fs::write(dir.path().join("tool/settings.gradle"), "").unwrap();
        }
        edit_model(&dir, |model| {
            let mut module = model.modules[1].clone();
            module.id = ":tool".into();
            module.path = Some("tool".into());
            module.source_roots.clear();
            module.compilations.clear();
            model.modules.push(module);
        });
        let expected = if nested {
            ModelLifecycle::Skip
        } else {
            ModelLifecycle::Generate
        };
        assert_eq!(next_lifecycle(&dir), expected, "nested: {nested}");
    }
}

/// REQ-9523: compile records are looked for beside the recorded class
/// output, so a custom build directory is followed and a class output
/// outside it generates.
#[test]
fn the_build_directory_follows_the_recorded_class_output() {
    for (name, custom_build_directory) in [("build directory", true), ("class output", false)] {
        let dir = fake_reactor(false);
        let root = dir.path().canonicalize().unwrap();
        let b = root.join("b").display().to_string();
        let fixture = root.join("effective-pom.fixture");
        let pom = std::fs::read_to_string(&fixture).unwrap();
        let build = format!("<directory>{b}/target</directory>");
        let replacement = if custom_build_directory {
            std::fs::rename(root.join("b/target"), root.join("b/out")).unwrap();
            format!("<directory>{b}/out</directory>")
        } else {
            format!("{build}<outputDirectory>{b}/bin/classes</outputDirectory>")
        };
        assert!(pom.contains(&build), "{pom}");
        std::fs::write(&fixture, pom.replace(&build, &replacement)).unwrap();
        first_sync(&dir);
        let expected = if custom_build_directory {
            ModelLifecycle::Skip
        } else {
            ModelLifecycle::Generate
        };
        assert_eq!(next_lifecycle(&dir), expected, "{name}");
    }
}

/// Where `b` of [`fake_reactor`] gets the sources its processor writes.
const PROCESSOR_OUTPUT: &str = "b/target/generated-sources/annotations";

/// Puts an annotation processor on the classpath of `b` in the
/// [`fake_reactor`] at `root`, built without a sibling dependency.
fn add_processor(root: &Path) {
    let jar = archive(root, true);
    std::fs::write(
        root.join("b/deps.fixture"),
        format!(
            "The following files have been resolved:\n   x:p:jar:1:provided:{}\n",
            jar.display()
        ),
    )
    .unwrap();
}

/// REQ-9511, REQ-9512, REQ-9523: a module listed by a POM file of another
/// name changes with that file, for generation and for the compile an
/// annotation processor needs.
#[test]
fn a_changed_custom_pom_file_generates_and_compiles() {
    let dir = fake_reactor(false);
    let root = dir.path().canonicalize().unwrap();
    std::fs::rename(root.join("b/pom.xml"), root.join("b/other-pom.xml")).unwrap();
    let aggregator = root.join("g/pom.xml");
    let listed = std::fs::read_to_string(&aggregator)
        .unwrap()
        .replace("../b", "../b/other-pom.xml");
    std::fs::write(&aggregator, listed).unwrap();
    age(&aggregator);
    add_processor(&root);
    std::fs::create_dir_all(root.join(PROCESSOR_OUTPUT)).unwrap();
    first_sync(&dir);
    assert_eq!(next_lifecycle(&dir), ModelLifecycle::Skip);
    change(&root.join("b/other-pom.xml"), "<project/>");
    assert_eq!(next_lifecycle(&dir), ModelLifecycle::Generate);
    let options = SyncOptions::new(dir.path().to_path_buf());
    let (_, requests) = sync_mock_model(&dir, &options);
    assert!(
        requests.iter().any(|request| request
            .args
            .first()
            .is_some_and(|arg| arg == "test-compile")),
        "{requests:?}"
    );
}

/// REQ-9523: a fresh compile record doesn't vouch for a module whose
/// processor output is missing.
#[test]
fn a_built_module_without_its_processor_output_generates() {
    let dir = fake_reactor(false);
    add_processor(&dir.path().canonicalize().unwrap());
    let model = first_sync(&dir);
    assert!(!model.is_complete(), "{model:?}");
    assert_eq!(next_lifecycle(&dir), ModelLifecycle::Generate);
}
