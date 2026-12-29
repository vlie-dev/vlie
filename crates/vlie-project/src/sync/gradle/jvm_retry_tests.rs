// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Gradle jvm retry tests.

use super::*;
use super::jvm_discovery_tests::{JAVA, write_discovery_jdk};
use vlie_common::jdk_feature_version;
use super::test_support::{empty_project_config, fake_gradle_build, fake_jdk};

/// REQ-0996: Gradle 6.0.1 runs on Java 8 to 13, so the model task that
/// fails on Java 25 runs again on the newest installed JDK in that range,
/// and its source generators run on that JDK before it.
#[cfg(unix)]
#[test]
fn a_gradle_failing_on_a_jvm_it_does_not_run_on_runs_again_on_one_it_does() {
    let tmp = fake_gradle_build("6.0.1");
    let root = tmp.path().canonicalize().unwrap();
    let jdks = tempfile::TempDir::new().unwrap();
    let installs = jdks.path().canonicalize().unwrap();
    let java25 = installs.join("jdk-25");
    let java11 = installs.join("jdk-11");
    let jre11 = installs.join("jre-11");
    for (home, version) in [
        (&java25, "25.0.1"),
        (&java11, "11.0.1"),
        (&jre11, "11.0.1"),
        (&installs.join("jdk-8"), "1.8.0_402"),
        (&installs.join("jdk-17"), "17.0.1"),
    ] {
        write_discovery_jdk(home, version, JAVA);
    }
    std::fs::remove_file(jre11.join("bin/javac")).unwrap();
    let jvms = Jvms {
        default: java25.to_string_lossy().into_owned(),
        installed: discover_java_installations_under(&[installs], []),
    };
    sync_gradle_on(&root, &SyncOptions::new(root.clone()), &jvms).unwrap();
    let log = std::fs::read_to_string(root.join("args.log")).unwrap();
    assert!(
        !log.contains(jre11.to_str().unwrap()),
        "JRE advertised: {log}"
    );
    let last_two: Vec<&str> = log.lines().rev().take(2).collect();
    let on_11 = format!("JAVA_HOME={} ", java11.display());
    assert!(
        last_two[0].starts_with(&on_11) && last_two[0].contains("vlieProjectModel"),
        "the model task ran last on Java 11: {log}"
    );
    assert!(
        last_two[1].starts_with(&on_11) && last_two[1].contains("vlieGenerate"),
        "the generators ran on Java 11 before it: {log}"
    );
}

/// REQ-8699: an explicit minimum JVM failure retries the model and
    /// generation on the smallest discovered JDK that meets the minimum.
    #[cfg(unix)]
    #[test]
    fn a_gradle_needing_a_newer_jvm_retries_on_the_smallest_discovered_jdk() {
        let tmp = fake_gradle_build("9.8");
        let root = tmp.path().canonicalize().unwrap();
        let model = serde_json::to_string(&empty_project_config()).unwrap();
        std::fs::write(
            root.join("gradlew"),
            format!(
                r#"#!/bin/sh
echo "JAVA_HOME=$JAVA_HOME $*" >> args.log
case "$*" in *vlieProjectModel*) ;; *) exit 0;; esac
if grep -q 'JAVA_VERSION="21' "$JAVA_HOME/release"; then
    echo 'Dependency requires at least JVM runtime version 25. This build uses a Java 21 JVM.' >&2
    exit 1
fi
mkdir -p .vlie && printf '%s' '{model}' > .vlie/sync-output.json
"#,
            ),
        )
        .unwrap();
        let jdks = tempfile::TempDir::new().unwrap();
        let installs = jdks.path().canonicalize().unwrap();
        let java21 = installs.join("jdk-21");
        let jre25 = installs.join("jre-25");
        let java26 = installs.join("jdk-26");
        for (home, version) in [
            (&java21, "21.0.1"),
            (&jre25, "25.0.1"),
            (&java26, "26.0.1"),
            (&installs.join("jdk-27"), "27.0.1"),
        ] {
            write_discovery_jdk(home, version, JAVA);
        }
        std::fs::remove_file(jre25.join("bin/javac")).unwrap();
        let jvms = Jvms {
            default: java21.to_string_lossy().into_owned(),
            installed: discover_java_installations_under(&[installs], []),
        };
        sync_gradle_on(&root, &SyncOptions::new(root.clone()), &jvms).unwrap();
        let log = std::fs::read_to_string(root.join("args.log")).unwrap();
        assert!(
            !log.contains(jre25.to_str().unwrap()),
            "JRE advertised: {log}"
        );
        let model_calls: Vec<_> = log
            .lines()
            .filter(|line| line.contains("vlieProjectModel"))
            .collect();
        assert_eq!(model_calls.len(), 2, "{log}");
        assert!(
            model_calls[0].starts_with(&format!("JAVA_HOME={} ", java21.display())),
            "{log}"
        );
        let on_26 = format!("JAVA_HOME={} ", java26.display());
        assert!(model_calls[1].starts_with(&on_26), "{log}");
        let generation_calls: Vec<_> = log
            .lines()
            .filter(|line| line.contains("vlieGenerate"))
            .collect();
        assert!(
            generation_calls.last().unwrap().starts_with(&on_26),
            "{log}"
        );
    }

/// BUG-1020, REQ-0996: Gradle 7.4 runs on Java 8 to 17. When JAVA_HOME is
/// Java 25 and intermediate unsupported JDKs (24, 21) are also installed,
/// `Unsupported class file major version` must jump directly to Java 17
/// instead of stepping down 25 -> 24 -> 21 and failing.
#[cfg(unix)]
#[test]
fn a_gradle_with_unsupported_class_major_jumps_to_release_supported_jdk() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    let properties = root.join("gradle/wrapper/gradle-wrapper.properties");
    std::fs::create_dir_all(properties.parent().unwrap()).unwrap();
    std::fs::write(
        &properties,
        "distributionUrl=https\\://services.gradle.org/distributions/gradle-7.4-bin.zip\n",
    )
    .unwrap();
    let model = serde_json::to_string(&empty_project_config()).unwrap();
    let wrapper = root.join("gradlew");
    vlie_test_support::write_executable(
        &wrapper,
        format!(
            "#!/bin/sh\n\
             echo \"JAVA_HOME=$JAVA_HOME $*\" >> \"$(dirname \"$0\")/args.log\"\n\
             ver=$(sed -n 's/^JAVA_VERSION=\"\\([0-9]*\\).*/\\1/p' \"$JAVA_HOME/release\" 2>/dev/null)\n\
             if [ -n \"$ver\" ] && [ \"$ver\" -gt 17 ]; then\n\
               major=$((ver + 44))\n\
               echo \"BUG! exception in phase 'semantic analysis' Unsupported class file major version $major\" >&2\n\
               echo 'BUILD FAILED' >&2\n\
               exit 1\n\
             fi\n\
             case \"$*\" in *vlieProjectModel*) mkdir -p .vlie && printf '%s' '{model}' > .vlie/sync-output.json ;; esac\n"
        ),
    )
    .unwrap();

    let root = root.canonicalize().unwrap();
    let jdks = tempfile::TempDir::new().unwrap();
    let java8 = fake_jdk(jdks.path(), 8);
    let java11 = fake_jdk(jdks.path(), 11);
    let java17 = fake_jdk(jdks.path(), 17);
    let java21 = fake_jdk(jdks.path(), 21);
    let java24 = fake_jdk(jdks.path(), 24);
    let java25 = fake_jdk(jdks.path(), 25);
    let jvms = Jvms {
        default: java25.to_string_lossy().into_owned(),
        installed: vec![java8, java11, java17.clone(), java21, java24, java25],
    };

    sync_gradle_on(&root, &SyncOptions::new(root.clone()), &jvms).unwrap();
    let log = std::fs::read_to_string(root.join("args.log")).unwrap();
    let last_two: Vec<&str> = log.lines().rev().take(2).collect();
    let on_17 = format!("JAVA_HOME={} ", java17.display());
    assert!(
        last_two[0].starts_with(&on_17) && last_two[0].contains("vlieProjectModel"),
        "the model task must run on Java 17: {log}"
    );
    assert!(
        last_two[1].starts_with(&on_17) && last_two[1].contains("vlieGenerate"),
        "the generators must run on Java 17 before it: {log}"
    );
}

/// A build at source 8 with no toolchain compiles on JDK 8, where
/// `javax.annotation` exists, not on the newer JVM Gradle runs on.
#[test]
fn a_source_8_compilation_on_the_gradle_jvm_takes_the_installed_jdk_8() {
    let jdks = tempfile::TempDir::new().unwrap();
    let java8 = fake_jdk(jdks.path(), 8);
    let java17 = fake_jdk(jdks.path(), 17);
    let gradle_jvm = java17.to_string_lossy().into_owned();
    let toolchain = jdks.path().join("toolchain");
    let compilation = |name: &str, extra: &str, home: &str| {
        format!(
            r#"{{"name": "{name}", "source_roots": [], "scopes": [],
               "java_home": "{home}" {extra}}}"#
        )
    };
    let json = format!(
        r#"{{"version": 3, "modules": [{{"id": ":m", "source_roots": [], "compilations": [{}, {}, {}, {}, {}]}}]}}"#,
        compilation("legacy", r#", "java_source": 8"#, &gradle_jvm),
        compilation("modern", r#", "java_source": 11"#, &gradle_jvm),
        compilation("release", r#", "java_release": 8"#, &gradle_jvm),
        compilation(
            "toolchain",
            r#", "java_source": 8"#,
            &toolchain.to_string_lossy()
        ),
        compilation("unset", "", &gradle_jvm),
    );
    let mut config: ProjectConfig = serde_json::from_str(&json).unwrap();
    pin_legacy_source_platform(&mut config, &gradle_jvm, &[java17, java8.clone()]);
    let homes: Vec<_> = config.modules[0]
        .compilations
        .iter()
        .map(|c| c.java_home.clone().unwrap())
        .collect();
    assert_eq!(homes[0], java8.to_string_lossy());
    assert_eq!(homes[1], gradle_jvm);
    assert_eq!(homes[2], gradle_jvm);
    assert_eq!(homes[3], toolchain.to_string_lossy());
    assert_eq!(homes[4], gradle_jvm);

    pin_legacy_source_platform(&mut config, &gradle_jvm, &[]);
    assert_eq!(
        config.modules[0].compilations[1].java_home.as_deref(),
        Some(gradle_jvm.as_str())
    );
}

#[test]
fn required_jvm_major_reads_gradles_message() {
    let stderr = "> Could not resolve io.micronaut.build.internal:micronaut-gradle-plugins:8.0.0.\n   \
                  > Dependency requires at least JVM runtime version 25. This build uses a Java 21 JVM.";
    assert_eq!(required_jvm_major(stderr), Some(25));
}

#[test]
fn unsupported_class_major_reads_gradles_message() {
    let stderr = "BUG! exception in phase 'semantic analysis' in source unit \
                  '_BuildScript_' Unsupported class file major version 69";
    assert_eq!(unsupported_class_major(stderr), Some(69));
    assert_eq!(unsupported_class_major("BUILD FAILED"), None);
}

#[test]
fn required_jvm_major_is_none_for_other_failures() {
    assert_eq!(
        required_jvm_major("BUILD FAILED\nCould not resolve all artifacts"),
        None
    );
    assert_eq!(required_jvm_major(""), None);
}

/// Java's own numbering changed at 9: `1.8.0_402` is major 8.
#[test]
fn jdk_feature_handles_both_numbering_schemes() {
    let dir = tempfile::tempdir().unwrap();
    let write = |version: &str| {
        std::fs::write(
            dir.path().join("release"),
            format!("JAVA_VERSION=\"{version}\"\nOTHER=x\n"),
        )
        .unwrap();
    };
    write("21.0.2");
    assert_eq!(jdk_feature_version(dir.path()), Some(21));
    write("25");
    assert_eq!(jdk_feature_version(dir.path()), Some(25));
    write("1.8.0_402");
    assert_eq!(jdk_feature_version(dir.path()), Some(8));
}

#[test]
fn jdk_feature_is_none_without_a_release_file() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(jdk_feature_version(dir.path()), None);
}

/// Gradle reads the paths of installed JDKs from a system property since
/// 9.2, and from a project property before.
#[test]
fn toolchain_paths_are_a_system_property_where_gradle_reads_one() {
    let installed = [PathBuf::from("/a"), PathBuf::from("/b")];
    for (release, flag) in [
        (None, "-P"),
        (Some(GradleRelease::new(9, 1)), "-P"),
        (Some(GradleRelease::new(9, 2)), "-D"),
        (Some(GradleRelease::new(10, 0)), "-D"),
    ] {
        assert_eq!(
            toolchain_paths_arg(release, &installed),
            Some(format!("{flag}org.gradle.java.installations.paths=/a,/b").into()),
        );
    }
    assert_eq!(toolchain_paths_arg(None, &[]), None);
}
