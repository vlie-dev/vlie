// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public API unit tests for `installed_jdk`, `isolate_cargo_environment`,
//! `workspace_bin`, and `lacks` (`lib.rs`, `prerequisites.rs`).

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use vlie_test_support::{installed_jdk, isolate_cargo_environment, lacks, workspace_bin};

#[test]
fn isolate_cargo_environment_strips_coverage_and_build_vars_and_sets_target_dir() {
    let target = Path::new("/tmp/isolated-cargo-target");
    let mut cmd = Command::new("cargo");
    cmd.env("CARGO_LLVM_COV", "1")
        .env("CARGO_LLVM_COV_TARGET_DIR", "/outer/cov")
        .env("LLVM_PROFILE_FILE", "/outer/%p.profraw")
        .env("RUSTFLAGS", "-C instrument-coverage")
        .env("CARGO_ENCODED_RUSTFLAGS", "-C\x1finstrument-coverage")
        .env("RUSTDOCFLAGS", "-D warnings")
        .env("CARGO_ENCODED_RUSTDOCFLAGS", "-D\x1fwarnings")
        .env("CARGO_BUILD_RUSTFLAGS", "-C lto")
        .env("CARGO_BUILD_RUSTDOCFLAGS", "-D warnings")
        .env("CARGO_BUILD_BUILD_DIR", "/outer/build")
        .env("CARGO_BUILD_TARGET_DIR", "/outer/target")
        .env("RUSTC_WRAPPER", "sccache")
        .env("RUSTC_WORKSPACE_WRAPPER", "clippy-driver")
        .env("KEEP_UNRELATED_VAR", "preserved");

    isolate_cargo_environment(&mut cmd, target);

    let env_map: BTreeMap<OsString, Option<OsString>> = cmd
        .get_envs()
        .map(|(k, v)| (k.to_os_string(), v.map(ToOwned::to_owned)))
        .collect();

    for removed in [
        "CARGO_LLVM_COV",
        "CARGO_LLVM_COV_TARGET_DIR",
        "LLVM_PROFILE_FILE",
        "RUSTFLAGS",
        "CARGO_ENCODED_RUSTFLAGS",
        "RUSTDOCFLAGS",
        "CARGO_ENCODED_RUSTDOCFLAGS",
        "CARGO_BUILD_RUSTFLAGS",
        "CARGO_BUILD_RUSTDOCFLAGS",
        "CARGO_BUILD_BUILD_DIR",
        "CARGO_BUILD_TARGET_DIR",
        "RUSTC_WRAPPER",
        "RUSTC_WORKSPACE_WRAPPER",
    ] {
        assert_eq!(
            env_map.get(&OsString::from(removed)),
            Some(&None),
            "expected {removed} to be removed"
        );
    }
    assert_eq!(
        env_map.get(&OsString::from("CARGO_TARGET_DIR")),
        Some(&Some(target.as_os_str().to_os_string()))
    );
    assert_eq!(
        env_map.get(&OsString::from("KEEP_UNRELATED_VAR")),
        Some(&Some(OsString::from("preserved")))
    );
}

#[test]
fn lacks_returns_false_when_present_skips_off_ci_and_panics_on_ci() {
    const PROBE: &str = "VLIE_TEST_LACKS_PROBE";
    if let Some(mode) = std::env::var_os(PROBE) {
        match mode.to_string_lossy().as_ref() {
            "present" => assert!(!lacks("a tool", true)),
            "absent_off_ci" => assert!(lacks("missing tool", false)),
            "absent_on_ci" => {
                let err = std::panic::catch_unwind(|| lacks("javac-21", false))
                    .expect_err("CI must panic on absent prerequisite");
                let msg = err
                    .downcast_ref::<String>()
                    .map(String::as_str)
                    .or_else(|| err.downcast_ref::<&str>().copied())
                    .unwrap_or_default();
                assert!(msg.contains("javac-21"), "unexpected panic message: {msg}");
            }
            other => panic!("unknown probe mode {other}"),
        }
        return;
    }

    assert!(!lacks("a tool this test never needs", true));

    for (mode, set_ci) in [
        ("present", true),
        ("present", false),
        ("absent_off_ci", false),
        ("absent_on_ci", true),
    ] {
        let mut cmd = Command::new(std::env::current_exe().expect("test exe"));
        cmd.args([
            "--exact",
            "workspace_and_env::lacks_returns_false_when_present_skips_off_ci_and_panics_on_ci",
        ])
        .env(PROBE, mode);
        if set_ci {
            cmd.env("CI", "true");
        } else {
            cmd.env_remove("CI");
        }
        let out = cmd.output().expect("run lacks probe");
        assert!(out.status.success(), "mode={mode}: {out:?}");
    }
}

#[test]
fn installed_jdk_prefers_explicit_env_then_java_home_siblings_and_canonicalizes() {
    const PROBE: &str = "VLIE_TEST_INSTALLED_JDK_PROBE";
    if let Some(feature_str) = std::env::var_os(PROBE) {
        let feature: u32 = feature_str.to_string_lossy().parse().expect("feature");
        let found = installed_jdk(feature, |home| {
            let marker = fs::read_to_string(home.join("version")).ok()?;
            marker.trim().parse().ok()
        });
        println!(
            "FOUND={}",
            found.map_or_else(|| "NONE".into(), |p| p.display().to_string())
        );
        return;
    }

    let dir = tempfile::tempdir().expect("tempdir");
    let jdks = dir.path().join("jdks");
    let jdk11 = jdks.join("temurin-11");
    let jdk21 = jdks.join("temurin-21");
    let named11 = dir.path().join("named-11");
    for (home, ver) in [(&jdk11, "11"), (&jdk21, "21"), (&named11, "11")] {
        fs::create_dir_all(home).unwrap();
        fs::write(home.join("version"), ver).unwrap();
    }

    let run = |feature: u32, named: Option<&Path>, java_home: Option<&Path>| -> String {
        let mut cmd = Command::new(std::env::current_exe().expect("test exe"));
        cmd.args([
            "--exact",
            "workspace_and_env::installed_jdk_prefers_explicit_env_then_java_home_siblings_and_canonicalizes",
            "--nocapture",
        ])
        .env(PROBE, feature.to_string())
        .env_remove(format!("VLIE_TEST_JDK_{feature}"))
        .env_remove("JAVA_HOME");
        if let Some(n) = named {
            cmd.env(format!("VLIE_TEST_JDK_{feature}"), n);
        }
        if let Some(j) = java_home {
            cmd.env("JAVA_HOME", j);
        }
        let out = cmd.output().expect("run jdk probe");
        assert!(out.status.success(), "{out:?}");
        let stdout = String::from_utf8(out.stdout).expect("UTF-8");
        stdout
            .lines()
            .find_map(|l| l.strip_prefix("FOUND="))
            .expect("FOUND line")
            .to_owned()
    };

    // Explicit `VLIE_TEST_JDK_11` wins over `JAVA_HOME` sibling `temurin-11`.
    assert_eq!(
        PathBuf::from(run(11, Some(&named11), Some(&jdk21))),
        named11.canonicalize().unwrap()
    );

    // Without explicit variable, sibling beside `JAVA_HOME` is discovered.
    assert_eq!(
        PathBuf::from(run(11, None, Some(&jdk21))),
        jdk11.canonicalize().unwrap()
    );

    // Explicit variable pointing to wrong version falls back to `JAVA_HOME` sibling.
    assert_eq!(
        PathBuf::from(run(11, Some(&jdk21), Some(&jdk21))),
        jdk11.canonicalize().unwrap()
    );

    // Absent feature version returns None.
    assert_eq!(run(17, None, Some(&jdk21)), "NONE");
    assert_eq!(run(11, None, None), "NONE");
}

#[test]
fn workspace_bin_prefers_nextest_then_cargo_env_vars() {
    const PROBE: &str = "VLIE_TEST_BIN_ENV_PROBE";
    if std::env::var_os(PROBE).is_some() {
        println!("BIN={}", workspace_bin("fixture", "demo").display());
        return;
    }

    let run = |nextest: Option<&str>, cargo: Option<&str>| -> String {
        let mut cmd = Command::new(std::env::current_exe().expect("test exe"));
        cmd.args([
            "--exact",
            "workspace_and_env::workspace_bin_prefers_nextest_then_cargo_env_vars",
            "--nocapture",
        ])
        .env(PROBE, "1")
        .env_remove("NEXTEST_BIN_EXE_demo")
        .env_remove("CARGO_BIN_EXE_demo");
        if let Some(v) = nextest {
            cmd.env("NEXTEST_BIN_EXE_demo", v);
        }
        if let Some(v) = cargo {
            cmd.env("CARGO_BIN_EXE_demo", v);
        }
        let out = cmd.output().expect("run probe");
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout)
            .unwrap()
            .lines()
            .find_map(|l| l.strip_prefix("BIN="))
            .unwrap()
            .to_owned()
    };

    assert_eq!(
        run(Some("/nextest/demo"), Some("/cargo/demo")),
        "/nextest/demo"
    );
    assert_eq!(run(None, Some("/cargo/demo")), "/cargo/demo");
}

#[test]
fn workspace_bin_in_exact_build_uses_sibling_and_panics_when_missing() {
    const CHILD: &str = "VLIE_TEST_EXACT_BUILD_PROBE";
    let executable = std::env::current_exe().unwrap();
    let name = format!("example{}", std::env::consts::EXE_SUFFIX);
    if std::env::var_os(CHILD).is_some() {
        let profile = executable.parent().unwrap().parent().unwrap();
        assert_eq!(workspace_bin("fixture", "example"), profile.join(&name));
        assert!(std::panic::catch_unwind(|| workspace_bin("fixture", "missing")).is_err());
        return;
    }
    let directory = tempfile::tempdir().unwrap();
    let profile = directory.path().join("target/debug");
    let deps = profile.join("deps");
    fs::create_dir_all(&deps).unwrap();
    let probe = deps.join(executable.file_name().unwrap());
    if fs::hard_link(&executable, &probe).is_err() {
        fs::copy(&executable, &probe).unwrap();
    }
    fs::write(profile.join(&name), b"exact executable").unwrap();
    let output = Command::new(probe)
        .args([
            "--exact",
            "workspace_and_env::workspace_bin_in_exact_build_uses_sibling_and_panics_when_missing",
        ])
        .env(CHILD, "1")
        .env("VLIE_TEST_EXACT_BUILD", "1")
        .env("CARGO", directory.path().join("no-cargo"))
        .env_remove("NEXTEST_BIN_EXE_example")
        .env_remove("CARGO_BIN_EXE_example")
        .env_remove("NEXTEST_BIN_EXE_missing")
        .env_remove("CARGO_BIN_EXE_missing")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("1 passed"),
        "{output:?}"
    );
}

#[cfg(unix)]
#[test]
fn workspace_bin_refreshes_stale_local_binary_once_per_process() {
    const CHILD: &str = "VLIE_TEST_REFRESH_BIN_PROBE";
    let executable = std::env::current_exe().unwrap();
    if std::env::var_os(CHILD).is_some() {
        let profile = executable.parent().unwrap().parent().unwrap();
        let expected = profile.join("example");
        for _ in 0..2 {
            assert_eq!(workspace_bin("fixture", "example"), expected);
        }
        return;
    }

    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path().join("target/debug");
    let deps = profile.join("deps");
    fs::create_dir_all(&deps).unwrap();
    let bin = profile.join("example");
    fs::write(&bin, b"\x7fELF stale").unwrap();

    let probe = deps.join(executable.file_name().unwrap());
    if fs::hard_link(&executable, &probe).is_err() {
        fs::copy(&executable, &probe).unwrap();
    }

    let cargo = dir.path().join("fake-cargo");
    vlie_test_support::write_executable(
        &cargo,
        r#"#!/bin/sh
[ "$1" = build ] && [ "$2" = --locked ] && [ "$3" = --offline ] || exit 1
while [ "$#" -gt 0 ]; do
    if [ "$1" = --target-dir ]; then
        printf current > "$2/debug/example"
        printf call >> "$2/calls"
        exit 0
    fi
    shift
done
exit 1
"#,
    )
    .unwrap();

    let output = Command::new(&probe)
        .args([
            "--exact",
            "workspace_and_env::workspace_bin_refreshes_stale_local_binary_once_per_process",
        ])
        .env(CHILD, "1")
        .env("CARGO", &cargo)
        .env_remove("VLIE_TEST_EXACT_BUILD")
        .env_remove("NEXTEST_BIN_EXE_example")
        .env_remove("CARGO_BIN_EXE_example")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(fs::read(&bin).unwrap(), b"current");
    assert_eq!(fs::read(dir.path().join("target/calls")).unwrap(), b"call");
}

#[cfg(unix)]
#[test]
fn isolate_cargo_environment_also_strips_inherited_outer_coverage_variables() {
    const PROBE: &str = "VLIE_TEST_INHERITED_COV_PROBE";
    if std::env::var_os(PROBE).is_some() {
        let mut cmd = Command::new("/bin/sh");
        cmd.args([
            "-c",
            "printf 'COV=%s|CUSTOM=%s|TARGET=%s|KEEP=%s' \
             \"$CARGO_LLVM_COV\" \"$CARGO_LLVM_COV_CUSTOM\" \"$CARGO_TARGET_DIR\" \"$KEEP_OUTER\"",
        ]);
        isolate_cargo_environment(&mut cmd, Path::new("/isolated/target"));
        let out = cmd.output().expect("run sh");
        assert!(out.status.success(), "{out:?}");
        assert_eq!(
            String::from_utf8(out.stdout).unwrap(),
            "COV=|CUSTOM=|TARGET=/isolated/target|KEEP=yes"
        );
        return;
    }

    let output = Command::new(std::env::current_exe().expect("test exe"))
        .args([
            "--exact",
            "workspace_and_env::isolate_cargo_environment_also_strips_inherited_outer_coverage_variables",
        ])
        .env(PROBE, "1")
        .env("CARGO_LLVM_COV", "1")
        .env("CARGO_LLVM_COV_CUSTOM", "should-be-stripped")
        .env("KEEP_OUTER", "yes")
        .output()
        .expect("run inherited cov probe");
    assert!(output.status.success(), "{output:?}");
}

#[cfg(unix)]
#[test]
fn workspace_bin_panics_when_cargo_build_fails_or_produces_no_executable() {
    const PROBE: &str = "VLIE_TEST_FAILED_CARGO_PROBE";
    let executable = std::env::current_exe().unwrap();
    if let Some(mode) = std::env::var_os(PROBE) {
        let mode = mode.to_string_lossy();
        let err = std::panic::catch_unwind(|| workspace_bin("fixture", "missing_out"))
            .expect_err("expected panic when cargo fails or produces no binary");
        let msg = err
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| err.downcast_ref::<&str>().copied())
            .unwrap_or_default();
        if mode == "fail_exit" {
            assert!(msg.contains("building fixture/missing_out failed"), "{msg}");
        } else {
            assert!(msg.contains("Cargo made no executable"), "{msg}");
        }
        return;
    }

    for (mode, script) in [
        ("fail_exit", "#!/bin/sh\nexit 1\n"),
        ("no_output", "#!/bin/sh\nexit 0\n"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let deps = dir.path().join("target/debug/deps");
        fs::create_dir_all(&deps).unwrap();
        let probe = deps.join(executable.file_name().unwrap());
        if fs::hard_link(&executable, &probe).is_err() {
            fs::copy(&executable, &probe).unwrap();
        }
        let cargo = dir.path().join("fake-cargo");
        vlie_test_support::write_executable(&cargo, script).unwrap();
        let output = Command::new(&probe)
            .args([
                "--exact",
                "workspace_and_env::workspace_bin_panics_when_cargo_build_fails_or_produces_no_executable",
            ])
            .env(PROBE, mode)
            .env("CARGO", &cargo)
            .env_remove("VLIE_TEST_EXACT_BUILD")
            .env_remove("NEXTEST_BIN_EXE_missing_out")
            .env_remove("CARGO_BIN_EXE_missing_out")
            .output()
            .unwrap();
        assert!(output.status.success(), "mode={mode}: {output:?}");
    }
}
