// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Gradle wrapper tests.

use super::*;

/// `find_gradle` must return an absolute path — see the matching
/// `find_maven` test's doc comment for why a relative wrapper path is
/// unsafe once `current_dir(root)` is applied to the spawned command.
#[test]
fn find_gradle_returns_absolute_path_for_wrapper() {
    let tmp = tempfile::TempDir::new().unwrap();
    let wrapper = tmp.path().join("gradlew");
    vlie_test_support::write_executable(&wrapper, "#!/bin/sh\n").unwrap();

    let found = find_gradle(tmp.path(), &SyncOptions::new(tmp.path().to_path_buf())).unwrap();
    assert!(found.is_absolute());
}

/// A build nested in the project without a wrapper of its own runs on
/// the project's wrapper, as the outer build runs it; a wrapper above the
/// project is never taken.
#[test]
fn a_nested_build_runs_on_the_projects_wrapper() {
    let tmp = tempfile::TempDir::new().unwrap();
    let outside = vlie_sync_inputs::build_inputs::resolved(tmp.path());
    let project = outside.join("project");
    let nested = project.join("build-tools-internal");
    std::fs::create_dir_all(&nested).unwrap();
    let wrapper = |dir: &Path| {
        let path = dir.join("gradlew");
        vlie_test_support::write_executable(&path, "#!/bin/sh\n").unwrap();
        path
    };
    let options = SyncOptions::new(project.clone())
        .with_trust_policy(vlie_project_model::TrustPolicy::ClientTrusted);
    wrapper(&outside);
    assert_ne!(
        find_gradle(&nested, &options).ok(),
        Some(outside.join("gradlew")),
        "a wrapper outside the project isn't the project's"
    );
    let own = wrapper(&project);
    assert_eq!(find_gradle(&nested, &options).unwrap(), own);
    let config = tempfile::TempDir::new().unwrap();
    vlie_project_model::trust::trust_workspace_in(&nested, Some(config.path())).unwrap();
    let nested_only = SyncOptions::new(project).with_trust_config_dir(config.path().to_path_buf());
    assert_ne!(find_gradle(&nested, &nested_only).ok(), Some(own));
    let nested_own = wrapper(&nested);
    assert_eq!(find_gradle(&nested, &options).unwrap(), nested_own);
}

/// REQ-0996: the Java versions a release runs on are the rows of
/// Gradle's compatibility table it falls in.
#[test]
fn a_gradle_release_runs_on_the_java_versions_its_compatibility_table_gives() {
    let runs_on = |name: &str| {
        GradleRelease::from_distribution(name)
            .unwrap()
            .running_java()
    };
    assert_eq!(runs_on("gradle-4.10.3-bin.zip"), 8..=10);
    assert_eq!(runs_on("gradle-5.5-all.zip"), 8..=12);
    assert_eq!(runs_on("gradle-5.5.zip"), 8..=12);
    assert_eq!(runs_on("gradle-6.0.1-bin.zip"), 8..=13);
    assert_eq!(runs_on("gradle-6.0.1.zip"), 8..=13);
    assert_eq!(runs_on("gradle-8.6-bin.zip"), 8..=21);
    assert_eq!(runs_on("gradle-8.14.6-bin.zip"), 8..=24);
    assert_eq!(runs_on("gradle-9.0.0-bin.zip"), 17..=24);
    assert_eq!(runs_on("gradle-9.1.0-rc-2-all.zip"), 17..=25);
    assert_eq!(runs_on("gradle-9.1.0-rc-2.zip"), 17..=25);
    assert_eq!(runs_on("gradle-9.2.0.zip"), 17..=25);
    assert_eq!(runs_on("gradle-9.8-bin.zip"), 17..=27);
    assert_eq!(runs_on("gradle-10.0-bin.zip"), 17..=u32::MAX);
    assert_eq!(GradleRelease::from_distribution("gradle-latest.zip"), None);
    for malformed in [
        "gradle-6.0.invalid-bin.zip",
        "gradle-6.0.1.2-bin.zip",
        "gradle-4294967296.0-bin.zip",
        "gradle-6.0.invalid.zip",
        "gradle-6.0.1.2.zip",
    ] {
        assert_eq!(GradleRelease::from_distribution(malformed), None);
    }
}
