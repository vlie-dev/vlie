// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! REQ-9707, REQ-9723: the Kotlin `testData` oracle gives `kotlinc` and
//! `vlie check` the same annotation definitions, so the compiler's verdict on
//! a Kotlin line that depends on an annotated Java signature is a verdict
//! about analysis, not about the setup.

use std::path::{Path, PathBuf};
use std::process::Command;

/// A Java generic method whose parameter `@NotNull` marks non-null, and the
/// Kotlin call that passes `null` to it. Only with `annotations-13.0.jar` does
/// `kotlinc` see the annotation, so only then is the call an error.
const ANNOTATED_GENERIC: &str = "\
// FILE: J.java
import org.jetbrains.annotations.NotNull;
public class J {
    public static <T> void foo(@NotNull T t) { var copy = t; }
}
// FILE: k.kt
fun test() {
    J.foo<String?>(<!NULL_FOR_NONNULL_TYPE!>null<!>)
}
";

/// Whether `kotlinc` on `PATH` sits in an install with a `lib` directory
/// holding the standard library, which the oracle requires.
fn kotlinc_install_on_path() -> bool {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .map(|dir| dir.join("kotlinc"))
        .find(|candidate| candidate.is_file())
        .and_then(|kotlinc| std::fs::canonicalize(kotlinc).ok())
        .and_then(|real| real.parent()?.parent().map(Path::to_path_buf))
        .is_some_and(|home| home.join("lib/kotlin-stdlib.jar").is_file())
}

/// The `vlie-oracle` binary under test.
///
/// A nextest archive runs its tests on another machine, where the path
/// Cargo compiled into `CARGO_BIN_EXE_vlie-oracle` doesn't exist, so the
/// path nextest names at run time comes first.
fn oracle_bin() -> PathBuf {
    std::env::var_os("NEXTEST_BIN_EXE_vlie-oracle")
        .or_else(|| std::env::var_os("CARGO_BIN_EXE_vlie-oracle"))
        .map_or_else(|| env!("CARGO_BIN_EXE_vlie-oracle").into(), PathBuf::from)
}

/// A developer running the oracle crate alone can build missing siblings
/// locally. CI and relocated test archives must supply them before testing.
fn can_build_siblings(oracle: &Path, compiled_oracle: &Path, ci: bool) -> bool {
    !ci && oracle == compiled_oracle
}

#[test]
fn missing_siblings_can_only_be_built_in_local_unarchived_tests() {
    let compiled = Path::new("target/debug/vlie-oracle");
    let relocated = Path::new("archive/debug/vlie-oracle");
    assert!(can_build_siblings(compiled, compiled, false));
    assert!(!can_build_siblings(compiled, compiled, true));
    assert!(!can_build_siblings(relocated, compiled, false));
    assert!(!can_build_siblings(relocated, compiled, true));
}

/// Returns the `vlie` binary beside `oracle` (and its sibling `vlied`),
/// building both locally only when they are missing from a developer run.
///
/// A nextest archive extracts `vlie`, `vlied`, and `vlie-oracle` into the
/// same profile directory on a runner without a Cargo cache, so archive
/// runs must never invoke `cargo`.
fn vlie_bin_beside(oracle: &Path) -> PathBuf {
    let exe = std::env::consts::EXE_SUFFIX;
    let vlie = oracle.with_file_name(format!("vlie{exe}"));
    let vlied = oracle.with_file_name(format!("vlied{exe}"));
    if vlie.is_file() && vlied.is_file() {
        return vlie;
    }
    assert!(
        can_build_siblings(
            oracle,
            Path::new(env!("CARGO_BIN_EXE_vlie-oracle")),
            std::env::var_os("CI").is_some_and(|value| value == "true"),
        ),
        "vlie-oracle is missing sibling {} or {}; build -p vlie -p vlied before running the test",
        vlie.display(),
        vlied.display(),
    );
    let profile_dir = oracle.parent().expect("oracle profile directory");
    let profile = profile_dir
        .file_name()
        .and_then(|name| name.to_str())
        .expect("oracle profile directory name");
    let profile = if profile == "debug" { "dev" } else { profile };
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root");
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let status = Command::new(cargo)
        .args([
            "build",
            "--offline",
            "-p",
            "vlie",
            "-p",
            "vlied",
            "--profile",
            profile,
        ])
        .arg("--target-dir")
        .arg(profile_dir.parent().expect("target directory"))
        .current_dir(workspace)
        .env_remove("VLIE_BUILD_COMMIT")
        .status()
        .expect("build vlie and vlied");
    assert!(status.success(), "building vlie and vlied failed: {status}");
    assert!(
        vlie.is_file() && vlied.is_file(),
        "built binaries missing beside {}",
        oracle.display()
    );
    vlie
}

/// Runs the whole oracle on the fixture. `kotlinc` reports the nullability
/// error on the Kotlin line, and Vlie, given the same jar, reports the same
/// error there and nothing else: no unresolved annotation import stands in
/// for the verdict. The test needs a `kotlinc` install on `PATH`, as the
/// oracle does; without one it reports that and stops, since it has nothing
/// to compare.
#[test]
fn both_tools_report_the_compiler_verdict_on_an_annotated_java_generic() {
    if !kotlinc_install_on_path() {
        eprintln!("skipped: kotlinc is not on PATH, so there is no compiler verdict to compare");
        return;
    }
    let oracle = oracle_bin();
    let vlie = vlie_bin_beside(&oracle);
    let dir = tempfile::tempdir().unwrap();
    let fixture = dir.path().join("annotated_generic.kt");
    std::fs::write(&fixture, ANNOTATED_GENERIC).unwrap();
    let out = dir.path().join("report.json");

    let output = Command::new(&oracle)
        .args(["oracle", "--kotlin-testdata", "--vlie"])
        .arg(&vlie)
        .arg("--out")
        .arg(&out)
        .arg(&fixture)
        .current_dir(dir.path())
        .env("VLIE_NO_DAEMON", "1")
        // Reuse the normal content-addressed library cache across oracle
        // comparisons. The staged project and configuration are isolated.
        .env("XDG_CONFIG_HOME", dir.path().join("config"))
        .output()
        .expect("run the oracle");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let report: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(out).unwrap()).unwrap();
    assert!(report.get("invalid_comparisons").is_none(), "{stdout}");
    let inferred = report["inferred_types"].as_array().expect("type report");
    assert!(
        inferred
            .iter()
            .any(|file| file["file"] == "annotated_generic.kt::J.java"
                && file["compared"].as_u64().unwrap_or_default() > 0)
    );
    assert!(
        inferred
            .iter()
            .any(|file| file["file"] == "annotated_generic.kt::k.kt"
                && file["compared"].as_u64().unwrap_or_default() > 0)
    );
    let lines = report["lines"].as_array().unwrap();
    let line = lines
        .iter()
        .find(|l| l["file"] == "annotated_generic.kt::k.kt" && l["line"] == 2)
        .unwrap_or_else(|| panic!("no verdict on the Kotlin line: {stdout}\n{report:#}"));
    assert_eq!(
        line["compiler"][0]["key"], "NULL_FOR_NONNULL_TYPE",
        "{line:#}"
    );
    assert_eq!(line["compiler"][0]["level"], "error", "{line:#}");
    assert_eq!(
        line["vlie"],
        serde_json::json!([{ "key": "K12002", "level": "error" }]),
        "{line:#}"
    );
    assert_eq!(line["position"], "paired", "{line:#}");
    assert_eq!(line["code"], "match", "{line:#}");
    assert_eq!(line["level"], "agree", "{line:#}");
    assert_eq!(report["vlie_only"], serde_json::json!([]), "{report:#}");
    assert_eq!(report["summary"]["acceptance_agree"], 1, "{report:#}");
    assert_eq!(
        report["summary"]["acceptance_false_negative"], 0,
        "{report:#}"
    );
}
