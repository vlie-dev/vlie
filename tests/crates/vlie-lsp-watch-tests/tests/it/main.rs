// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! LSP file-watch coverage planning contracts.

use vlie_test_support as _;

use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use vlie_lsp_protocol::uri;
use vlie_lsp_watch::{InputWatch, input_watchers, watchers};
use vlie_sync_dispatch::{BuildInputs, ProjectConfig, check_model};

/// A parent of a symlinked directory belongs to the link's target. Keep
/// the watched file name so changes to a final symlink remain visible.
#[cfg(unix)]
#[test]
fn watch_target_resolves_a_link_before_its_parent() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let real = root.join("real");
    let child = real.join("child");
    std::fs::create_dir_all(&child).unwrap();
    std::os::unix::fs::symlink(&child, root.join("link")).unwrap();
    std::fs::write(root.join("baseline.json"), "{}").unwrap();
    std::os::unix::fs::symlink(root.join("baseline.json"), real.join("baseline.json")).unwrap();
    for suffix in ["link/../baseline.json", "link/../missing/../baseline.json"] {
        assert_eq!(
            vlie_lsp_watch::canonical_target_path(&root.join(suffix)),
            real.join("baseline.json")
        );
    }
}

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

/// A `.vlie.toml` above every folder gets a watcher of its own where the
/// client takes relative patterns, and one inside a folder needs none.
#[test]
fn a_config_above_every_folder_is_watched() {
    let roots = [PathBuf::from("/w/app")];
    let folder = watchers(&roots, true, &BTreeSet::new()).len();
    let above = watchers(&roots, true, &[PathBuf::from("/w/.vlie.toml")].into());
    assert_eq!(above.len(), folder + 1);
    assert_eq!(
        above[folder]["globPattern"],
        json!({"baseUri": uri::from_path(Path::new("/w")).0, "pattern": ".vlie.toml"})
    );
    let roots = [PathBuf::from("/w/app"), PathBuf::from("/other/app")];
    let configs = [
        PathBuf::from("/w/.vlie.toml"),
        PathBuf::from("/other/.vlie.toml"),
    ]
    .into();
    let both = watchers(&roots, true, &configs);
    assert_eq!(both.len(), 2 * (folder + 1));
    for config in configs {
        let directory = config.parent().unwrap();
        assert!(both.iter().any(|watcher| watcher["globPattern"]
            == json!({"baseUri": uri::from_path(directory).0, "pattern": ".vlie.toml"})));
    }
    let roots = [PathBuf::from("/w/app")];
    let inside = watchers(&roots, true, &[PathBuf::from("/w/app/.vlie.toml")].into());
    assert_eq!(inside.len(), folder);
    assert_eq!(
        watchers(&roots, false, &[PathBuf::from("/w/.vlie.toml")].into())
            .last()
            .unwrap()["globPattern"],
        "/w/.vlie.toml"
    );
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
fn user_configuration_discovery_watches_actual_filename() {
    let roots = [PathBuf::from("/w/app")];
    let user = PathBuf::from("/home/user/.config/vlie/config.toml");
    let configs = [user].into();
    let watched = watchers(&roots, true, &configs);
    assert_eq!(
        watched.last().unwrap()["globPattern"],
        json!({
            "baseUri": uri::from_path(Path::new("/home/user/.config/vlie")).0,
            "pattern": "config.toml",
        })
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
