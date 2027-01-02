// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Coverage of the build inputs no folder's patterns reach.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

use serde_json::{Value, json};
use vlie_lsp_watch::{InputWatch, input_watchers, watchers};
use vlie_sync_dispatch::{BuildInputs, ProjectConfig, check_model};

use crate::support::{declaring, globs, project, relative};

fn external_build() -> (tempfile::TempDir, PathBuf, PathBuf, InputWatch) {
    let dir = tempfile::tempdir().unwrap();
    let parent = dir.path().canonicalize().unwrap();
    let root = parent.join("app");
    let outside = parent.join("shared");
    for (path, text) in [
        (root.join("settings.gradle"), "includeBuild '../shared'\n"),
        (outside.join("settings.gradle"), "includeBuild 'logic'\n"),
        (outside.join("logic/settings.gradle"), ""),
        (
            outside.join("logic/build.gradle"),
            "plugins { id 'groovy-gradle-plugin' }\n",
        ),
        (outside.join("logic/src/main/groovy/Plugin.groovy"), ""),
    ] {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let model: ProjectConfig = serde_json::from_value(json!({
        "version": 2, "build_system": "gradle", "modules": [],
        "included_builds": [outside.to_string_lossy()]
    }))
    .unwrap();
    let (_, inputs) = check_model(&root, Some(&model));
    let watch = InputWatch::of(std::slice::from_ref(&root), &[Arc::new(inputs)]);
    (dir, root, outside, watch)
}

/// A file at the root of the filesystem is named as any other, whatever
/// asks for it.
#[test]
fn a_build_input_at_the_filesystem_root_is_watched_by_its_path() {
    let targets = BTreeSet::from([PathBuf::from("/.vlie.toml"), PathBuf::from("/w/a.xml")]);
    let configs = watchers(&[PathBuf::from("/app")], false, &targets);
    let patterns: Vec<_> = configs
        .iter()
        .rev()
        .take(2)
        .map(|watcher| watcher["globPattern"].clone())
        .collect();
    assert_eq!(patterns, ["/w/a.xml", "/.vlie.toml"]);

    // The same formatter names an actual external declared build input.
    let dir = tempfile::tempdir().unwrap();
    let parent = dir.path().canonicalize().unwrap();
    let root = parent.join("app");
    std::fs::create_dir(&root).unwrap();
    let outside = parent.join("a.xml");
    let model: ProjectConfig = serde_json::from_value(json!({
        "version": 2, "build_system": "gradle", "modules": [],
        "build_files": { (outside.to_string_lossy().to_string()): "old" }
    }))
    .unwrap();
    let (_, inputs) = check_model(&root, Some(&model));
    let watch = InputWatch::of(&[root], &[Arc::new(inputs)]);
    assert!(
        input_watchers(&watch, false)
            .iter()
            .any(|entry| { entry["globPattern"] == vlie_core::logical_path(&outside).as_str() })
    );
}

#[test]
fn watch_coverage_external_build_trees_include_all_conventional_inputs() {
    let (parent, root, outside, watch) = external_build();
    let prefix = format!("{}/", vlie_core::logical_path(&outside));
    let root_pattern = vlie_core::logical_path(&outside);
    let patterns: Vec<_> = input_watchers(&watch, false)
        .into_iter()
        .filter(|pattern| {
            let glob = pattern["globPattern"].as_str().unwrap();
            (glob.starts_with(&prefix) && glob.contains("/**/")) || glob == root_pattern.as_str()
        })
        .collect();
    let conventional_count = watchers(&[], false, &BTreeSet::new()).len() - 3;
    // The build's own plugin sources have their independent recursive glob.
    assert_eq!(
        patterns
            .iter()
            .filter(|pattern| {
                let glob = pattern["globPattern"].as_str().unwrap();
                glob == root_pattern.as_str() || glob.starts_with(&format!("{prefix}**/"))
            })
            .count(),
        conventional_count + 1
    );
    assert!(
        patterns
            .iter()
            .any(|pattern| pattern.to_string().contains("BUILD.bazel"))
    );
    assert!(
        patterns
            .iter()
            .any(|pattern| pattern.to_string().contains("*.gradle.kts"))
    );
    drop((parent, root));
}

/// REQ-1132: the client reports every file a sync reads by its name, in a
/// folder and in an included build outside every folder, and every file
/// of a plugin project's sources.
#[test]
fn client_watchers_cover_every_named_build_input() {
    let patterns = |watchers: &[Value]| -> Vec<String> {
        watchers
            .iter()
            .filter_map(|watcher| watcher["globPattern"].as_str())
            .map(str::to_owned)
            .collect()
    };
    let covers = |globs: &[String], base: &str, name: &str| {
        let grouped = globs.iter().any(|glob| {
            glob.strip_prefix(&format!("{base}**/{{"))
                .and_then(|rest| rest.strip_suffix('}'))
                .is_some_and(|names| names.split(',').any(|listed| listed == name))
        });
        grouped || globs.contains(&format!("{base}**/{name}"))
    };
    let folder = patterns(&watchers(&[], false, &BTreeSet::new()));
    let (_parent, _root, external, watch) = external_build();
    let prefix = format!("{}/", vlie_core::logical_path(&external));
    let outside = patterns(&input_watchers(&watch, false));
    for name in BuildInputs::name_patterns() {
        assert!(covers(&folder, "", name), "{name}: {folder:?}");
        assert!(covers(&outside, &prefix, name), "{name}: {outside:?}");
    }
    assert!(covers(&folder, "", "buildSrc/**"), "{folder:?}");
    assert!(outside.contains(&format!("{prefix}logic/src/main/**/*")));
}

/// REQ-1132: the sources of a plugin project inside a folder can have any
/// name, so they get a watcher of their own, and `buildSrc` needs none.
#[test]
fn a_plugin_project_in_a_folder_is_watched_whole() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    for (path, text) in [
        ("settings.gradle", "includeBuild 'build-logic'\n"),
        ("buildSrc/src/main/groovy/A.groovy", ""),
        ("build-logic/settings.gradle", ""),
        (
            "build-logic/build.gradle",
            "plugins { id 'groovy-gradle-plugin' }\n",
        ),
        ("build-logic/src/main/groovy/B.groovy", ""),
    ] {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let model: vlie_sync_dispatch::ProjectConfig =
        serde_json::from_str(r#"{"version":2,"build_system":"gradle","modules":[]}"#).unwrap();
    let (_, inputs) = vlie_sync_dispatch::check_model(&root, Some(&model));
    let watch = InputWatch::of(std::slice::from_ref(&root), &[Arc::new(inputs)]);
    assert!(watch.trees().is_empty(), "{watch:?}");
    let sources = root.join("build-logic/src");
    let plugin_root = root.join("build-logic/src/main");
    let patterns: Vec<_> = input_watchers(&watch, false)
        .into_iter()
        .map(|watcher| watcher["globPattern"].as_str().unwrap().to_owned())
        .collect();
    let plugin_globs: Vec<_> = patterns
        .iter()
        .filter(|pattern| pattern.ends_with("/**/*"))
        .collect();
    assert_eq!(
        plugin_globs,
        [&format!("{}/**/*", vlie_core::logical_path(&plugin_root))]
    );
    let targets: BTreeSet<_> = patterns
        .into_iter()
        .filter(|pattern| !pattern.ends_with("/**/*"))
        .collect();
    let sources = vlie_core::logical_path(&sources);
    let plugin = vlie_core::logical_path(&plugin_root);
    assert!(
        !targets
            .iter()
            .any(|file| file.starts_with(sources.as_str()) && file != plugin.as_str()),
        "the tree's watcher covers its files: {watch:?}"
    );
    // The inherited configuration files and plugin root are the explicit
    // targets of the client patterns.
    let inherited = root
        .ancestors()
        .skip(1)
        .map(|dir| dir.join(vlie_sync_dispatch::config::CONFIG_FILE_NAME))
        .chain(vlie_sync_dispatch::config::user_config_path());
    let expected: BTreeSet<_> = inherited
        .filter_map(|path| {
            let mut candidate = path.as_path();
            while !candidate.parent()?.is_dir() {
                candidate = candidate.parent()?;
            }
            Some(vlie_vfs::Vfs::canonical_path(candidate.parent()?).join(candidate.file_name()?))
        })
        .chain([plugin_root])
        .map(|path| vlie_core::logical_path(&path).to_string())
        .collect();
    assert_eq!(
        targets, expected,
        "the plugin root itself is watched for replacement: {watch:?}"
    );
}

/// The patterns of a folder are read below it, so one that is itself in a
/// `buildSrc` covers nothing of a plugin project for that.
#[test]
fn a_plugin_project_of_a_folder_in_a_build_source_directory_is_watched() {
    let project = project();
    let root = project.base.join("buildSrc");
    for (path, text) in [
        ("buildSrc/settings.gradle", "includeBuild 'logic'\n"),
        ("buildSrc/logic/settings.gradle", ""),
        (
            "buildSrc/logic/build.gradle",
            "plugins { id 'groovy-gradle-plugin' }\n",
        ),
        ("buildSrc/logic/src/main/groovy/B.groovy", ""),
    ] {
        project.write(path, text);
    }
    let watch = InputWatch::of(std::slice::from_ref(&root), &[declaring(&root, &[])]);
    let sources = vlie_core::logical_path(&root.join("logic/src/main"));
    assert!(
        globs(&input_watchers(&watch, false)).contains(&format!("{sources}/**/*")),
        "{watch:?}"
    );
}

/// A declared input inside a folder needs a watcher of its own only for a
/// name the folder's patterns miss.
#[test]
fn a_declared_input_gets_a_watcher_where_no_pattern_names_it() {
    let project = project();
    let root = &project.root;
    let odd = root.join("versions.list");
    let named = root.join("sub/pom.xml");
    let source = root.join("src/Version.java");
    let outside = project.base.join("pom.xml");
    let inputs = declaring(root, &[&odd, &named, &source, &outside]);
    for path in [&odd, &named, &source, &outside] {
        assert!(inputs.contains_file(path), "{path:?} is a declared input");
    }
    std::fs::create_dir_all(root.join("sub")).unwrap();
    std::fs::create_dir_all(root.join("src")).unwrap();
    let watch = InputWatch::of(&project.roots(), &[inputs]);
    let watched = input_watchers(&watch, true);
    let below = |directory: &str, name| relative(&project.base.join(directory), name);
    assert!(watched.contains(&below("app", "versions.list")));
    assert!(watched.contains(&relative(&project.base, "pom.xml")));
    assert!(!watched.contains(&below("app/sub", "pom.xml")));
    assert!(!watched.contains(&below("app/src", "Version.java")));
}

/// A name that a directory has to hold counts below the folder only, as the
/// client reads `**/gradle/*.versions.toml`.
#[test]
fn a_catalog_right_in_a_folder_named_gradle_gets_a_watcher() {
    let project = project();
    let root = project.base.join("gradle");
    std::fs::create_dir(&root).unwrap();
    let catalog = root.join("libs.versions.toml");
    let watch = InputWatch::of(
        std::slice::from_ref(&root),
        &[declaring(&root, &[&catalog])],
    );
    assert!(input_watchers(&watch, true).contains(&relative(&root, "libs.versions.toml")));
}

/// An input whose directory is missing is seen to arrive by the deepest
/// directory that can be watched, and then by its own name.
#[test]
fn a_missing_input_is_watched_by_its_deepest_missing_directory() {
    let project = project();
    let input = project.base.join("conf/build/versions.list");
    let inputs = declaring(&project.root, &[&input]);
    let plan = || InputWatch::of(&project.roots(), std::slice::from_ref(&inputs));
    let missing = plan();
    assert!(input_watchers(&missing, true).contains(&relative(&project.base, "conf")));
    std::fs::create_dir(project.base.join("conf")).unwrap();
    let nearer = plan();
    assert_ne!(missing, nearer);
    assert!(input_watchers(&nearer, true).contains(&relative(&project.base.join("conf"), "build")));
    std::fs::create_dir(project.base.join("conf/build")).unwrap();
    assert!(
        input_watchers(&plan(), true).contains(&relative(input.parent().unwrap(), "versions.list"))
    );
}

/// The model names a build by its canonical path, and the client opened the
/// folder through a link, so the folder holds the input all the same.
#[cfg(unix)]
#[test]
fn a_folder_opened_through_a_link_holds_its_inputs() {
    let project = project();
    let alias = project.base.join("alias");
    std::os::unix::fs::symlink(&project.root, &alias).unwrap();
    let inputs = declaring(&project.root, &[&project.root.join("sub/pom.xml")]);
    std::fs::create_dir(project.root.join("sub")).unwrap();
    let watch = InputWatch::of(&[alias], &[inputs]);
    assert!(
        !input_watchers(&watch, false)
            .iter()
            .any(|watcher| watcher.to_string().contains("sub")),
        "{watch:?}"
    );
    assert!(watch.trees().is_empty(), "{watch:?}");
}

/// A build tree that is gone is no tree to watch, and its name is watched so
/// its return is seen.
#[test]
fn a_build_tree_that_is_gone_is_watched_by_its_name() {
    let (_dir, root, outside, present) = external_build();
    assert!(present.trees().contains(&outside));
    let (_, inputs) = check_model(
        &root,
        Some(
            &serde_json::from_value(json!({
                "version": 2, "build_system": "gradle", "modules": [],
                "included_builds": [outside.to_string_lossy()]
            }))
            .unwrap(),
        ),
    );
    std::fs::remove_dir_all(&outside).unwrap();
    let gone = InputWatch::of(std::slice::from_ref(&root), &[Arc::new(inputs)]);
    assert!(gone.trees().is_empty(), "{gone:?}");
    let watched = input_watchers(&gone, true);
    assert!(watched.contains(&relative(outside.parent().unwrap(), "shared")));
    assert!(!watched.contains(&relative(&outside, "**/buildSrc/**")));
}
