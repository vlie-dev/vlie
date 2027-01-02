// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::Path;
use vlie_project_model::model::ProjectConfig;
use vlie_sync_inputs::{
    BuildInputs,
    build_inputs::resolved,
    hashes::{DiskBuildDiscoverySource, build_files_and_inputs_from, is_build_input},
};

fn write(root: &Path, rel: &str, content: &str) {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

/// REQ-1132: a build file can appear in a module that no walk reaches, and
/// one of another build tool can't.
#[test]
fn a_new_script_in_a_module_no_walk_reaches_is_an_input() {
    let base = tempfile::tempdir().unwrap();
    let base = resolved(base.path());
    let root = base.join("app");
    write(&root, "settings.gradle", "");
    fs::create_dir_all(root.join("src/it/fixture")).unwrap();
    fs::create_dir_all(base.join("shared")).unwrap();
    let config: ProjectConfig = serde_json::from_str(
        r#"{"version":4,"build_system":"gradle","modules":[
            {"id":":shared","path":"../shared","source_roots":[]},
            {"id":":fixture","path":"src/it/fixture","source_roots":[]}]}"#,
    )
    .unwrap();
    let (_, inputs) = build_files_and_inputs_from(&DiskBuildDiscoverySource, &root, Some(&config));
    for module in [base.join("shared"), root.join("src/it/fixture")] {
        for name in [
            "build.gradle",
            "build.gradle.kts",
            "settings.gradle",
            "settings.gradle.kts",
            "gradle.properties",
            "gradle.lockfile",
            "buildscript-gradle.lockfile",
            "pom.xml",
        ] {
            assert!(is_build_input(Path::new(name)), "{name}");
            assert!(inputs.affected_by(&module.join(name)), "{name}");
        }
        let plugin = module.join("buildSrc/src/main/java/Added.java");
        assert!(inputs.affected_by(&plugin), "{}", plugin.display());
        for other in ["MODULE.bazel", "WORKSPACE", "BUILD", "notes.txt"] {
            assert!(!inputs.affected_by(&module.join(other)), "{other}");
        }
    }
    let bazel: ProjectConfig = serde_json::from_str(
        r#"{"version":4,"build_system":"bazel","modules":[
            {"id":"shared","path":"../shared","source_roots":[]}]}"#,
    )
    .unwrap();
    let (_, inputs) = build_files_and_inputs_from(&DiskBuildDiscoverySource, &root, Some(&bazel));
    for name in ["BUILD", "BUILD.bazel"] {
        assert!(is_build_input(Path::new(name)), "{name}");
        assert!(
            inputs.affected_by(&base.join("shared").join(name)),
            "{name}"
        );
    }
}

#[test]
fn dot_gradle_and_bare_settings_prefix_are_not_build_inputs() {
    use vlie_sync_inputs::hashes::referenced_build_inputs_from;
    use vlie_test_mocks::MemoryWorkspaceSource;
    let root = std::path::absolute("virtual-gradle-names").unwrap();
    let mut source = MemoryWorkspaceSource::new(&root);
    for name in [".gradle", ".gradle.kts", "settings.gradle."] {
        assert!(!is_build_input(Path::new(name)), "{name}");
    }
    for name in [".gradle", ".gradle.kts", "build.gradle"] {
        source.file(root.join(name), "apply from: 'input.txt'");
    }
    let found = referenced_build_inputs_from(
        &source,
        &root,
        [
            Path::new(".gradle"),
            Path::new(".gradle.kts"),
            Path::new("build.gradle"),
        ],
    );
    assert_eq!(
        found,
        ["build.gradle", "input.txt"].map(std::path::PathBuf::from)
    );
}

#[test]
fn build_input_places_distinguish_build_outputs_and_plugin_sources() {
    use vlie_test_mocks::MemoryWorkspaceSource;
    let root = std::path::absolute("virtual-build-input-places").unwrap();
    let source = MemoryWorkspaceSource::new(&root);
    for (path, gradle, bazel) in [
        ("app/pom.xml", true, true),
        ("app/notes.txt", false, false),
        ("src/fixture/pom.xml", false, true),
        ("target/BUILD", false, true),
        ("buildSrc/build/plugin.kt", false, false),
        ("buildSrc/src/main/java/build/Plugin.java", true, true),
        ("buildSrc/src/main/kotlin/target/Plugin.kt", true, true),
        ("buildSrc/src/.gradle/Plugin.kt", false, false),
        (".git/BUILD", false, false),
        ("app/gradle/versions.versions.toml", true, true),
        ("app/versions.versions.toml", false, false),
    ] {
        assert_eq!(
            BuildInputs::admits_root_file_from(&source, &root, &root.join(path), |_| false),
            gradle,
            "{path}"
        );
        assert_eq!(
            BuildInputs::admits_root_file_from(&source, &root, &root.join(path), |_| true),
            bazel,
            "{path}"
        );
    }
}
