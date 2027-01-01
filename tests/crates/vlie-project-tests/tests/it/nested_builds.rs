// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Builds inside the one being synced (REQ-9762): each is synced with its
//! own tool, once, however many builds include it.

use vlie_sync_dispatch::{BuildSystemOverride, ProjectConfig, sync};

use crate::support::{Workspace, gradle_wrapper, line_count, maven_wrapper, write_script};

/// The model a stand-in Gradle writes for a build of one root module that
/// includes `included`, a JSON list.
fn root_module_including(included: &str) -> String {
    format!(
        r#"{{"version":2,"build_system":"gradle","included_builds":{included},
            "modules":[{{"id":":","path":".","source_roots":[]}}]}}"#
    )
}

/// Write a Gradle build in `dir` of `workspace` with a stand-in `gradlew`
/// that writes `model`, and return the file its runs are counted in.
fn gradle_build(workspace: &Workspace, dir: &str, model: &str) -> std::path::PathBuf {
    workspace.write(&format!("{dir}/settings.gradle.kts"), "");
    workspace.write(&format!("{dir}/build.gradle.kts"), "plugins { java }\n");
    let dir = workspace.root.join(dir);
    let runs = dir.join("runs.txt");
    gradle_wrapper(&dir, &runs, "", model);
    runs
}

fn ids(model: &ProjectConfig) -> Vec<&str> {
    model.modules.iter().map(|m| m.id.as_str()).collect()
}

/// `--build-system` names the tool of the build being synced. A build inside
/// it is synced with the tool its own files name.
#[test]
fn a_named_build_system_is_the_outermost_builds_alone() {
    let workspace = Workspace::trusted();
    let root = &workspace.root;
    workspace.write(
        "pom.xml",
        "<project><modelVersion>4.0.0</modelVersion><groupId>g</groupId>\
         <artifactId>a</artifactId><version>1</version></project>\n",
    );
    maven_wrapper(root, &root.join("maven-runs.txt"), "", &["."]);
    let runs = gradle_build(&workspace, "tool", &root_module_including("[]"));

    let options = workspace.options().build_system(BuildSystemOverride::Maven);
    let model = sync(root, &options).unwrap();

    assert_eq!(model.build_system.as_deref(), Some("maven"));
    assert_eq!(line_count(&runs), 1, "the nested build runs its Gradle");
    assert!(ids(&model).contains(&":tool"), "{:?}", ids(&model));
    assert!(
        model
            .failed_builds
            .iter()
            .all(|failed| failed.path != "tool"),
        "{:?}",
        model.failed_builds
    );
}

/// Two builds that include each other are each synced and merged once, and
/// neither is a failure.
#[test]
fn builds_that_include_each_other_are_each_merged_once() {
    let workspace = Workspace::trusted();
    let root = &workspace.root;
    gradle_build(&workspace, ".", &root_module_including(r#"["a"]"#));
    let a_runs = gradle_build(&workspace, "a", &root_module_including(r#"["../b"]"#));
    let b_runs = gradle_build(&workspace, "b", &root_module_including(r#"["../a"]"#));

    let model = sync(root, &workspace.options()).unwrap();

    assert!(model.failed_builds.is_empty(), "{:?}", model.failed_builds);
    assert_eq!(ids(&model), [":", ":a", ":b"]);
    assert_eq!((line_count(&a_runs), line_count(&b_runs)), (1, 1));
}

/// REQ-7067: a build that fails is on record once with what its tool said,
/// though two builds include it, and isn't run again.
#[test]
fn a_failed_build_two_builds_include_is_recorded_once() {
    let workspace = Workspace::trusted();
    let root = &workspace.root;
    gradle_build(&workspace, ".", &root_module_including(r#"["a","b"]"#));
    gradle_build(&workspace, "a", &root_module_including(r#"["../b"]"#));
    let runs = gradle_build(&workspace, "b", "");
    write_script(
        &root.join("b/gradlew"),
        &format!(
            "case \"$*\" in *vlieProjectModel*) ;; *) exit 0;; esac\n\
             echo x >> '{}'\n\
             echo 'BUILD FAILED: broken script' >&2\n\
             exit 1\n",
            runs.display()
        ),
    );

    let model = sync(root, &workspace.options()).unwrap();

    assert_eq!(model.failed_builds.len(), 1, "{:?}", model.failed_builds);
    let failed = &model.failed_builds[0];
    assert_eq!(failed.path, "b");
    assert!(failed.error.contains("broken script"), "{}", failed.error);
    assert_eq!(line_count(&runs), 1);
    assert_eq!(ids(&model), [":", ":a"]);
}
