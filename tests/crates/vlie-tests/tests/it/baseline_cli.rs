// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use crate::smoke::{Watch, configured_java_project};

fn record_baseline(root: &Path) -> std::path::PathBuf {
    let output = crate::vlie_command()
        .current_dir(root)
        .args([
            "check",
            "--all",
            "--no-sync",
            "--format",
            "json",
            "--limit",
            "0",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let baseline = root.join("baseline.jsonl");
    std::fs::write(&baseline, output.stdout).unwrap();
    baseline
}

/// REQ-3221: each watch batch uses the baseline's original counts.
#[test]
fn baseline_watch_restores_counts_for_each_report() {
    let tmp = configured_java_project();
    let root = tmp.path();
    let source = root.join("A.java");
    let initial = "class A { int x = \"s\"; }\n";
    std::fs::write(&source, initial).unwrap();
    let baseline = record_baseline(root);
    let watch = Watch::start_format(
        root,
        "gitlab",
        &[
            "--all",
            "--no-sync",
            "--baseline",
            baseline.to_str().unwrap(),
        ],
    );
    assert_eq!(watch.next().unwrap(), serde_json::json!([]));
    std::fs::write(&source, "class A { int x = \"s\"; int y = \"s\"; }\n").unwrap();
    let batch = watch.next().expect("the duplicate batch");
    assert_eq!(batch.as_array().unwrap().len(), 1, "{batch}");
    assert_eq!(batch[0]["check_name"], "J08001");
    std::fs::write(&source, initial).unwrap();
    assert_eq!(watch.next().unwrap(), serde_json::json!([]));
}

/// REQ-1269: `vlie check --watch` honors `[lint].baseline` without `--baseline`.
#[test]
fn configured_baseline_applies_in_watch_mode() {
    let tmp = configured_java_project();
    let root = tmp.path();
    let source = root.join("A.java");
    let initial = "class A { int x = \"s\"; }\n";
    std::fs::write(&source, initial).unwrap();
    let _baseline = record_baseline(root);
    std::fs::write(
        root.join(".vlie.toml"),
        "[lint]\nbaseline = \"baseline.jsonl\"\n",
    )
    .unwrap();
    let watch = Watch::start_format(root, "gitlab", &["--all", "--no-sync"]);
    assert_eq!(watch.next().unwrap(), serde_json::json!([]));
    std::fs::write(&source, "class A { int x = \"s\"; int y = \"s\"; }\n").unwrap();
    let batch = watch.next().expect("the duplicate batch");
    assert_eq!(batch.as_array().unwrap().len(), 1, "{batch}");
    assert_eq!(batch[0]["check_name"], "J08001");
}
