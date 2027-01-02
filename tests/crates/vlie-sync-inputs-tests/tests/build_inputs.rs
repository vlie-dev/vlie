// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public build input discovery, content snapshot, and model freshness
//! tests.

use std::path::Path;
#[cfg(windows)]
use std::path::PathBuf;
use vlie_sync_inputs::build_inputs::{
    build_file_for, build_file_for_from, folder_holding, folder_holding_from,
};
use vlie_test_mocks::MemoryWorkspaceSource;
use vlie_test_support as _;

/// A descriptor uses root order, then descriptor preference, and a
/// document selects its deepest folder even when that folder has no
/// descriptor.
#[test]
fn build_file_for_respects_folder_and_descriptor_precedence() {
    let outer = std::path::absolute("virtual-outer").unwrap();
    let inner = outer.join("inner");
    let mut source = MemoryWorkspaceSource::new(outer.clone());
    source.directory(&inner);
    source.file(outer.join("pom.xml"), "");
    source.file(outer.join("build.gradle.kts"), "");
    let roots = [outer.clone(), inner.clone()];
    assert_eq!(
        build_file_for_from(&source, &roots, None),
        Some(outer.join("build.gradle.kts"))
    );
    let document = inner.join("src/Missing.kt");
    assert_eq!(build_file_for_from(&source, &roots, Some(&document)), None);
    source.file(inner.join("BUILD"), "");
    assert_eq!(
        build_file_for_from(&source, &roots, Some(&document)),
        Some(inner.join("BUILD"))
    );
    let through_missing = outer.join("missing/../inner/src/Missing.kt");
    assert_eq!(
        build_file_for_from(&source, &roots, Some(&through_missing)),
        Some(inner.join("BUILD"))
    );
}

/// The physical document path can select a folder named through a link.
#[cfg(unix)]
#[test]
fn build_file_for_preserves_the_linked_folder_spelling() {
    let temp = tempfile::tempdir().unwrap();
    let physical = temp.path().join("physical");
    let logical = temp.path().join("logical");
    std::fs::create_dir(&physical).unwrap();
    std::os::unix::fs::symlink(&physical, &logical).unwrap();
    std::fs::write(physical.join("pom.xml"), "").unwrap();
    let document = physical.join("src/Missing.java");
    assert_eq!(
        folder_holding(std::slice::from_ref(&logical), &document),
        Some(logical.clone())
    );
    assert_eq!(
        build_file_for(std::slice::from_ref(&logical), Some(&document)),
        Some(logical.join("pom.xml"))
    );
}

#[test]
fn a_path_belongs_to_its_deepest_folder() {
    let outer = std::path::absolute("virtual-workspace").unwrap();
    let mut source = MemoryWorkspaceSource::new(outer.clone());
    let inner = outer.join("app");
    source.directory(&inner);
    let roots = [outer.clone(), inner.clone()];
    assert_eq!(
        folder_holding_from(&source, &roots, &inner.join("build.gradle")),
        Some(inner)
    );
    assert_eq!(
        folder_holding_from(&source, &roots, &outer.join("pom.xml")),
        Some(outer.clone())
    );
    assert_eq!(
        folder_holding_from(
            &source,
            &roots,
            &outer.with_extension("outside").join("pom.xml")
        ),
        None
    );
}

/// Missing intermediate directories do not change the physical
/// ownership of a path that goes back up through them.
#[test]
fn folder_holding_resolves_parent_after_missing_directory() {
    let outer = std::path::absolute("virtual-outer").unwrap();
    let inner = outer.join("inner");
    let mut source = MemoryWorkspaceSource::new(outer.clone());
    source.directory(&inner);
    let roots = [outer.clone(), inner.clone()];
    let path = outer.join("missing/../inner/App.java");
    assert_eq!(folder_holding_from(&source, &roots, &path), Some(inner));
}

#[cfg(unix)]
#[test]
fn folder_holding_matches_files_reached_through_a_workspace_alias() {
    use std::os::unix::fs::symlink;

    let real = tempfile::tempdir().unwrap();
    let inner = real.path().join("inner");
    let file = inner.join("src/App.java");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "class App {}").unwrap();
    let missing = inner.join("src/test/java/Missing.java");

    let alias_parent = tempfile::tempdir().unwrap();
    let outer_alias = alias_parent.path().join("outer-alias");
    let inner_alias = alias_parent.path().join("inner-alias");
    symlink(real.path(), &outer_alias).unwrap();
    symlink(&inner, &inner_alias).unwrap();

    // Single aliased root matches canonical file path and missing descendant.
    let single = vec![outer_alias.clone()];
    assert_eq!(folder_holding(&single, &file), Some(outer_alias.clone()));
    assert_eq!(folder_holding(&single, &missing), Some(outer_alias));

    // Overlapping real outer root + aliased deeper root must choose the deeper root
    // for both existing and missing files under the deeper folder.
    let overlapping = vec![real.path().canonicalize().unwrap(), inner_alias.clone()];
    assert_eq!(
        folder_holding(&overlapping, &file),
        Some(inner_alias.clone()),
        "an aliased deeper folder must win over an outer real folder"
    );
    assert_eq!(
        folder_holding(&overlapping, &missing),
        Some(inner_alias),
        "a missing file under an aliased deeper folder must still select that folder"
    );
    assert_eq!(
        folder_holding(&overlapping, &real.path().join("pom.xml")),
        Some(real.path().canonicalize().unwrap())
    );
}

#[cfg(windows)]
#[test]
fn folder_holding_matches_overlapping_verbatim_and_ordinary_windows_roots() {
    let strip_verbatim = |path: &Path| -> PathBuf {
        let text = path.to_string_lossy();
        PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text))
    };
    let tmp = tempfile::tempdir().unwrap();
    let verbatim_outer = tmp.path().canonicalize().unwrap();
    let ordinary_outer = strip_verbatim(&verbatim_outer);
    let verbatim_inner = verbatim_outer.join("inner");
    let ordinary_inner = ordinary_outer.join("inner");
    let file = ordinary_inner.join("src/App.java");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "class App {}").unwrap();
    let missing = verbatim_inner.join("src/test/java/Missing.java");

    let roots = vec![ordinary_outer.clone(), verbatim_inner.clone()];
    assert_eq!(folder_holding(&roots, &file), Some(verbatim_inner.clone()));
    assert_eq!(folder_holding(&roots, &missing), Some(verbatim_inner));
    assert_eq!(
        folder_holding(&roots, &verbatim_outer.join("pom.xml")),
        Some(ordinary_outer)
    );
}

#[test]
fn build_file_for_requires_exact_workspace_file() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    std::fs::create_dir(root.join("workspace")).unwrap();
    let roots = [root.to_path_buf()];
    assert!(build_file_for(&roots, None).is_none());
    std::fs::remove_dir(root.join("workspace")).unwrap();
    std::fs::write(root.join("workspace"), "").unwrap();
    assert!(build_file_for(&roots, None).is_none());
    std::fs::remove_file(root.join("workspace")).unwrap();
    std::fs::write(root.join("WORKSPACE"), "").unwrap();
    assert_eq!(build_file_for(&roots, None), Some(root.join("WORKSPACE")));
    std::fs::write(root.join("MODULE.bazel"), "").unwrap();
    assert_eq!(
        build_file_for(&roots, None),
        Some(root.join("MODULE.bazel"))
    );

    let mut source = MemoryWorkspaceSource::new(root.to_path_buf());
    source.file(root.join("workspace"), "");
    source.case_alias(root.join("WORKSPACE"), root.join("workspace"));
    assert!(build_file_for_from(&source, &roots, None).is_none());
    source.file(root.join("MODULE.bazel"), "");
    assert_eq!(
        build_file_for_from(&source, &roots, None),
        Some(root.join("MODULE.bazel"))
    );
}

#[test]
fn empty_build_inputs_admit_no_paths_or_watch_trees() {
    use vlie_sync_inputs::BuildInputs;
    let inputs = BuildInputs::default();
    let path = Path::new("workspace/pom.xml");
    assert!(inputs.files().next().is_none());
    assert!(inputs.trees().next().is_none());
    assert!(inputs.plugin_trees().next().is_none());
    assert!(!inputs.contains_file(path));
    assert!(!inputs.allows_file(path));
    assert!(!inputs.admits_file(path));
    assert!(!inputs.affected_by(path));
    assert!(!BuildInputs::name_patterns().is_empty());
}

#[test]
fn build_inputs_distinguish_named_future_files_from_ancestors_and_pruned_trees() {
    use vlie_sync_inputs::{BuildInputs, Freshness, build_input_path, check_model};

    let temp = tempfile::tempdir().unwrap();
    let root = build_input_path(temp.path());
    std::fs::write(root.join("settings.gradle"), "").unwrap();
    std::fs::write(root.join("build.gradle"), "apply from: 'scripts/tool.txt'").unwrap();
    std::fs::write(root.join(".vlie.toml"), "schema_version = 1\n").unwrap();
    std::fs::create_dir(root.join("scripts")).unwrap();
    std::fs::create_dir_all(root.join("another/.git")).unwrap();
    let (freshness, inputs) = check_model(&root, None);
    assert_eq!(freshness, Freshness::Unknown);
    let explicit = root.join("scripts/tool.txt");
    let future = root.join("app/build.gradle.kts");
    assert!(inputs.contains_file(&explicit));
    assert!(inputs.allows_file(&explicit));
    assert!(inputs.admits_file(&explicit));
    assert!(inputs.affected_by(&explicit));
    assert!(!inputs.contains_file(&future));
    assert!(inputs.allows_file(&future));
    assert!(inputs.admits_file(&future));
    assert!(inputs.affected_by(&future));
    assert!(!inputs.allows_file(&root.join("scripts")));
    assert!(!inputs.admits_file(&root.join("scripts")));
    assert!(inputs.affected_by(&root.join("scripts")));
    let nested_repository = root.join("another/pom.xml");
    assert!(inputs.allows_file(&nested_repository));
    assert!(!inputs.admits_file(&nested_repository));
    assert!(!BuildInputs::admits_root_file(&root, &nested_repository));
    assert!(BuildInputs::admits_root_file(&root, &future));
    for path in [
        root.join("src/fixture/pom.xml"),
        root.join("build/out.gradle"),
        root.join("notes.txt"),
    ] {
        assert!(!inputs.allows_file(&path), "{path:?}");
        assert!(!inputs.admits_file(&path), "{path:?}");
        assert!(!inputs.affected_by(&path), "{path:?}");
        assert!(!BuildInputs::admits_root_file(&root, &path), "{path:?}");
    }
}

#[test]
fn build_inputs_admit_bazel_packages_under_ordinary_output_names() {
    use vlie_sync_inputs::{BuildInputs, build_input_path, check_model};

    let temp = tempfile::tempdir().unwrap();
    let root = build_input_path(temp.path());
    std::fs::write(root.join("MODULE.bazel"), "").unwrap();
    std::fs::write(root.join(".vlie.toml"), "schema_version = 1\n").unwrap();
    let (_, inputs) = check_model(&root, None);
    for name in ["src/BUILD", "build/BUILD.bazel", "target/lib/defs.bzl"] {
        let path = root.join(name);
        assert!(inputs.admits_file(&path));
        assert!(BuildInputs::admits_root_file(&root, &path));
    }
    for name in [
        "bazel-out/BUILD",
        "bazel-bin/defs.bzl",
        ".git/BUILD",
        "src/Main.java",
    ] {
        let path = root.join(name);
        assert!(!inputs.admits_file(&path));
        assert!(!BuildInputs::admits_root_file(&root, &path));
    }
}

#[test]
fn discovered_plugin_trees_admit_arbitrary_names_but_exclude_build_artifacts() {
    use vlie_project_model::ProjectConfig;
    use vlie_sync_inputs::{build_input_path, check_model};

    let dir = tempfile::tempdir().unwrap();
    let base = build_input_path(dir.path());
    let root = base.join("workspace");
    let plugin = base.join("module/buildSrc");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&plugin).unwrap();
    std::fs::write(root.join(".vlie.toml"), "schema_version = 1\n").unwrap();
    let model: ProjectConfig = serde_json::from_str(r#"{"version":4,"build_system":"gradle","modules":[{"id":":module","path":"../module","source_roots":[]}]}"#).unwrap();
    let (_, inputs) = check_model(&root, Some(&model));
    assert_eq!(
        inputs.plugin_trees().collect::<Vec<_>>(),
        [plugin.as_path()]
    );
    assert!(inputs.trees().any(|tree| tree == root));
    assert!(inputs.trees().any(|tree| tree == plugin));
    for name in [
        "src/main/resources/metadata",
        "src/main/java/build/Plugin.java",
        "rules.txt",
    ] {
        let file = plugin.join(name);
        assert!(inputs.allows_file(&file));
        assert!(inputs.admits_file(&file));
    }
    for name in [
        "build/classes/Plugin.class",
        "target/result",
        ".gradle/record",
    ] {
        let file = plugin.join(name);
        assert!(!inputs.allows_file(&file));
        assert!(!inputs.admits_file(&file));
    }
}

#[test]
fn watch_queries_use_the_same_source_for_directory_pruning_and_aliases() {
    use vlie_sync_inputs::hashes::build_files_and_inputs_from;
    let root = std::path::absolute("virtual-watch-root").unwrap();
    let mut source = MemoryWorkspaceSource::new(root.clone());
    source.file(
        root.join("build.gradle"),
        "apply from: 'scripts/future.conf'",
    );
    source.directory(root.join("scripts"));
    source.directory(root.join("app"));
    source.file(root.join("nested/.git"), "gitdir: other");
    source.link(root.join("app-alias"), root.join("app"));
    source.link(root.join("script-alias"), root.join("scripts"));
    let (_, inputs) = build_files_and_inputs_from(&source, &root, None);

    let named = root.join("scripts/future.conf");
    assert!(inputs.contains_file(&named));
    assert!(inputs.admits_file_from(&source, &named));
    assert!(inputs.affected_by_from(&source, &named));
    assert!(inputs.affected_by_from(&source, &root.join("script-alias/future.conf")));
    assert!(inputs.affected_by_from(&source, &root.join("scripts")));
    assert!(!inputs.admits_file_from(&source, &root.join("scripts")));
    let future = root.join("app/build.gradle");
    assert!(!inputs.contains_file(&future));
    assert!(inputs.admits_file_from(&source, &future));
    assert!(inputs.affected_by_from(&source, &root.join("app-alias/build.gradle")));
    let repo_input = root.join("nested/pom.xml");
    assert!(inputs.allows_file(&repo_input));
    assert!(!inputs.admits_file_from(&source, &repo_input));
    assert!(!inputs.admits_file_from(&source, &root.join("src/fixture/pom.xml")));
}

#[test]
fn initial_admission_includes_bazel_names_only_for_a_marker_or_published_model() {
    use vlie_sync_inputs::build_inputs::BuildInputs;
    use vlie_test_mocks::MemoryWorkspaceSource;
    let base = std::path::absolute("virtual-initial-inputs").unwrap();
    let mut source = MemoryWorkspaceSource::new(&base);
    let file = base.join("src/BUILD");
    source.directory(base.join("src"));
    assert!(!BuildInputs::admits_root_file_from(
        &source,
        &base,
        &file,
        |_| false
    ));
    assert!(BuildInputs::admits_root_file_from(
        &source,
        &base,
        &file,
        |root| root == base
    ));
    source.file(base.join("MODULE.bazel"), "");
    assert!(BuildInputs::admits_root_file_from(
        &source,
        &base,
        &file,
        |_| panic!("marker already established Bazel")
    ));
    source.directory(base.join("src/.git"));
    assert!(!BuildInputs::admits_root_file_from(
        &source,
        &base,
        &file,
        |_| true
    ));
    assert!(!BuildInputs::admits_root_file_from(
        &source,
        &base,
        &base.join("src/A.java"),
        |_| true
    ));
}
