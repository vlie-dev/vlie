// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! REQ-9707, REQ-9723: the Kotlin `testData` oracle gives `kotlinc` and
//! `vlie check` the same annotation definitions, so the compiler's verdict on
//! a Kotlin line that depends on an annotated Java signature is a verdict
//! about analysis, not about the setup.

use std::path::Path;
use std::process::Command;

/// A Java generic method whose parameter `@NotNull` marks non-null, and the
/// Kotlin call that passes `null` to it. Only with `annotations-13.0.jar` does
/// `kotlinc` see the annotation, so only then is the call an error.
const ANNOTATED_GENERIC: &str = "\
// FILE: J.java
import org.jetbrains.annotations.NotNull;
public class J {
    public static <T> void foo(@NotNull T t) {}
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

/// Builds the oracle beside the `vlie` the tests run and returns its path.
fn oracle_bin(vlie: &Path) -> std::path::PathBuf {
    let profile_dir = vlie.parent().expect("vlie profile directory");
    let profile = profile_dir.file_name().unwrap().to_str().unwrap();
    let profile = if profile == "debug" { "dev" } else { profile };
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let status = Command::new(cargo)
        .args([
            "build",
            "--offline",
            "-p",
            "vlie-oracle",
            "--profile",
            profile,
        ])
        .arg("--target-dir")
        .arg(profile_dir.parent().expect("target directory"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .env_remove("VLIE_BUILD_COMMIT")
        .status()
        .expect("build the oracle");
    assert!(status.success(), "building the oracle failed: {status}");
    profile_dir.join(format!("vlie-oracle{}", std::env::consts::EXE_SUFFIX))
}

/// Runs the whole oracle on the fixture. `kotlinc` reports the nullability
/// error on the Kotlin line, and Vlie, given the same jar, reports nothing
/// there: no unresolved annotation import stands in for the verdict, and the
/// line stays a recorded false negative of Vlie's Java nullability
/// enhancement. The test needs a `kotlinc` install on `PATH`, as the oracle
/// does; without one it reports that and stops, since it has nothing to
/// compare.
#[test]
fn both_tools_report_the_compiler_verdict_on_an_annotated_java_generic() {
    if !kotlinc_install_on_path() {
        eprintln!("skipped: kotlinc is not on PATH, so there is no compiler verdict to compare");
        return;
    }
    let vlie = std::path::PathBuf::from(crate::vlie_bin());
    let oracle = oracle_bin(&vlie);
    let dir = tempfile::tempdir().unwrap();
    let fixture = dir.path().join("annotated_generic.kt");
    std::fs::write(&fixture, ANNOTATED_GENERIC).unwrap();
    let out = dir.path().join("report.json");

    let output = Command::new(oracle)
        .args(["oracle", "--kotlin-testdata", "--vlie"])
        .arg(&vlie)
        .arg("--out")
        .arg(&out)
        .arg(&fixture)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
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
    assert_eq!(line["vlie"], serde_json::json!([]), "{line:#}");
    assert_eq!(line["position"], "compiler_only", "{line:#}");
    assert_eq!(report["vlie_only"], serde_json::json!([]), "{report:#}");
    assert_eq!(
        report["summary"]["acceptance_false_negative"], 1,
        "{report:#}"
    );
}
