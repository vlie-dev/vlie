// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The watchers the client and the native watcher get for a plan.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde_json::json;
use vlie_lsp_protocol::uri;
use vlie_lsp_watch::{
    ConfigWatch, InputWatch, NativeTargets, baseline_watchers, extension_config_watchers, watchers,
};

use crate::support::{declaring, extensions, globs, project, relative};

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

/// Each folder is watched for its sources, the directories a build reads
/// whole, the model and the configuration, and a group holds names only,
/// because not every client reads a `/` in one.
#[test]
fn a_folder_is_watched_for_sources_builds_and_configuration() {
    let patterns = globs(&watchers(&[], false, &BTreeSet::new()));
    assert_eq!(patterns[0], "**/*.{java,kt,kts}");
    for expected in [
        "**/buildSrc/**",
        "**/gradle/*.versions.toml",
        "**/.mvn/maven.config",
        "**/.vlie/project.json",
        "**/.vlie.toml",
    ] {
        assert!(patterns.iter().any(|glob| glob == expected), "{expected}");
    }
    let groups: Vec<_> = patterns.iter().filter(|glob| glob.contains('{')).collect();
    assert_eq!(groups.len(), 2, "{groups:?}");
    for group in groups {
        assert!(!group[group.find('{').unwrap()..].contains('/'), "{group}");
    }
}

/// A client without relative patterns gets each pattern once, whatever the
/// number of folders, and one with them gets each for each folder.
#[test]
fn relative_patterns_name_every_folder() {
    let roots = [PathBuf::from("/w/app"), PathBuf::from("/w/other app")];
    let plain = watchers(&roots, false, &BTreeSet::new());
    let based = watchers(&roots, true, &BTreeSet::new());
    assert_eq!(globs(&plain).len(), plain.len());
    assert_eq!(based.len(), 2 * plain.len());
    for root in &roots {
        for pattern in globs(&plain) {
            assert!(based.contains(&relative(root, &pattern)), "{pattern}");
        }
    }
}

/// With no folder there is no base a pattern could be relative to.
#[test]
fn a_workspace_without_folders_gets_absolute_patterns() {
    let configs = BTreeSet::from([PathBuf::from("/w/.vlie.toml")]);
    let watched = watchers(&[], true, &configs);
    assert_eq!(globs(&watched).len(), watched.len());
    assert_eq!(globs(&watched).last().unwrap(), "/w/.vlie.toml");
}

/// REQ-1497: an extension's configuration can lie in any directory of each
/// folder.
#[test]
fn extension_configuration_is_watched_by_name_in_every_folder() {
    let watch = extensions(&["lombok.config", "own.config"], &[]);
    let roots = [PathBuf::from("/w/a"), PathBuf::from("/w/b")];
    assert_eq!(
        extension_config_watchers(&roots, true, &watch),
        [
            relative(&roots[0], "**/lombok.config"),
            relative(&roots[0], "**/own.config"),
            relative(&roots[1], "**/lombok.config"),
            relative(&roots[1], "**/own.config"),
        ]
    );
    for (roots, relative) in [(&roots[..], false), (&[], true)] {
        assert_eq!(
            globs(&extension_config_watchers(roots, relative, &watch)),
            ["**/lombok.config", "**/own.config"],
            "{roots:?}"
        );
    }
}

/// An imported file gets a watcher of its own, unless a folder's pattern
/// names it, by its path and by its canonical path.
#[test]
fn an_imported_file_is_watched_where_no_name_pattern_covers_it() {
    let project = project();
    let roots = project.roots();
    let imports = [
        project.write("app/sub/lombok.config", ""),
        project.write("app/sub/odd.properties", ""),
        project.write("shared/lombok.config", ""),
    ];
    let watch = extensions(&["lombok.config"], &imports).with_projects(&roots, std::iter::empty());
    let explicit = extension_config_watchers(&roots, true, &watch).split_off(1);
    assert_eq!(
        explicit,
        [
            relative(&project.root.join("sub"), "odd.properties"),
            relative(&project.base.join("shared"), "lombok.config"),
        ]
    );
    let absolute = globs(&extension_config_watchers(&roots, false, &watch)).split_off(1);
    assert_eq!(
        absolute,
        [&imports[1], &imports[2]].map(|path| vlie_core::logical_path(path).to_string())
    );
}

/// Discovery names imports by their canonical paths, so a folder opened
/// through a link holds them too.
#[cfg(unix)]
#[test]
fn an_import_inside_a_linked_folder_needs_no_watcher() {
    let project = project();
    let alias = project.base.join("alias");
    std::os::unix::fs::symlink(&project.root, &alias).unwrap();
    let import = project.write("app/sub/lombok.config", "");
    let roots = [alias];
    let watch = extensions(&["lombok.config"], &[import]).with_projects(&roots, std::iter::empty());
    assert_eq!(
        extension_config_watchers(&roots, true, &watch),
        [relative(&roots[0], "**/lombok.config")]
    );
}

/// A baseline is watched by its name, or by the deepest missing directory
/// above it, whether or not a folder holds it.
#[test]
fn a_baseline_is_watched_by_the_name_that_can_arrive() {
    let project = project();
    let present = project.root.join("lint.jsonl");
    let missing = project.base.join("ci/lint/baseline.jsonl");
    let watch = ConfigWatch::default()
        .with_projects(&project.roots(), [present.clone(), missing].into_iter());
    assert_eq!(
        baseline_watchers(true, &watch),
        [
            relative(&project.root, "lint.jsonl"),
            relative(&project.base, "ci"),
        ]
    );
    assert_eq!(
        baseline_watchers(false, &watch)[0],
        json!({"globPattern": vlie_core::logical_path(&present).as_str()})
    );
}

/// The native watcher walks each folder and external tree that exists, and
/// watches one by one only the files that none of them holds.
#[test]
fn native_targets_are_trees_and_the_files_outside_them() {
    let project = project();
    let missing_root = project.base.join("gone");
    let roots = [project.root.clone(), missing_root];
    let imports = [
        project.write("app/conf/inside.properties", ""),
        project.write("shared/outside.properties", ""),
    ];
    let baseline = project.base.join("ci/baseline.jsonl");
    let config = extensions(&[], &imports).with_projects(&roots, std::iter::once(baseline.clone()));
    let inputs = declaring(
        &project.root,
        &[
            &project.root.join("versions.list"),
            &project.base.join("versions.list"),
        ],
    );
    let targets = NativeTargets::of(&roots, &config, &InputWatch::of(&roots, &[inputs]));
    assert_eq!(targets.trees, BTreeSet::from([project.root.clone()]));
    for (path, watched) in [
        (&imports[0], false),
        (&imports[1], true),
        (&project.root.join("versions.list"), false),
        (&project.base.join("versions.list"), true),
        (&project.base.join(".vlie.toml"), true),
        // The directory of the baseline is what can arrive.
        (&project.base.join("ci"), true),
        (&baseline, false),
    ] {
        assert_eq!(targets.files.contains(path), watched, "{path:?}");
    }
}

/// A plugin project in a folder is walked with the folder, and a whole build
/// outside with its own tree.
#[test]
fn native_trees_take_the_external_builds_once() {
    let project = project();
    project.write("app/settings.gradle", "includeBuild '../shared'\n");
    project.write("shared/settings.gradle", "");
    let inputs = declaring(&project.root, &[]);
    let roots = project.roots();
    let extra = InputWatch::of(&roots, &[inputs]);
    let targets = NativeTargets::of(&roots, &ConfigWatch::default(), &extra);
    let shared = project.base.join("shared");
    assert_eq!(
        targets.trees,
        BTreeSet::from([project.root, shared.clone()])
    );
    assert!(
        targets.files.contains(&shared),
        "the root of the build is watched for its replacement: {:?}",
        targets.files
    );
    assert!(!targets.files.contains(&shared.join("settings.gradle")));
}
