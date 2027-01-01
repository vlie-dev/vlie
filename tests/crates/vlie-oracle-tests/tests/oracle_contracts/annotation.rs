// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests of the annotation jar a Kotlin compiler test is staged with
//! (REQ-9707, REQ-9723).

use std::{
    fs,
    path::{Path, PathBuf},
};
use vlie_fixtures::parse_kotlin_testdata;
use vlie_oracle::oracle::KotlinStdlib;
use vlie_oracle::oracle::kotlin_testdata::*;

fn fake_stdlib(dir: &Path) -> KotlinStdlib {
    KotlinStdlib {
        kotlinc: PathBuf::from("kotlinc"),
        jar: dir.join("kotlin-stdlib.jar"),
        version: "2.4.20".to_string(),
        annotations: Some(dir.join("annotations-13.0.jar")),
    }
}

const ANNOTATED_GENERIC: &str = "\
// FILE: J.java
import org.jetbrains.annotations.NotNull;
public class J<T> {
public static <T> void foo(@NotNull T t) {}
}
// FILE: k.kt
fun test() { J.foo<String?>(<!ARGUMENT_TYPE_MISMATCH!>null<!>) }
";

/// Only a test that uses the annotation definitions gets the jar, in the
/// Vlie project and for `kotlinc` alike.
#[test]
fn the_annotation_jar_goes_to_the_tests_that_use_it() {
    let dir = tempfile::tempdir().unwrap();
    let stdlib = fake_stdlib(dir.path());
    let jar = stdlib.annotations.clone().unwrap();
    let ids = |staged: &StagedTest| -> Vec<String> {
        vlie_sync_dispatch::load_project_config(&staged.project_dir)
            .unwrap()
            .unwrap()
            .modules[0]
            .dependencies
            .iter()
            .map(|d| d.id.clone())
            .collect()
    };

    let annotated = stage_one_bundle(
        &dir.path().join("a"),
        "annotated.kt",
        parse_kotlin_testdata(ANNOTATED_GENERIC, "annotated.kt"),
        &stdlib,
        "",
    )
    .unwrap();
    assert_eq!(annotated.annotations.as_deref(), Some(jar.as_path()));
    assert!(ids(&annotated).contains(&"org.jetbrains:annotations:13.0".to_string()));

    let plain = stage_one_bundle(
        &dir.path().join("p"),
        "plain.kt",
        parse_kotlin_testdata(
            "// just org.jetbrains.annotations.NotNull\nfun f() {}\n",
            "plain.kt",
        ),
        &stdlib,
        "",
    )
    .unwrap();
    assert!(plain.annotations.is_none());
    assert_eq!(ids(&plain), ["org.jetbrains.kotlin:kotlin-stdlib:2.4.20"]);
}

#[test]
fn a_test_needing_unavailable_annotations_is_an_invalid_comparison() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("annotated.kt"), ANNOTATED_GENERIC).unwrap();
    fs::write(src.join("plain.kt"), "fun f() {}\n").unwrap();
    let mut stdlib = fake_stdlib(dir.path());
    stdlib.annotations = None;

    let staged = stage_tests(
        &[src],
        KotlinSuite::All,
        Shard::ALL,
        &dir.path().join("w"),
        &stdlib,
    )
    .unwrap();
    assert_eq!(staged.tests.len(), 1);
    assert!(staged.skipped.is_empty());
    assert_eq!(staged.invalid, vec!["annotated.kt".to_string()]);
}

/// A run whose every test is invalid still writes its report, listing the
/// tests, with no file or line in any figure.
#[test]
fn a_run_of_only_invalid_comparisons_reports_them() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("annotated.kt");
    fs::write(&src, ANNOTATED_GENERIC).unwrap();
    let mut stdlib = fake_stdlib(dir.path());
    stdlib.annotations = None;
    let out = dir.path().join("report.json");

    run_with(
        &stdlib,
        &[src],
        KotlinSuite::All,
        Shard::ALL,
        &dir.path().join("vlie-is-never-run"),
        &dir.path().join("work"),
        &out,
    )
    .unwrap();

    let report: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(out).unwrap()).unwrap();
    assert_eq!(
        report["invalid_comparisons"],
        serde_json::json!(["annotated.kt"])
    );
    assert_eq!(report["files"], serde_json::json!([]));
    assert_eq!(report["lines"], serde_json::json!([]));
    assert_eq!(report["inferred_types"], serde_json::json!([]));
    assert_eq!(report["summary"]["files_compiler_accepts"], 0);
}
