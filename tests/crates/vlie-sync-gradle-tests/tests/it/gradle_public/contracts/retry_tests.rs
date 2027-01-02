// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;
use vlie_sync_gradle::retry::{discover_gradle_installations_under, newest_gradle_8};

#[test]
fn installed_gradle_versions_match_wrapper_distribution_versions() {
    for (name, expected) in [
        ("8.14.6", Some((GradleRelease::new(8, 14), 6))),
        ("gradle-9.1.0-rc-2", Some((GradleRelease::new(9, 1), 0))),
        ("9.1.0-rc-2", Some((GradleRelease::new(9, 1), 0))),
        ("gradle-8.14.6", Some((GradleRelease::new(8, 14), 6))),
        ("gradle-gradle-9.1.0", None),
        ("gradle-6.0.invalid", None),
        ("gradle-6.0.1.2", None),
        ("gradle-4294967296.0", None),
    ] {
        assert_eq!(GradleRelease::parse_version(name), expected, "{name}");
    }
    assert_eq!(
        GradleRelease::from_distribution("gradle-gradle-9.1.0-bin.zip"),
        None
    );
    assert_eq!(GradleRelease::from_distribution("9.1.0-bin.zip"), None);
}

#[test]
fn discovers_only_completed_wrapper_distributions_and_chooses_newest_gradle_8() {
    let tmp = tempfile::TempDir::new().unwrap();
    let mise = tmp.path().join("mise");
    let gradle = tmp.path().join("gradle");
    let binary = if cfg!(windows) {
        "gradle.bat"
    } else {
        "gradle"
    };
    let install = |dir: &Path| {
        let bin = dir.join("bin").join(binary);
        std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
        std::fs::write(&bin, "").unwrap();
        bin
    };
    install(&mise.join("installs/gradle/8.6"));
    install(&mise.join("installs/gradle/9.1"));
    let completed = gradle.join("wrapper/dists/gradle-8.14.6-bin/hash");
    let expected = install(&completed.join("gradle-8.14.6"))
        .canonicalize()
        .unwrap();
    std::fs::write(completed.join("gradle-8.14.6-bin.zip.ok"), "").unwrap();
    let incomplete = gradle.join("wrapper/dists/gradle-8.15-bin/hash");
    install(&incomplete.join("gradle-8.15"));
    let found = discover_gradle_installations_under(&mise, &gradle);
    assert_eq!(found.len(), 3);
    assert_eq!(
        newest_gradle_8(&found).unwrap().binary,
        vlie_project_model::trust::strip_verbatim_prefix(&expected)
    );
}

#[test]
fn newest_gradle_8_orders_numeric_minor_patch_and_breaks_ties_by_binary() {
    use vlie_sync_gradle::retry::InstalledGradle;
    let candidate = |major, minor, patch, name: &str| InstalledGradle {
        release: GradleRelease::new(major, minor),
        patch,
        binary: name.into(),
    };
    let entries = [
        candidate(9, 0, 0, "newer-major"),
        candidate(8, 9, 10, "older-minor"),
        candidate(8, 10, 2, "lower-patch"),
        candidate(8, 10, 3, "a"),
        candidate(8, 10, 3, "z"),
    ];
    assert_eq!(newest_gradle_8(&entries), Some(&entries[4]));
    assert_eq!(newest_gradle_8(&entries[..1]), None);
    assert_eq!(newest_gradle_8(&[]), None);
}

#[cfg(unix)]
#[test]
fn gradle_discovery_deduplicates_aliases_and_ignores_unusable_installations() {
    let dir = tempfile::tempdir().unwrap();
    let mise = dir.path().join("mise");
    let gradle = dir.path().join("gradle");
    let installs = mise.join("installs/gradle");
    let bin = installs.join("8.10.3/bin/gradle");
    std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
    std::fs::write(&bin, "").unwrap();
    std::os::unix::fs::symlink(installs.join("8.10.3"), installs.join("latest")).unwrap();
    std::fs::create_dir_all(installs.join("8.20/bin/gradle")).unwrap();
    std::fs::create_dir_all(installs.join("invalid/bin")).unwrap();
    std::fs::write(installs.join("invalid/bin/gradle"), "").unwrap();
    let found = discover_gradle_installations_under(&mise, &gradle);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].release, GradleRelease::new(8, 10));
    assert_eq!(found[0].patch, 3);
    assert_eq!(found[0].binary, bin.canonicalize().unwrap());
}

#[test]
fn gradle_discovery_skips_unversioned_sibling_launcher_in_completed_distribution() {
    let tmp = tempfile::tempdir().unwrap();
    let mise = tmp.path().join("mise");
    let gradle = tmp.path().join("gradle");
    let completed = gradle.join("wrapper/dists/gradle-8.14.6-bin/hash");
    let launcher = if cfg!(windows) {
        "gradle.bat"
    } else {
        "gradle"
    };
    let install = |name| {
        let binary = completed.join(name).join("bin").join(launcher);
        std::fs::create_dir_all(binary.parent().unwrap()).unwrap();
        std::fs::write(&binary, "").unwrap();
        binary.canonicalize().unwrap()
    };
    install("a-unversioned");
    let expected = install("gradle-8.14.6");
    std::fs::write(completed.join("gradle-8.14.6-bin.zip.ok"), "").unwrap();
    let found = discover_gradle_installations_under(&mise, &gradle);
    assert_eq!(found.len(), 1);
    assert_eq!(
        found[0].binary,
        vlie_project_model::trust::strip_verbatim_prefix(&expected)
    );
}

#[test]
fn gradle_installation_observations_distinguish_aliases_complete_markers_and_nonregular_launchers()
{
    use vlie_sync_gradle::retry::discover_gradle_installations_from;
    use vlie_test_mocks::MemoryWorkspaceSource;

    let root = Path::new(if cfg!(windows) {
        "C:/workspace"
    } else {
        "/workspace"
    });
    let mise = root.join("mise");
    let gradle = root.join("gradle");
    let launcher = if cfg!(windows) {
        "gradle.bat"
    } else {
        "gradle"
    };
    let mut source = MemoryWorkspaceSource::new(root);
    let installed = mise.join("installs/gradle/8.9.1");
    let binary = installed.join("bin").join(launcher);
    source.file(&binary, []);
    source.link(mise.join("installs/gradle/latest"), &installed);
    source.link(mise.join("installs/gradle/broken"), mise.join("missing"));
    source.directory(mise.join("installs/gradle/8.30/bin").join(launcher));
    let completed = gradle.join("wrapper/dists/gradle-8.10.2-bin/hash");
    let selected = completed.join("gradle-8.10.2/bin").join(launcher);
    source.file(&selected, []);
    source.file(completed.join("a-unversioned/bin").join(launcher), []);
    source.file(completed.join("gradle-8.10.2-bin.zip.ok"), []);
    let incomplete = gradle.join("wrapper/dists/gradle-8.20-bin/hash");
    source.file(incomplete.join("gradle-8.20/bin").join(launcher), []);
    source.directory(incomplete.join("gradle-8.20-bin.zip.ok"));

    let found = discover_gradle_installations_from(&source, &mise, &gradle);
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].binary, binary);
    assert_eq!(found[0].release, GradleRelease::new(8, 9));
    assert_eq!(found[0].patch, 1);
    assert_eq!(found[1].binary, selected);
    assert_eq!(newest_gradle_8(&found), Some(&found[1]));
}

#[test]
fn gradle_wrapper_retries_installed_gradle_8_only_for_confirmed_gradle_9_plugin_failures() {
    use vlie_core::ProcessOutput;
    use vlie_test_mocks::MockProcessRunner;

    let removed_api = "* What went wrong:\nCould not set unknown property 'fileMode' for object of type CopySpec\n";
    for (release, message, retry) in [
        ("9.1", removed_api, true),
        ("8.14", removed_api, false),
        (
            "9.1",
            "* What went wrong:\nCould not set unknown property 'fileMode' in project\n",
            false,
        ),
        (
            "9.1",
            "* What went wrong:\nbuild configuration failed\n",
            false,
        ),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let root =
            vlie_project_model::trust::strip_verbatim_prefix(&tmp.path().canonicalize().unwrap());
        let wrapper = root.join(if cfg!(windows) {
            "gradlew.bat"
        } else {
            "gradlew"
        });
        vlie_test_support::write_executable(&wrapper, "").unwrap();
        let properties = root.join("gradle/wrapper/gradle-wrapper.properties");
        std::fs::create_dir_all(properties.parent().unwrap()).unwrap();
        std::fs::write(properties, format!("distributionUrl=https\\://services.gradle.org/distributions/gradle-{release}-bin.zip\n")).unwrap();
        let mise = root.join("mise");
        let bin = if cfg!(windows) {
            "gradle.bat"
        } else {
            "gradle"
        };
        let newest = mise.join("installs/gradle/8.14.6/bin").join(bin);
        for path in [&newest, &mise.join("installs/gradle/8.9/bin").join(bin)] {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "").unwrap();
        }
        let environment = [("MISE_DATA_DIR", mise)].into_iter().collect();
        let options = SyncOptions::new(root.clone())
            .with_environment(environment)
            .with_trust_policy(vlie_project_model::TrustPolicy::ClientTrusted);
        let runner = MockProcessRunner::new();
        runner.script_with(&wrapper, move |request| {
            let model = request.args.iter().any(|arg| arg == "vlieProjectModel");
            Ok(ProcessOutput {
                success: !model,
                code: Some(i32::from(model)),
                stdout: Vec::new(),
                stderr: if model {
                    message.as_bytes().to_vec()
                } else {
                    Vec::new()
                },
            })
        });
        let model = serde_json::to_vec(&super::test_support::empty_project_config()).unwrap();
        runner.script_with(&newest, move |request| {
            if request.args.iter().any(|arg| arg == "vlieProjectModel") {
                let output = request
                    .current_dir
                    .as_ref()
                    .unwrap()
                    .join(".vlie/sync-output.json");
                std::fs::create_dir_all(output.parent().unwrap())?;
                std::fs::write(output, &model)?;
            }
            Ok(ProcessOutput {
                success: true,
                code: Some(0),
                stdout: Vec::new(),
                stderr: Vec::new(),
            })
        });
        let result = vlie_sync_gradle::extract_on_with_process(
            &root,
            &options,
            &Jvms {
                default: String::new(),
                installed: Vec::new(),
            },
            ExtractionScope::Root,
            &runner,
            &runner,
        );
        assert_eq!(result.is_ok(), retry, "{release}: {message}");
        let requests = runner.recorded_requests();
        let model_programs: Vec<_> = requests
            .iter()
            .filter(|request| request.args.iter().any(|arg| arg == "vlieProjectModel"))
            .map(|request| request.program.as_path())
            .collect();
        if retry {
            assert_eq!(model_programs, [wrapper.as_path(), newest.as_path()]);
        } else {
            assert_eq!(model_programs, [wrapper.as_path()]);
        }
    }
}

#[test]
fn explicit_gradle_caches_are_independent_of_the_home_directory() {
    use vlie_sync_gradle::retry::discover_gradle_installations_in;
    use vlie_test_mocks::MemoryWorkspaceSource;
    let root = std::path::absolute("virtual-gradle-cache").unwrap();
    let mise = root.join("mise");
    let gradle = root.join("gradle");
    let bin = if cfg!(windows) {
        "gradle.bat"
    } else {
        "gradle"
    };
    let mut source = MemoryWorkspaceSource::new(&root);
    let managed = mise.join("installs/gradle/8.14.6/bin").join(bin);
    let wrapper = gradle
        .join("wrapper/dists/gradle-8.8-bin/hash/gradle-8.8/bin")
        .join(bin);
    source.file(&managed, "");
    source.file(&wrapper, "");
    source.file(
        gradle.join("wrapper/dists/gradle-8.8-bin/hash/gradle-8.8-bin.zip.ok"),
        "",
    );
    for (name, path, expected) in [
        ("MISE_DATA_DIR", &mise, &managed),
        ("GRADLE_USER_HOME", &gradle, &wrapper),
    ] {
        let environment = [(name, path.clone())].into_iter().collect();
        let found = discover_gradle_installations_in(&source, &environment);
        assert_eq!(found.len(), 1);
        assert_eq!(&found[0].binary, expected);
    }
    let environment = [("MISE_DATA_DIR", mise), ("GRADLE_USER_HOME", gradle)]
        .into_iter()
        .collect();
    let found = discover_gradle_installations_in(&source, &environment);
    assert_eq!(
        found.iter().map(|g| &g.binary).collect::<Vec<_>>(),
        [&wrapper, &managed]
    );
}
