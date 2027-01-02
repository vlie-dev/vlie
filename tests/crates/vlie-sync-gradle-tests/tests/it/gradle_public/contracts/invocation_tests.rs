// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Gradle invocation tests.

#[cfg(unix)]
use std::path::PathBuf;

use super::test_support::{empty_project_config, fake_gradle_build, module};
use super::*;
use vlie_test_support::lacks;

/// Two syncs get two init scripts, and each is gone once dropped.
#[test]
fn each_sync_writes_its_own_init_script() {
    let a = bundled_gradle_init_script().unwrap();
    let b = bundled_gradle_init_script().unwrap();
    assert_ne!(a.path(), b.path());
    assert!(a.path().is_file() && b.path().is_file());
    let dir = a.path().parent().unwrap().to_path_buf();
    drop(a);
    assert!(!dir.exists());
    assert!(b.path().is_file());
}

fn empty_model_runner(launcher: &Path) -> vlie_test_mocks::MockProcessRunner {
    let runner = vlie_test_mocks::MockProcessRunner::new();
    let model = serde_json::to_vec(&empty_project_config()).unwrap();
    runner.script_with(launcher, move |request| {
        if request.args.iter().any(|arg| arg == "vlieProjectModel") {
            let path = request
                .current_dir
                .as_ref()
                .unwrap()
                .join(".vlie/sync-output.json");
            std::fs::create_dir_all(path.parent().unwrap())?;
            std::fs::write(path, &model)?;
        }
        Ok(vlie_core::ProcessOutput {
            success: true,
            code: Some(0),
            stdout: Vec::new(),
            stderr: Vec::new(),
        })
    });
    runner
}

/// BUG-0996: Gradle has no configuration cache before 6.6, and Gradle
/// 6.0.1 fails the model task on the option that turns it off.
#[cfg(unix)]
#[test]
fn a_gradle_before_6_6_is_not_told_to_skip_the_configuration_cache() {
    for (release, skips) in [("6.0.1", false), ("6.6", true), ("8.6", true)] {
        let tmp = fake_gradle_build(release);
        let root = tmp.path().canonicalize().unwrap();
        let jvms = Jvms {
            default: String::new(),
            installed: Vec::new(),
        };
        let launcher = root.join("gradlew");
        let runner = empty_model_runner(&launcher);
        let options = SyncOptions::new(root.clone())
            .with_environment(std::iter::empty::<(&str, &str)>().collect());
        extract_with_runners(
            &root,
            &options,
            &jvms,
            &launcher,
            ExtractionScope::Root,
            &runner,
            &runner,
        )
        .unwrap();
        let calls = runner.recorded_requests();
        assert_eq!(
            calls
                .iter()
                .filter(|request| request.args.iter().any(|arg| arg == "vlieProjectModel"))
                .count(),
            1
        );
        assert_eq!(
            calls.iter().any(|request| request
                .args
                .iter()
                .any(|arg| arg == "--no-configuration-cache")),
            skips,
            "Gradle {release}: {calls:?}"
        );
    }
}

/// Installed Gradle releases have the same configuration cache limit
/// on the main model and on the buildSrc model.
#[cfg(unix)]
#[test]
fn installed_gradle_before_6_6_does_not_skip_configuration_cache_in_buildsrc() {
    for linked in [false, true] {
        let tmp = fake_gradle_build("6.0.1");
        let root = tmp.path().canonicalize().unwrap();
        let bin = root.join("gradle-6.0.1/bin");
        std::fs::create_dir_all(&bin).unwrap();
        let gradle = bin.join("gradle");
        std::fs::rename(root.join("gradlew"), &gradle).unwrap();
        let launcher = if linked {
            let link = root.join("launchers/gradle");
            std::fs::create_dir(link.parent().unwrap()).unwrap();
            std::os::unix::fs::symlink(&gradle, &link).unwrap();
            link
        } else {
            gradle
        };
        std::fs::create_dir(root.join("buildSrc")).unwrap();
        std::fs::write(root.join("buildSrc/build.gradle"), "").unwrap();
        let options = SyncOptions::new(root.clone())
            .with_trust_policy(vlie_project_model::TrustPolicy::ClientTrusted);
        let jvms = Jvms {
            default: String::new(),
            installed: Vec::new(),
        };
        let runner = empty_model_runner(&launcher);
        let options = options.with_environment(std::iter::empty::<(&str, &str)>().collect());
        extract_with_runners(
            &root,
            &options,
            &jvms,
            &launcher,
            ExtractionScope::Root,
            &runner,
            &runner,
        )
        .unwrap();
        let calls = runner.recorded_requests();
        let model_dirs: Vec<_> = calls
            .iter()
            .filter(|request| request.args.iter().any(|arg| arg == "vlieProjectModel"))
            .map(|request| request.current_dir.as_deref().unwrap())
            .collect();
        let buildsrc = root.join("buildSrc");
        assert_eq!(model_dirs, [root.as_path(), buildsrc.as_path()]);
        assert!(
            calls.iter().all(|request| !request
                .args
                .iter()
                .any(|arg| arg == "--no-configuration-cache")),
            "{calls:?}"
        );
    }
}

/// Every model run uses short-lived Gradle and Kotlin JVMs.
#[test]
fn a_model_run_leaves_no_daemon_behind() {
    for release in [
        None,
        Some(GradleRelease::new(6, 0)),
        Some(GradleRelease::new(9, 1)),
    ] {
        let options = model_task_options(release);
        for wanted in [
            "--no-daemon",
            "-Pkotlin.compiler.execution.strategy=in-process",
        ] {
            assert!(
                options.iter().any(|o| o.as_os_str() == wanted),
                "{release:?} runs with {options:?}, without {wanted}"
            );
        }
    }
}

/// The retry must select the included directory even when settings
/// rename it. A build treating Gradle deprecations as errors must
/// complete both tasks without writing the outer model.
#[test]
fn a_renamed_included_build_runs_its_generators_and_model_without_warnings() {
    let Ok(gradle) = which::which("gradle") else {
        lacks("gradle on PATH", false);
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let tools = root.join("tools");
    std::fs::create_dir_all(tools.join("sub")).unwrap();
    std::fs::write(
        root.join("settings.gradle"),
        "rootProject.name = 'outer'\nincludeBuild('tools') { name = 'renamed' }",
    )
    .unwrap();
    std::fs::write(tools.join("settings.gradle"), "include 'sub'").unwrap();
    std::fs::write(
        tools.join("build.gradle"),
        r#"allprojects {
            apply plugin: 'java'
            def marker = file('generated.txt')
            tasks.named('vlieGenerate') { doLast { marker.text = 'generated' } }
        }
        project(':sub') {
            configurations.create('testArtifacts') {
                canBeConsumed = true
                canBeResolved = false
            }
            def fixtures = tasks.register('packageFixtures', Jar) {
                archiveFileName = 'fixtures.jar'
                from sourceSets.test.output
            }
            artifacts { testArtifacts fixtures }
        }
        dependencies {
            implementation project(':sub')
            testImplementation project(path: ':sub', configuration: 'testArtifacts')
        }"#,
    )
    .unwrap();
    let script = bundled_gradle_init_script().unwrap();
    let mut cmd = Command::new(gradle);
    configure_test_gradle_command(&mut cmd, &root);
    let output = cmd
        .current_dir(&root)
        .args(script.model_args(None))
        .args(["vlieGenerate", "--offline", "--warning-mode=fail", "--warn"])
        .arg(format!("-Dvlie.includedBuild={}", tools.display()))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(tools.join("generated.txt").is_file());
    assert!(tools.join("sub/generated.txt").is_file());
    assert!(!root.join(".vlie/sync-output.json").exists());
    let model: ProjectConfig =
        serde_json::from_slice(&std::fs::read(tools.join(".vlie/sync-output.json")).unwrap())
            .unwrap();
    assert_eq!(model.modules.len(), 2);
    // Inspecting a nonconventional outgoing archive also exercises
    // matching its declared writers against the source sets.
    assert!(
        model
            .modules
            .iter()
            .any(|module| module.module_deps.iter().any(|edge| {
                edge.id == ":sub"
                    && edge.scope == "test"
                    && edge.compilation.as_deref() == Some("test")
            })),
        "{:?}",
        model.modules
    );
}

/// An included build can have no standalone verification metadata for
/// plugins that the enclosing build already verifies.
#[cfg(unix)]
#[test]
fn verification_retry_uses_the_enclosing_build_for_both_tasks() {
    for (release, interrupted, retry, unplannable) in [
        ("6.1", false, false, false),
        ("6.2", false, true, false),
        ("6.2", true, true, false),
        ("latest", false, true, false),
        ("latest", false, true, true),
    ] {
        let tmp = fake_gradle_build(release);
        let root = tmp.path().canonicalize().unwrap();
        let nested = root.join("tools");
        std::fs::create_dir(&nested).unwrap();
        // A truncated model from an interrupted sync must not count
        // as output from the standalone run and prevent the retry.
        if interrupted {
            std::fs::create_dir(nested.join(".vlie")).unwrap();
            std::fs::write(nested.join(".vlie/sync-output.json"), "{").unwrap();
        }
        std::fs::write(root.join("gradle/verification-metadata.xml"), "").unwrap();
        use vlie_core::ProcessOutput;
        use vlie_test_mocks::MockProcessRunner;

        let model = serde_json::to_vec(&empty_project_config()).unwrap();
        let launcher = root.join("gradlew");
        let runner = MockProcessRunner::new();
        let nested_root = nested.clone();
        runner.script_with(&launcher, move |request| {
            let mut success = true;
            let stderr = if request.current_dir.as_deref() == Some(nested_root.as_path()) {
                success = false;
                "Dependency verification failed for configuration ':classpath'\n"
            } else if request.args.iter().any(|arg| arg == "vlieProjectModel") {
                success = false;
                if unplannable && !request.args.windows(2).any(|args| args[0] == "--exclude-task" && args[1] == ":producer:prepareMetadata") {
                    "Could not determine the dependencies of task ':producer:prepareMetadata'.\n> missing input\n"
                } else {
                    let path = nested_root.join(".vlie/sync-output.json");
                    std::fs::create_dir_all(path.parent().unwrap())?;
                    std::fs::write(path, &model)?;
                    ""
                }
            } else { "" };
            Ok(ProcessOutput { success, code: Some(i32::from(!success)), stdout: Vec::new(), stderr: stderr.as_bytes().to_vec() })
        });
        let jvms = Jvms {
            default: String::new(),
            installed: Vec::new(),
        };
        let options = SyncOptions::new(root.clone())
            .offline()
            .with_trust_policy(vlie_project_model::TrustPolicy::ClientTrusted)
            .with_environment(std::iter::empty::<(&str, &str)>().collect());
        let result = vlie_test_mocks::sync_backend::publish_extraction(&nested, &options, || {
            vlie_sync_gradle::extract_on_with_process(
                &nested,
                &options,
                &jvms,
                ExtractionScope::Root,
                &runner,
                &runner,
            )
        });
        let calls = runner.recorded_requests();
        assert_eq!(
            result.is_ok(),
            retry,
            "Gradle {release}, interrupted={interrupted}: {result:?}, {calls:?}"
        );
        assert_eq!(
            calls.len(),
            if unplannable {
                5
            } else if retry {
                4
            } else {
                2
            },
            "{calls:?}"
        );
        assert!(
            calls
                .iter()
                .all(|c| c.args.iter().any(|arg| arg == "--offline")
                    && c.args.iter().any(|arg| arg == "--no-daemon"))
        );
        assert!(calls.iter().all(|request| {
            !request
                .args
                .iter()
                .any(|arg| arg.to_string_lossy().contains("--dependency-verification"))
        }));
        assert!(
            calls[..2]
                .iter()
                .all(|request| request.current_dir.as_deref() == Some(nested.as_path()))
        );
        if retry {
            assert!(
                calls[2..]
                    .iter()
                    .all(|request| request.current_dir.as_deref() == Some(root.as_path()))
            );
            let target = format!("-Dvlie.includedBuild={}", nested.display());
            assert!(
                calls[2..]
                    .iter()
                    .all(|c| c.args.iter().any(|arg| arg == target.as_str()))
            );
            assert!(
                calls[2].args.iter().any(|arg| arg == "vlieGenerate")
                    && calls[2].args.iter().any(|arg| arg == "--continue")
            );
            assert!(calls[3].args.iter().any(|arg| arg == "vlieProjectModel"));
            assert!(nested.join(".vlie/project.json").is_file());
            assert!(!root.join(".vlie/project.json").exists());
            if unplannable {
                assert!(
                    calls[4]
                        .args
                        .windows(2)
                        .any(|args| args[0] == "--exclude-task"
                            && args[1] == ":producer:prepareMetadata")
                );
                let config = result.unwrap();
                assert!(config.failed_builds.iter().any(|failure| {
                    failure.error.contains(":producer:prepareMetadata")
                        && failure.error.contains("missing input")
                }));
            }
        }
    }
}

/// A rejected plugin can be buried under startup warnings. Keep the
/// failure in the nested build report and clean up even on that path.
#[cfg(unix)]
#[test]
fn nested_verification_failure_preserves_the_outer_model_and_stops_gradle() {
    let tmp = fake_gradle_build("8.14");
    let root = tmp.path().canonicalize().unwrap();
    let nested = root.join("tools");
    std::fs::create_dir(&nested).unwrap();
    std::fs::write(nested.join("settings.gradle"), "").unwrap();
    use vlie_core::ProcessOutput;
    use vlie_test_mocks::{MockProcessRunner, sync_backend::MockSyncBackend};

    let launcher = root.join("gradlew");
    let runner = MockProcessRunner::new();
    runner.script_with(&launcher, |request| {
        let registry = request
            .args
            .iter()
            .find_map(|arg| {
                arg.to_str()?
                    .strip_prefix("-Dorg.gradle.daemon.registry.base=")
            })
            .unwrap();
        std::fs::create_dir_all(registry)?;
        let stderr = format!(
            "{}Dependency verification failed for configuration ':classpath'\nBUILD FAILED\n",
            "warning\n".repeat(20)
        );
        Ok(ProcessOutput {
            success: false,
            code: Some(1),
            stdout: Vec::new(),
            stderr: stderr.into_bytes(),
        })
    });
    let jvms = Jvms {
        default: String::new(),
        installed: Vec::new(),
    };
    let backend = MockSyncBackend::new(
        |request: &vlie_test_mocks::sync_backend::ExtractionRequest, options: &SyncOptions| {
            assert_eq!(request.tool, vlie_project_model::BuildSystem::Gradle);
            vlie_sync_gradle::extract_on_with_process(
                &request.root,
                options,
                &jvms,
                request.scope,
                &runner,
                &runner,
            )
        },
    );
    let mut outer = empty_project_config();
    outer.modules.push(module(":app", "app"));
    outer.included_builds.push("tools".into());
    let mut options = SyncOptions::new(root.clone())
        .with_trust_policy(vlie_project_model::TrustPolicy::ClientTrusted)
        .with_environment(std::iter::empty::<(&str, &str)>().collect());
    options
        .settings
        .gradle
        .properties
        .insert("feature".into(), "enabled".into());
    options
        .settings
        .gradle
        .init_scripts
        .push("setup.gradle".into());
    let mut flight = vlie_sync_core::InFlight::starting();
    vlie_sync_core::nested::merge_nested_builds(&root, &mut outer, &options, &mut flight, &backend)
        .unwrap();
    assert_eq!(outer.modules[0].id, ":app");
    assert_eq!(outer.failed_builds.len(), 1);
    assert_eq!(outer.failed_builds[0].path, "tools");
    assert!(
        outer.failed_builds[0]
            .error
            .contains("Dependency verification failed")
    );
    let calls = runner.recorded_requests();
    let registry = calls[0]
        .args
        .iter()
        .find(|arg| {
            arg.to_string_lossy()
                .starts_with("-Dorg.gradle.daemon.registry.base=")
        })
        .unwrap();
    assert!(calls.iter().all(|request| request.args.contains(registry)));
    let cleanup = &calls.last().unwrap().args;
    assert!(
        cleanup
            .windows(2)
            .any(|args| args[0] == "--stop" && args[1] == "--quiet")
    );
    assert!(calls[0].args.iter().any(|arg| arg == "-Pfeature=enabled"));
    assert!(calls[0].args.iter().any(|arg| arg == "--init-script"));
    assert!(!cleanup.iter().any(|arg| arg == "-Pfeature=enabled"));
    assert!(!cleanup.iter().any(|arg| arg == "--init-script"));
    assert!(calls.iter().all(|request| {
        request.current_dir.as_deref() == Some(nested.as_path())
            && !request
                .args
                .iter()
                .any(|arg| arg.to_string_lossy().contains("--dependency-verification"))
    }));
}

/// The init script's warnings reach the sync's report once each, and
/// the generators it found with a missing protoc plugin come from its
/// own lines, never from what a failing task printed.
#[test]
fn the_init_scripts_lines_are_read_by_their_prefix() {
    let stderr = "vlie-warning: :a resolves from JCenter\n\
                  FAILURE: CppCompile failed\n\
                  vlie-warning: :a resolves from JCenter\n\
                  vlie-native-codegen: :grpc:generateProto java_plugin\n\
                  vlie-warning: :b resolves from JCenter\n\
                  vlie-generator-warning: source generator :a cannot be created\n\
                  vlie-generator-warning: source generator :a cannot be created\n";
    assert_eq!(
        prefixed_lines(stderr, "vlie-generator-warning: "),
        ["source generator :a cannot be created"]
    );
    let failure = "* What went wrong:\n\
                   Could not determine the dependencies of task ':app:compileJava'.\n\
                   > Could not create task ':app:badGen'.\n";
    assert_eq!(
        generation::unplannable_task(failure),
        Some((":app:compileJava", "Could not create task ':app:badGen'."))
    );
    assert_eq!(
        generation::unplannable_task(
            "Could not determine the dependencies of task ':vlieGenerate'."
        ),
        None
    );
    assert_eq!(generation::unplannable_task(stderr), None);
    for task in ["", "compileJava", ":", ":app::compileJava"] {
        let malformed = format!("Could not determine the dependencies of task '{task}'.");
        assert_eq!(generation::unplannable_task(&malformed), None);
    }
    assert_eq!(
        build_warnings(stderr),
        [":a resolves from JCenter", ":b resolves from JCenter"]
    );
    assert_eq!(
        missing_protoc_plugins(stderr),
        [":grpc:generateProto java_plugin"]
    );
    assert!(missing_protoc_plugins("> Task :x:linkRelease FAILED\nCppCompile").is_empty());
}

#[test]
fn gradle_init_script_extracts_android_agp_subprojects() {
    let script = bundled_gradle_init_script().unwrap();
    let text = std::fs::read_to_string(script.path()).unwrap();
    assert!(
        text.contains("proj.extensions.findByName('android')"),
        "Gradle init script must detect AGP android extension"
    );
    assert!(
        text.contains("androidExt.bootClasspath"),
        "Gradle init script must extract android.bootClasspath (android.jar)"
    );
    assert!(
        text.contains("libraryVariants"),
        "Gradle init script must extract AGP libraryVariants classpaths"
    );
    assert!(
        text.contains("['compileSdk', 'compileSdkVersion']")
            && text.contains("platforms/${platform}/android.jar"),
        "Gradle init script must use the configured Android platform SDK"
    );
    let sdk_dir = text.find("androidExt.sdkDirectory").unwrap();
    let local_props = text.find("'local.properties'").unwrap();
    let android_home = text.find("System.getenv('ANDROID_HOME')").unwrap();
    let android_sdk_root = text.find("System.getenv('ANDROID_SDK_ROOT')").unwrap();
    assert!(
        sdk_dir < local_props && local_props < android_home && android_home < android_sdk_root,
        "Gradle init script must resolve Android SDK location in documented precedence order"
    );
    assert!(
        !text.contains("installed.max(") && !text.contains("platformOrder"),
        "Gradle init script must not substitute a different installed Android API level"
    );
    assert!(
        text.contains("vlieAndroidModel(proj, module, ownerOf, internJar, androidPlatform)")
            && text.contains("c.target_platform == 'android' && androidPlatform != null"),
        "Gradle init script must share the resolved Android platform across Java and Kotlin"
    );
    assert!(
        text.contains(concat!(
            "vlieNoteResolutionFailure(proj.path, name, ",
            "androidPlatform.unavailable, '')"
        )),
        "Gradle init script must report an unavailable SDK for the affected compilation"
    );
}

/// The init script reads protoc plugins once every project is evaluated,
/// after a build's `generateProtoTasks` added them, follows a dependency
/// given as a task provider, reads only the tasks below each dependency
/// and leaves a placeholder for a declared input.
#[test]
fn gradle_init_script_reads_protoc_plugins_after_evaluation() {
    let script = bundled_gradle_init_script().unwrap();
    let text = std::fs::read_to_string(script.path()).unwrap();
    let evaluated = text.find("gradle.projectsEvaluated {").unwrap();
    let detected = text.find("vlieMissingProtocPlugins(p, t)").unwrap();
    assert!(evaluated < detected, "detection must run after evaluation");
    assert!(
        !text.contains("p.tasks.each"),
        "no task of the build is realized wholesale"
    );
    assert!(text.contains("dep instanceof org.gradle.api.provider.Provider"));
    assert!(text.contains("taskDependencies.getDependencies(next)"));
    assert!(text.contains("file.createNewFile()"));
    assert!(text.contains("file.length() == 0"));
}

/// Every module the init script writes carries the group and artifact
/// it publishes under, so a nested Maven build's dependency can name it.
#[test]
fn gradle_init_script_writes_module_coordinates() {
    let script = bundled_gradle_init_script().unwrap();
    let text = std::fs::read_to_string(script.path()).unwrap();
    assert!(text.contains("coordinates: coordinatesOf(proj)"));
    for source in ["publishing", "archivesName", "archivesBaseName", "p.group"] {
        assert!(
            text.contains(source),
            "the init script must read a module's coordinates from {source}"
        );
    }
}

/// User-supplied project properties can carry credentials, so verbose
/// invocation messages must omit their values.
#[cfg(unix)]
#[test]
fn verbose_gradle_invocation_omits_project_property_values() {
    let tmp = fake_gradle_build("8.6");
    let root = tmp.path().canonicalize().unwrap();
    let messages = std::sync::Arc::new(parking_lot::Mutex::new(Vec::new()));
    let sink = messages.clone();
    let mut options = SyncOptions::new(root.clone())
        .verbose_if(true)
        .with_progress(move |line| {
            sink.lock().push(line.to_owned());
        });
    let property = "fixture-only-property-value";
    options
        .settings
        .gradle
        .properties
        .insert("repositoryToken".into(), property.into());
    sync_gradle_on(
        &root,
        &options,
        &Jvms {
            default: String::new(),
            installed: Vec::new(),
        },
    )
    .unwrap();
    let log = std::fs::read_to_string(root.join("args.log")).unwrap();
    assert!(log.contains(property));
    assert!(
        messages
            .lock()
            .iter()
            .any(|line| line.contains("Invoking Gradle"))
    );
    assert!(!messages.lock().iter().any(|line| line.contains(property)));
}

/// The verbose log names the build properties of `.vlie.toml` and hides
/// their values, which may be secrets, and shows every other argument.
#[cfg(unix)]
#[test]
fn the_verbose_log_hides_the_values_of_build_properties() {
    let tmp = tempfile::tempdir().unwrap();
    let gradle = tmp.path().join("gradle");
    vlie_test_support::write_executable(
        &gradle,
        "#!/bin/sh\nprintf '%s\\n' \"$*\" > args.log\necho \"$@\"\n",
    )
    .unwrap();
    let lines = std::sync::Arc::new(parking_lot::Mutex::new(Vec::new()));
    let sink = std::sync::Arc::clone(&lines);
    let mut options = SyncOptions::new(tmp.path().to_path_buf())
        .verbose_if(true)
        .with_progress(move |line| sink.lock().push(line.to_owned()));
    let properties = &mut options.settings.gradle.properties;
    properties.insert("repoPassword".into(), "hunter2=x".into());
    properties.insert("ordinary".into(), "fixture-value".into());
    let args = [PathBuf::from("vlieProjectModel"), "-Pown=shown".into()];
    let options = isolated_options(tmp.path(), &options);
    let runner = vlie_sync_core::tool::TimedProcessRunner::new(&options);
    let output = invoke_gradle(&gradle, &args, tmp.path(), "", &options, &runner).unwrap();
    let given = std::fs::read_to_string(tmp.path().join("args.log")).unwrap();
    assert!(given.contains("-PrepoPassword=hunter2=x"), "{given}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("-PrepoPassword=***"), "{stdout}");
    assert!(!stdout.contains("hunter2"), "{stdout}");
    let logged = lines.lock().join("\n");
    let invocation = logged
        .lines()
        .find(|line| line.contains("Invoking Gradle"))
        .unwrap();
    assert!(invocation.contains("-PrepoPassword=***"), "{invocation}");
    assert!(given.contains("-Pordinary=fixture-value"), "{given}");
    assert!(invocation.contains("-Pordinary=***"), "{invocation}");
    assert!(!invocation.contains("fixture-value"), "{invocation}");
    assert!(invocation.contains("-Pown=shown"), "{invocation}");
    assert!(!logged.contains("hunter2"), "{logged}");
}

#[test]
fn unplannable_sync_tasks_cannot_be_excluded() {
    for task in [
        ":vlieGenerate",
        ":app:vlieGenerate",
        ":vlieProjectModel",
        ":app:vlieProjectModel",
        ":vliePrepareClasspath",
        ":app:vliePrepareClasspath",
    ] {
        let report =
            format!("Could not determine the dependencies of task '{task}'.\n> unavailable");
        assert_eq!(generation::unplannable_task(&report), None, "{task}");
    }
    let report =
        "Could not determine the dependencies of task ':app:generateSources'.\n> unavailable";
    assert_eq!(
        generation::unplannable_task(report),
        Some((":app:generateSources", "unavailable"))
    );
}

#[test]
fn gradle_model_options_use_configuration_cache_boundary() {
    let common = [
        "--no-parallel",
        "-Dorg.gradle.warning.mode=summary",
        "-Dorg.gradle.isolated-projects=false",
        "--no-daemon",
        "--console=plain",
        "-Pkotlin.compiler.execution.strategy=in-process",
    ];
    for (release, cache) in [
        (Some(GradleRelease::new(6, 5)), false),
        (Some(GradleRelease::new(6, 6)), true),
        (Some(GradleRelease::new(9, 0)), true),
        (None, true),
    ] {
        let mut expected = common.map(std::path::PathBuf::from).to_vec();
        if cache {
            expected.push("--no-configuration-cache".into());
        }
        assert_eq!(model_task_options(release), expected);
    }
}

#[test]
fn gradle_process_request_sets_and_clears_explicit_environment() {
    use vlie_core::ProcessOutput;
    use vlie_test_mocks::MockProcessRunner;

    let root = Path::new("workspace");
    let gradle = Path::new("gradle");
    let runner = MockProcessRunner::new();
    runner.script_ok(
        gradle,
        ProcessOutput {
            success: true,
            code: Some(0),
            stdout: Vec::new(),
            stderr: Vec::new(),
        },
    );
    let mut options = SyncOptions::new(root.to_path_buf());
    options
        .settings
        .gradle
        .properties
        .insert("mode".into(), "example".into());
    options
        .settings
        .gradle
        .init_scripts
        .push("gradle/setup.gradle".into());
    for java_home in ["", "/jdk"] {
        invoke_gradle(
            gradle,
            &["vlieProjectModel".into()],
            root,
            java_home,
            &options,
            &runner,
        )
        .unwrap();
    }
    let requests = runner.recorded_requests();
    assert_eq!(requests.len(), 2);
    for (request, home) in requests
        .iter()
        .zip([None, Some(std::ffi::OsString::from("/jdk"))])
    {
        assert_eq!(request.current_dir.as_deref(), Some(root));
        assert!(request.args.contains(&"vlieProjectModel".into()));
        assert!(request.args.contains(&"-Pmode=example".into()));
        assert!(request.args.windows(2).any(|args| {
            args[0] == "--init-script"
                && args[1]
                    == options
                        .init_script_path(Path::new("gradle/setup.gradle"))
                        .as_os_str()
        }));
        match home {
            Some(home) => assert!(request.envs.contains(&("JAVA_HOME".into(), home))),
            None => assert!(request.removed_envs.contains(&"JAVA_HOME".into())),
        }
        assert!(request.removed_envs.contains(&"VLIE_CAPTURE_DIR".into()));
    }
}

#[test]
fn gradle_daemon_cleanup_is_scoped_and_preserves_the_original_result() {
    use vlie_core::ProcessOutput;
    use vlie_test_mocks::MockProcessRunner;

    for cancel in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let gradle = root.join("gradle");
        let mut options = SyncOptions::new(root.to_path_buf());
        options
            .settings
            .gradle
            .properties
            .insert("mode".into(), "example".into());
        let jvms = Jvms {
            default: "/jdk".into(),
            installed: Vec::new(),
        };
        let runner = MockProcessRunner::new();
        let cleanup = MockProcessRunner::new();
        let model = serde_json::to_vec(&empty_project_config()).unwrap();
        runner.script_with(&gradle, move |request| {
            let registry = request
                .args
                .iter()
                .find_map(|arg| {
                    arg.to_str()?
                        .strip_prefix("-Dorg.gradle.daemon.registry.base=")
                })
                .expect("private Gradle registry");
            std::fs::create_dir_all(registry)?;
            if cancel {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::Interrupted,
                    "cancelled",
                ));
            }
            if request.args.iter().any(|arg| arg == "vlieProjectModel") {
                let output = request
                    .current_dir
                    .as_ref()
                    .expect("model working directory")
                    .join(".vlie/sync-output.json");
                std::fs::create_dir_all(output.parent().expect("model output directory"))?;
                std::fs::write(output, &model)?;
            }
            Ok(ProcessOutput {
                success: true,
                code: Some(0),
                stdout: Vec::new(),
                stderr: Vec::new(),
            })
        });
        cleanup.script_ok(
            &gradle,
            ProcessOutput {
                success: false,
                code: Some(2),
                stdout: Vec::new(),
                stderr: b"cleanup failed".to_vec(),
            },
        );
        let result = vlie_sync_gradle::extract_with_runners(
            root,
            &options,
            &jvms,
            &gradle,
            ExtractionScope::Root,
            &runner,
            &cleanup,
        );
        if cancel {
            assert!(matches!(result, Err(SyncError::Cancelled)));
        } else {
            assert!(result.unwrap().config.failed_builds.is_empty());
        }
        let main = runner.recorded_requests();
        let stop = cleanup.recorded_requests();
        assert_eq!(stop.len(), 1);
        let registry = main[0]
            .args
            .iter()
            .find(|arg| {
                arg.to_string_lossy()
                    .starts_with("-Dorg.gradle.daemon.registry.base=")
            })
            .unwrap();
        assert!(stop[0].args.contains(registry));
        assert!(stop[0].args.contains(&"--stop".into()));
        assert!(!stop[0].args.contains(&"-Pmode=example".into()));
        assert_eq!(stop[0].current_dir.as_deref(), Some(root));
        assert!(
            stop[0]
                .envs
                .contains(&("JAVA_HOME".into(), "/jdk".into()))
        );
    }
}

#[test]
fn wrapper_release_obeys_java_properties_syntax_and_last_value() {
    use vlie_core::ProcessOutput;
    use vlie_test_mocks::MockProcessRunner;

    for properties in [
        "distributionUrl = https\\://services.gradle.org/distributions/gradle-6.0.1-bin.zip\n",
        "distributionUrl: https\\://services.gradle.org/distributions/gradle-6.0.1-bin.zip\n",
        "distributionUrl=https\\://services.gradle.org/distributions/gradle-8.6-bin.zip\ndistributionUrl=https\\://services.gradle.org/distributions/gradle-6.0.1-bin.zip\n",
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let gradle = root.join("gradlew");
        let file = root.join("gradle/wrapper/gradle-wrapper.properties");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, properties).unwrap();
        let runner = MockProcessRunner::new();
        let model = serde_json::to_vec(&empty_project_config()).unwrap();
        runner.script_with(&gradle, move |request| {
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
        extract_with_runners(
            root,
            &SyncOptions::new(root.to_path_buf()),
            &Jvms {
                default: String::new(),
                installed: Vec::new(),
            },
            &gradle,
            ExtractionScope::Root,
            &runner,
            &runner,
        )
        .unwrap();
        let requests = runner.recorded_requests();
        assert!(
            requests
                .iter()
                .any(|request| request.args.iter().any(|arg| arg == "vlieProjectModel"))
        );
        assert!(
            requests.iter().all(|request| !request
                .args
                .iter()
                .any(|arg| arg == "--no-configuration-cache")),
            "{properties}"
        );
    }
}

#[test]
fn failed_included_build_verification_retry_keeps_original_diagnostic() {
    use vlie_core::ProcessOutput;
    use vlie_test_mocks::MockProcessRunner;

    for replan in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let root =
            vlie_project_model::trust::strip_verbatim_prefix(&tmp.path().canonicalize().unwrap());
        let nested = root.join("tools");
        std::fs::create_dir(&nested).unwrap();
        let gradle = root.join("gradlew");
        let properties = root.join("gradle/wrapper/gradle-wrapper.properties");
        std::fs::create_dir_all(properties.parent().unwrap()).unwrap();
        std::fs::write(
            properties,
            "distributionUrl=https\\://services.gradle.org/distributions/gradle-8.14-bin.zip\n",
        )
        .unwrap();
        std::fs::write(root.join("gradle/verification-metadata.xml"), "").unwrap();
        let options = SyncOptions::new(root.clone())
            .with_trust_policy(vlie_project_model::TrustPolicy::ClientTrusted);
        let runner = MockProcessRunner::new();
        runner.script_with(&gradle, move |request| {
            let model = request.args.iter().any(|arg| arg == "vlieProjectModel");
            let retry = request.args.iter().any(|arg| arg.to_string_lossy().starts_with("-Dvlie.includedBuild="));
            let stderr = if !model { String::new() } else if retry {
                if replan && !request.args.iter().any(|arg| arg == ":producer:prepareMetadata") {
                    "Could not determine the dependencies of task ':producer:prepareMetadata'.\n> missing input\n".to_owned()
                } else {
                    "* What went wrong:\nretry configuration failed\n".to_owned()
                }
            } else { format!("{}Dependency verification failed for configuration ':classpath'\n", "warning\n".repeat(25)) };
            Ok(ProcessOutput { success: !model, code: Some(i32::from(model)), stdout: Vec::new(), stderr: stderr.into_bytes() })
        });
        let result = extract_with_runners(
            &nested,
            &options,
            &Jvms {
                default: String::new(),
                installed: Vec::new(),
            },
            &gradle,
            ExtractionScope::Root,
            &runner,
            &runner,
        );
        assert!(
            matches!(result, Err(SyncError::GradleFailed(message)) if message.contains("Dependency verification failed for configuration ':classpath'"))
        );
        let requests = runner.recorded_requests();
        let model_dirs: Vec<_> = requests
            .iter()
            .filter(|request| request.args.iter().any(|arg| arg == "vlieProjectModel"))
            .map(|request| request.current_dir.as_deref().unwrap())
            .collect();
        if replan {
            assert_eq!(
                model_dirs,
                [nested.as_path(), root.as_path(), root.as_path()]
            );
            assert!(
                requests
                    .last()
                    .unwrap()
                    .args
                    .windows(2)
                    .any(|args| args[0] == "--exclude-task"
                        && args[1] == ":producer:prepareMetadata")
            );
        } else {
            assert_eq!(model_dirs, [nested.as_path(), root.as_path()]);
        }
    }
}

#[test]
fn concurrent_gradle_init_scripts_have_independent_lifetimes() {
    use std::collections::BTreeSet;
    use std::sync::Barrier;

    let count = 12;
    let start = Barrier::new(count);
    let scripts = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..count)
            .map(|_| {
                scope.spawn(|| {
                    start.wait();
                    bundled_gradle_init_script().unwrap()
                })
            })
            .collect();
        workers
            .into_iter()
            .map(|worker| worker.join().unwrap())
            .collect::<Vec<_>>()
    });
    let paths: BTreeSet<_> = scripts.iter().map(|script| script.path()).collect();
    assert_eq!(paths.len(), count);
    let script_text = std::fs::read(scripts[0].path()).unwrap();
    for path in &paths {
        assert_eq!(std::fs::read(path).unwrap(), script_text);
    }
    let dirs: Vec<_> = scripts
        .iter()
        .map(|script| script.path().parent().unwrap().to_path_buf())
        .collect();
    drop(paths);
    let mut scripts = scripts;
    let retained = scripts.split_off(count / 2);
    std::thread::scope(|scope| {
        for script in scripts {
            scope.spawn(move || drop(script));
        }
    });
    assert!(dirs[..count / 2].iter().all(|dir| !dir.exists()));
    for script in &retained {
        assert_eq!(std::fs::read(script.path()).unwrap(), script_text);
    }
    drop(retained);
    assert!(dirs.iter().all(|dir| !dir.exists()));
}
