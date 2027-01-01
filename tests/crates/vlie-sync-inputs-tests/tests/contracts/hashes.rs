// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::Path;
use vlie_project_model::model::ProjectConfig;
use vlie_sync_inputs::{
    build_inputs::resolved,
    hashes::{
        build_files_and_inputs, is_build_input,
        names::{self, is_named_input, module_files},
    },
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
    let (_, inputs) = build_files_and_inputs(&root, Some(&config));
    for module in [base.join("shared"), root.join("src/it/fixture")] {
        for name in module_files(false) {
            assert!(is_named_input(Path::new(name)), "{name}");
            assert!(inputs.affected_by(&module.join(name)), "{name}");
        }
        let plugin = module.join("buildSrc/src/main/java/Added.java");
        assert!(inputs.affected_by(&plugin), "{}", plugin.display());
        for other in ["MODULE.bazel", "WORKSPACE", "BUILD", "notes.txt"] {
            assert!(!inputs.affected_by(&module.join(other)), "{other}");
        }
    }
    assert!(
        module_files(true)
            .iter()
            .all(|name| is_named_input(Path::new(name)))
    );
}

#[test]
fn dot_gradle_and_bare_settings_prefix_are_not_build_inputs() {
    assert!(!is_named_input(Path::new(".gradle")));
    assert!(!is_build_input(Path::new(".gradle")));
    assert!(!is_named_input(Path::new("settings.gradle.")));
    assert!(!names::is_gradle_script(".gradle"));
    assert!(!names::is_gradle_script(".gradle.kts"));
    assert!(names::is_gradle_script("build.gradle"));
}
