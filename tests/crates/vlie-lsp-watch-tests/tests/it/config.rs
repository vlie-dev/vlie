// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which configuration paths a watch covers, and which reports it passes on.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use vlie_lsp_watch::{ConfigWatch, extension_config_watchers};
use vlie_sync_dispatch::CONFIG_FILE_NAME;
use vlie_vfs::ChangeKind;

use crate::support::{extensions, names, project, relative};

fn configured(roots: &[PathBuf], baselines: &[PathBuf]) -> ConfigWatch {
    ConfigWatch::default().with_projects(roots, baselines.iter().cloned())
}

/// REQ-1497: a name covers the file in any directory, and an import covers
/// one path.
#[test]
fn extension_configuration_is_covered_by_name_and_by_import() {
    let project = project();
    let import = project.write("shared/lombok.properties", "");
    let watch = extensions(&["lombok.config"], std::slice::from_ref(&import));
    for (path, covered) in [
        (project.root.join("lombok.config"), true),
        (PathBuf::from("/elsewhere/a/lombok.config"), true),
        (import.clone(), true),
        (
            project.base.join("shared/../shared/lombok.properties"),
            true,
        ),
        (project.root.join("lombok.properties"), false),
        (project.root.join("my.lombok.config"), false),
        (project.root.join("lombok.config/part"), false),
        (project.base.join("shared"), false),
    ] {
        assert_eq!(watch.covers(&path), covered, "{path:?}");
    }
    assert!(!ConfigWatch::default().covers(&import));
}

/// The watchers start before the project is loaded, with the names of the
/// extensions that ship.
#[test]
fn the_names_are_replaced_and_the_imports_stay() {
    let project = project();
    let import = project.write("shared/lombok.properties", "");
    let mut watch = extensions(&["own.config"], std::slice::from_ref(&import));
    watch.set_names(names(&["lombok.config"]));
    assert!(watch.covers(Path::new("/w/lombok.config")));
    assert!(!watch.covers(Path::new("/w/own.config")));
    assert!(watch.covers(&import));
}

/// A directory brings an import when it is above it. The import itself is no
/// directory, and a name that only starts the same is another place.
#[test]
fn only_a_directory_above_an_import_can_bring_it() {
    let watch = extensions(
        &[],
        &[
            PathBuf::from("/w/new-er/x.properties"),
            PathBuf::from("/w/new/a/b.properties"),
        ],
    );
    for (path, brings) in [
        ("/", true),
        ("/w", true),
        ("/w/new", true),
        ("/w/new/a", true),
        ("/w/new/a/b.properties", false),
        ("/w/new/b", false),
        ("/w/ne", false),
        ("/w/news", false),
        ("/w/new-er", true),
        ("/x", false),
    ] {
        assert_eq!(
            watch.covers_extension_ancestor(Path::new(path)),
            brings,
            "{path}"
        );
    }
    assert!(!ConfigWatch::default().covers_extension_ancestor(Path::new("/")));
}

/// A folder without a configuration can inherit it from each directory above
/// and from the user's file, so each of them is covered, whether it exists or
/// not. One with its own inherits none (REQ-9950).
#[test]
fn a_folder_covers_every_configuration_it_can_inherit() {
    let project = project();
    let watch = configured(&project.roots(), &[]);
    let mut expected: BTreeSet<_> = project
        .root
        .ancestors()
        .skip(1)
        .map(|directory| directory.join(CONFIG_FILE_NAME))
        .collect();
    // The configuration root of a test has no directory for the user's file.
    let user = vlie_sync_dispatch::config::user_config_path().unwrap();
    let user_directory = vlie_vfs::Vfs::canonical_path(user.parent().unwrap());
    assert!(!user_directory.exists(), "{user_directory:?}");
    expected.insert(user_directory.clone());
    assert_eq!(watch.project_watch_targets(), &expected);
    assert!(
        watch.covers_project_ancestor(&user_directory),
        "the directory can bring the user's file"
    );
    assert!(!watch.covers_project_ancestor(&project.base.join(CONFIG_FILE_NAME)));
    assert!(!watch.covers_project_ancestor(&project.base));

    project.write("app/.vlie.toml", "");
    let own = configured(&project.roots(), &[]);
    assert!(own.project_watch_targets().is_empty(), "{own:?}");
}

/// A folder inside another one finds its configuration there, where the
/// pattern of the outer folder covers it.
#[test]
fn a_configuration_inside_another_folder_needs_no_target() {
    let project = project();
    let roots = [project.base.clone(), project.root.clone()];
    let watch = configured(&roots, &[]);
    let targets = watch.project_watch_targets();
    assert!(!targets.contains(&project.base.join(CONFIG_FILE_NAME)));
    let above = project.base.parent().unwrap().join(CONFIG_FILE_NAME);
    assert!(targets.contains(&above), "{targets:?}");
}

/// A place a configuration came from stays covered until its generation
/// ends, because it takes effect again once the nearer one goes.
#[test]
fn places_of_project_configuration_are_retained() {
    let project = project();
    let roots = project.roots();
    let inherited = configured(&roots, &[]);
    project.write("app/.vlie.toml", "");
    let mut own = configured(&roots, &[]);
    own.retain_projects(&inherited);
    assert_eq!(
        own.project_watch_targets(),
        inherited.project_watch_targets()
    );
    let mut nothing = ConfigWatch::default();
    nothing.retain_projects(&ConfigWatch::default());
    assert_eq!(nothing, ConfigWatch::default());
}

/// Retained imports are aimed at what exists when the new plan is made.
#[test]
fn retained_imports_follow_the_directories_that_arrived() {
    let project = project();
    let roots = project.roots();
    let import = project.base.join("shared/conf/lombok.properties");
    let before =
        extensions(&[], std::slice::from_ref(&import)).with_projects(&roots, std::iter::empty());
    assert_eq!(
        extension_config_watchers(&roots, true, &before),
        [relative(&project.base, "shared")]
    );
    std::fs::create_dir_all(import.parent().unwrap()).unwrap();
    let mut now = extensions(&["own.config"], &[]).with_projects(&roots, std::iter::empty());
    now.retain_extensions(&before);
    assert!(now.covers(&import));
    assert_eq!(
        extension_config_watchers(&roots, true, &now),
        [
            relative(&project.root, "**/own.config"),
            relative(import.parent().unwrap(), "lombok.properties"),
        ]
    );
}

/// What the server's own watcher sees in a folder passes when it can change
/// a result: a source, an input, a configuration or a directory. What the
/// server and the version control write themselves doesn't.
#[test]
fn a_native_report_in_a_folder_passes_by_its_name() {
    let project = project();
    project.write("app/com.example/A.java", "");
    let roots = project.roots();
    let watch = extensions(&["lombok.config"], &[]);
    for (path, passes) in [
        ("", true),
        ("src", true),
        ("src/A.java", true),
        ("src/a.kt", true),
        ("sub/pom.xml", true),
        ("buildSrc/build/a.class", true),
        ("gradle/libs.versions.toml", true),
        ("sub/.vlie.toml", true),
        ("sub/lombok.config", true),
        (".vlie/project.json", true),
        (".vlie/lombok.config", true),
        ("com.example", true),
        ("com.gone", false),
        ("notes.txt", false),
        ("libs.versions.toml", false),
        (".vlie", false),
        (".vlie/index/data", false),
        (".vlie/A.java", false),
        (".git/HEAD", false),
        ("sub/.git/A.java", false),
    ] {
        let path = project.root.join(path);
        assert_eq!(
            watch.covers_native_event(&roots, &path, ChangeKind::Modified),
            passes,
            "{path:?}"
        );
    }
    assert!(!watch.covers_native_event(
        &roots,
        &project.base.join("other/A.java"),
        ChangeKind::Modified
    ));
}

/// Once a dot-named directory inside a folder or an external-import ancestor
/// directory is deleted from disk, `path.is_dir()` is false, yet `Deleted`
/// events must survive native filtering while `.git` and `.vlie` remain ignored.
#[test]
fn deleted_dot_named_and_external_import_directories_survive_native_filtering() {
    let project = project();
    let roots = project.roots();
    let ext_dir = project.base.join("shared.d");
    let import = ext_dir.join("lombok.properties");
    let watch = extensions(&["lombok.config"], std::slice::from_ref(&import))
        .with_projects(&roots, std::iter::empty());

    // Dot-named directory inside the folder is absent from disk after removal:
    // Modified/Created drops it, Deleted keeps it so tracked files under it are evicted.
    let dot_dir = project.root.join("com.example");
    assert!(!watch.covers_native_event(&roots, &dot_dir, ChangeKind::Modified));
    assert!(watch.covers_native_event(&roots, &dot_dir, ChangeKind::Deleted));

    // Store and VCS directories remain filtered out even on Deleted.
    assert!(!watch.covers_native_event(
        &roots,
        &project.root.join(".git/HEAD"),
        ChangeKind::Deleted
    ));
    assert!(!watch.covers_native_event(
        &roots,
        &project.root.join(".vlie/index/data"),
        ChangeKind::Deleted
    ));

    // Removed dot-named external-import ancestor directory survives Deleted.
    assert!(watch.covers_native_event(&roots, &ext_dir, ChangeKind::Deleted));

    #[cfg(unix)]
    {
        // Removed external-import ancestor reported through a symlinked parent
        // still resolves its existing parent and matches `covers_extension_ancestor`.
        let alias = project.base.join("alias");
        std::os::unix::fs::symlink(&project.base, &alias).unwrap();
        assert!(watch.covers_native_event(&roots, &alias.join("shared.d"), ChangeKind::Deleted));
    }
}

/// A checkout can lie below a directory of the version control or of the
/// server, as a linked worktree can, and its files are sources all the same.
#[test]
fn a_folder_below_a_store_directory_is_watched() {
    let project = project();
    for store in [".git", ".vlie"] {
        let root = project.base.join(store).join("trees/app");
        let roots = [root.clone()];
        let watch = ConfigWatch::default();
        for (path, passes) in [
            ("src/A.java", true),
            ("pom.xml", true),
            (".vlie/project.json", true),
            (".git/A.java", false),
            (".vlie/A.java", false),
        ] {
            let path = root.join(path);
            assert_eq!(
                watch.covers_native_event(&roots, &path, ChangeKind::Modified),
                passes,
                "{path:?}"
            );
        }
    }
}

/// A `buildSrc` makes its files inputs (REQ-1132) where it is in the folder.
/// One the folder itself lies in says nothing of the folder's files.
#[test]
fn a_build_source_directory_above_the_folder_passes_nothing_more() {
    let project = project();
    let root = project.base.join("buildSrc/app");
    let roots = [root.clone()];
    let watch = ConfigWatch::default();
    for (path, passes) in [("buildSrc/notes.txt", true), ("notes.txt", false)] {
        let path = root.join(path);
        assert_eq!(
            watch.covers_native_event(&roots, &path, ChangeKind::Modified),
            passes,
            "{path:?}"
        );
    }
}

/// The watch of a file reports everything in its directory, and only the
/// file, and a directory that can bring or take it, pass.
#[test]
fn a_native_report_outside_every_folder_passes_for_covered_files_only() {
    let project = project();
    let roots = project.roots();
    let import = project.write("shared/lombok.properties", "");
    let baseline = project.write("ci/lint/baseline.jsonl", "");
    let late = project.base.join("late/lint/baseline.jsonl");
    let watch = extensions(&[], std::slice::from_ref(&import))
        .with_projects(&roots, [baseline.clone(), late.clone()].into_iter());
    for (path, passes) in [
        (import, true),
        (project.base.join("shared"), true),
        (project.base.join("shared/Other.java"), false),
        (baseline, true),
        (project.base.join("ci/lint"), true),
        (project.base.join("ci"), true),
        (project.base.join("ci/lint/other.jsonl"), false),
        (project.base.join("ci/lint2"), false),
        (project.base.join("late"), true),
        (late, true),
        (project.base.join("late/other"), false),
        (project.base.join(CONFIG_FILE_NAME), true),
        (project.base.join("pom.xml"), false),
    ] {
        assert_eq!(
            watch.covers_native_event(&roots, &path, ChangeKind::Modified),
            passes,
            "{path:?}"
        );
    }
}

/// A baseline can lie in the directory of the store, and its changes matter
/// (REQ-9950), unlike those of the files beside it.
#[test]
fn a_baseline_in_the_store_directory_passes() {
    let project = project();
    let roots = project.roots();
    let baseline = project.write("app/.vlie/baseline.jsonl", "");
    let watch = configured(&roots, std::slice::from_ref(&baseline));
    assert!(watch.covers_native_event(&roots, &baseline, ChangeKind::Modified));
    assert!(!watch.covers_native_event(
        &roots,
        &project.root.join(".vlie/data.jsonl"),
        ChangeKind::Modified
    ));
}

/// The client names a folder by a link and the native watcher reports
/// canonical paths, or the other way about.
#[cfg(unix)]
#[test]
fn native_reports_match_through_links() {
    let project = project();
    let alias = project.base.join("alias");
    std::os::unix::fs::symlink(&project.root, &alias).unwrap();
    let real = project.write("real/lombok.properties", "");
    let linked = project.base.join("linked");
    std::os::unix::fs::symlink(real.parent().unwrap(), &linked).unwrap();
    let roots = project.roots();
    let watch = extensions(&[], &[real])
        .with_projects(&roots, std::iter::once(linked.join("baseline.jsonl")));
    for (path, passes) in [
        (alias.join("A.java"), true),
        (alias.join("notes.txt"), false),
        (alias.join(".git/A.java"), false),
        (linked.join("lombok.properties"), true),
        (linked.join("baseline.jsonl"), true),
        (project.base.join("real/baseline.jsonl"), true),
        (linked.join("other.properties"), false),
    ] {
        assert_eq!(
            watch.covers_native_event(&roots, &path, ChangeKind::Modified),
            passes,
            "{path:?}"
        );
    }
}
