// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Gradle invocation tests.

#[cfg(unix)]
use std::path::PathBuf;

use super::test_support::{empty_project_config, fake_gradle_build, module};
use super::*;
use vlie_fixtures::testing::lacks;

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
        sync_gradle_on(&root, &SyncOptions::new(root.clone()), &jvms).unwrap();
        let log = std::fs::read_to_string(root.join("args.log")).unwrap();
        assert_eq!(
            log.lines()
                .filter(|line| line.contains("vlieProjectModel"))
                .count(),
            1
        );
        assert_eq!(
            log.contains("--no-configuration-cache"),
            skips,
            "Gradle {release} ran with: {log}"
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
        extract_on_binary(&root, &options, &jvms, &launcher, ExtractionScope::Root).unwrap();
        let log = std::fs::read_to_string(launcher.parent().unwrap().join("args.log")).unwrap();
        assert_eq!(
            log.lines()
                .filter(|line| line.contains("vlieProjectModel"))
                .count(),
            2
        );
        assert!(!log.contains("--no-configuration-cache"), "{log}");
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
        let model = serde_json::to_string(&empty_project_config()).unwrap();
        let preparation = if unplannable {
            r#"case "$*" in
*'--exclude-task :producer:prepareMetadata'*) ;;
*) printf '%s\n' \
    "Could not determine the dependencies of task ':producer:prepareMetadata'." \
    "> missing input" >&2; exit 1 ;;
esac"#
        } else {
            ""
        };
        vlie_test_support::write_executable(
            root.join("gradlew"),
            format!(
                r#"#!/bin/sh
echo "$PWD $*" >> "$(dirname "$0")/args.log"
case "$PWD" in
*/tools)
    echo "Dependency verification failed for configuration ':classpath'" >&2
    exit 1 ;;
esac
case "$*" in
*vlieProjectModel*)
    {preparation}
    mkdir -p tools/.vlie && printf '%s' '{model}' > tools/.vlie/sync-output.json
    exit 1 ;;
esac
"#
            ),
        )
        .unwrap();
        let jvms = Jvms {
            default: String::new(),
            installed: Vec::new(),
        };
        let options = SyncOptions::new(root.clone()).offline();
        let result = sync_gradle_on(&nested, &options, &jvms);
        let log = std::fs::read_to_string(root.join("args.log")).unwrap();
        assert_eq!(
            result.is_ok(),
            retry,
            "Gradle {release}, interrupted={interrupted}: {result:?}, {log}"
        );
        let calls: Vec<_> = log.lines().collect();
        assert_eq!(
            calls.len(),
            if unplannable {
                5
            } else if retry {
                4
            } else {
                2
            },
            "{log}"
        );
        assert!(
            calls
                .iter()
                .all(|c| c.contains("--offline") && c.contains("--no-daemon"))
        );
        assert!(!log.contains("--dependency-verification"), "{log}");
        if retry {
            let target = format!("-Dvlie.includedBuild={}", nested.display());
            assert!(calls[2..].iter().all(|c| c.contains(&target)));
            assert!(calls[2].contains("vlieGenerate") && calls[2].contains("--continue"));
            assert!(calls[3].contains("vlieProjectModel"));
            assert!(nested.join(".vlie/project.json").is_file());
            assert!(!root.join(".vlie/project.json").exists());
            if unplannable {
                assert!(calls[4].contains("--exclude-task :producer:prepareMetadata"));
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
    vlie_test_support::write_executable(
        root.join("gradlew"),
        r#"#!/bin/sh
echo "$*" >> args.log
for arg in "$@"; do
    case "$arg" in -Dorg.gradle.daemon.registry.base=*) mkdir -p "${arg#*=}" ;; esac
done
for i in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20; do echo warning >&2; done
echo "Dependency verification failed for configuration ':classpath'" >&2
echo 'BUILD FAILED' >&2
exit 1
"#,
    )
    .unwrap();
    let mut outer = empty_project_config();
    outer.modules.push(module(":app", "app"));
    outer.included_builds.push("tools".into());
    let mut options = SyncOptions::new(root.clone())
        .with_trust_policy(vlie_project_model::TrustPolicy::ClientTrusted);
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
    vlie_sync_core::nested::merge_nested_builds(
        &root,
        &mut outer,
        &options,
        &mut flight,
        &crate::GradleOnlyBackend,
    )
    .unwrap();
    assert_eq!(outer.modules[0].id, ":app");
    assert_eq!(outer.failed_builds.len(), 1);
    assert_eq!(outer.failed_builds[0].path, "tools");
    assert!(
        outer.failed_builds[0]
            .error
            .contains("Dependency verification failed")
    );
    let log = std::fs::read_to_string(nested.join("args.log")).unwrap();
    let registry = log
        .split_whitespace()
        .find(|arg| arg.starts_with("-Dorg.gradle.daemon.registry.base="))
        .unwrap();
    assert!(log.lines().all(|line| line.contains(registry)));
    let cleanup: Vec<_> = log.lines().last().unwrap().split_whitespace().collect();
    assert!(cleanup.windows(2).any(|args| args == ["--stop", "--quiet"]));
    assert!(log.lines().next().unwrap().contains("-Pfeature=enabled"));
    assert!(log.lines().next().unwrap().contains("--init-script"));
    assert!(!cleanup.contains(&"-Pfeature=enabled"));
    assert!(!cleanup.contains(&"--init-script"));
    assert!(!log.contains("--dependency-verification"), "{log}");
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
    let output = invoke_gradle(&gradle, &args, tmp.path(), "", &options).unwrap();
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

/// Two Gradle tests seeded from the same prepared read-only store each
/// run in their own writable home, cannot see each other's state or the
/// user's home, and leave the read-only store untouched.
#[test]
fn two_gradle_tests_do_not_see_each_others_state() {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return;
    }
    let tmp = tempfile::TempDir::new().unwrap();
    let base = tmp.path().canonicalize().unwrap();

    let store = base.join("ro-store");
    std::fs::create_dir_all(&store).unwrap();
    let marker = store.join("seed-marker.txt");
    std::fs::write(&marker, "from-store").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut file_perms = std::fs::metadata(&marker).unwrap().permissions();
        file_perms.set_mode(0o444);
        std::fs::set_permissions(&marker, file_perms).unwrap();
        let mut dir_perms = std::fs::metadata(&store).unwrap().permissions();
        dir_perms.set_mode(0o555);
        std::fs::set_permissions(&store, dir_perms).unwrap();
    }

    let user_home = base.join("user-gradle-home");
    std::fs::create_dir_all(&user_home).unwrap();
    std::fs::write(user_home.join("user-secret.txt"), "host-state").unwrap();

    let write_project = |dir: &Path, settings: &str| {
        std::fs::create_dir_all(dir.join("src/main/java/p")).unwrap();
        std::fs::write(dir.join("settings.gradle"), settings).unwrap();
        std::fs::write(dir.join("build.gradle"), "plugins { id 'java' }\n").unwrap();
        std::fs::write(
            dir.join("src/main/java/p/A.java"),
            "package p; class A {}\n",
        )
        .unwrap();
    };

    let root_a = base.join("project-a");
    let root_b = base.join("project-b");
    write_project(
        &root_a,
        "rootProject.name = 'project-a'\n\
         assert gradle.gradleUserHomeDir.canonicalFile == new File(settingsDir.canonicalFile, '.gradle-home')\n\
         assert System.getenv('GRADLE_RO_DEP_CACHE') == null\n\
         assert new File(gradle.gradleUserHomeDir, 'seed-marker.txt').text == 'from-store'\n\
         assert !new File(gradle.gradleUserHomeDir, 'user-secret.txt').exists()\n\
         new File(gradle.gradleUserHomeDir, 'state-from-a.txt').text = 'only-in-a'\n",
    );
    write_project(
        &root_b,
        "rootProject.name = 'project-b'\n\
         assert gradle.gradleUserHomeDir.canonicalFile == new File(settingsDir.canonicalFile, '.gradle-home')\n\
         assert System.getenv('GRADLE_RO_DEP_CACHE') == null\n\
         assert new File(gradle.gradleUserHomeDir, 'seed-marker.txt').text == 'from-store'\n\
         assert !new File(gradle.gradleUserHomeDir, 'state-from-a.txt').exists()\n\
         assert !new File(gradle.gradleUserHomeDir, 'user-secret.txt').exists()\n\
         new File(gradle.gradleUserHomeDir, 'state-from-b.txt').text = 'only-in-b'\n",
    );

    // Seed both test homes from the same read-only store.
    vlie_test_support::seed_gradle_user_home_from(&store, &root_a.join(".gradle-home")).unwrap();
    vlie_test_support::seed_gradle_user_home_from(&store, &root_b.join(".gradle-home")).unwrap();

    let make_env = || -> vlie_sync_core::SyncEnvironment {
        std::env::vars_os()
            .chain([
                (
                    std::ffi::OsString::from("GRADLE_USER_HOME"),
                    user_home.as_os_str().to_os_string(),
                ),
                (
                    std::ffi::OsString::from("GRADLE_RO_DEP_CACHE"),
                    user_home.as_os_str().to_os_string(),
                ),
            ])
            .collect()
    };

    let mut options_a = SyncOptions::new(root_a.clone()).with_environment(make_env());
    options_a.offline = true;
    sync_gradle(&root_a, &options_a).unwrap();

    let mut options_b = SyncOptions::new(root_b.clone()).with_environment(make_env());
    options_b.offline = true;
    sync_gradle(&root_b, &options_b).unwrap();

    assert!(root_a.join(".gradle-home/state-from-a.txt").is_file());
    assert!(!root_a.join(".gradle-home/state-from-b.txt").exists());
    assert!(root_b.join(".gradle-home/state-from-b.txt").is_file());
    assert!(!root_b.join(".gradle-home/state-from-a.txt").exists());
    assert!(!store.join("state-from-a.txt").exists());
    assert!(!store.join("state-from-b.txt").exists());
    assert_eq!(std::fs::read_to_string(&marker).unwrap(), "from-store");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut dir_perms = std::fs::metadata(&store).unwrap().permissions();
        dir_perms.set_mode(0o755);
        std::fs::set_permissions(&store, dir_perms).unwrap();
        let mut file_perms = std::fs::metadata(&marker).unwrap().permissions();
        file_perms.set_mode(0o644);
        std::fs::set_permissions(&marker, file_perms).unwrap();
    }
}
