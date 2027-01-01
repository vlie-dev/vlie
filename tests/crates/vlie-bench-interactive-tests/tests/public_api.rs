// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public interactive LSP budget and sampling contract tests.

use clap::Parser;
use serde_json::{Value, json};
use vlie_bench_interactive::lsp::{
    KEYSTROKES, LspArgs, LspHooks, file_uri, measured_file, percentile, reply_to, run,
};
use vlie_test_support as _;

/// A corpus under a directory named `build` still has files to measure;
/// only a `build` directory inside the project is skipped.
#[test]
fn a_measured_file_skips_only_the_projects_own_build_directory() {
    let tmp = tempfile::tempdir().unwrap();
    let project = tmp.path().join("build/project");
    std::fs::create_dir_all(project.join("src")).unwrap();
    std::fs::create_dir_all(project.join("build")).unwrap();
    std::fs::write(project.join("src/A.java"), "class A {}\n").unwrap();
    std::fs::write(project.join("build/B.java"), "class B {}\nclass C {}\n").unwrap();

    let found = measured_file(&project, "java").unwrap();

    assert_eq!(found, Some(project.join("src/A.java")));
}

/// The server's configuration request takes one value per item asked.
#[test]
fn a_configuration_request_is_answered_per_item() {
    let request = json!({
        "id": 3,
        "method": "workspace/configuration",
        "params": {"items": [{"section": "vlie"}, {"section": "java"}]}
    });
    assert_eq!(reply_to(&request), json!([null, null]));
    let other = json!({"id": 4, "method": "window/workDoneProgress/create"});
    assert_eq!(reply_to(&other), Value::Null);
}

#[test]
fn a_file_uri_is_absolute_and_encoded() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("vlie bench dir");
    std::fs::create_dir_all(&dir).unwrap();
    let uri = file_uri(&dir);
    assert!(uri.starts_with("file:///"), "{uri}");
    assert!(uri.ends_with("vlie%20bench%20dir"), "{uri}");
}

#[test]
fn a_percentile_is_the_sample_at_its_rank() {
    let samples = [5.0, 1.0, 3.0, 2.0, 4.0];
    assert_eq!(percentile(&samples, 0.5), 3.0);
    assert_eq!(percentile(&samples, 0.95), 5.0);
}

/// REQ-3949: the keystroke count puts the p95 below the slowest sample, so
/// one outlier doesn't move it.
#[test]
fn a_keystroke_p95_is_not_the_slowest_sample() {
    const { assert!(KEYSTROKES >= 20) };
    let mut samples: Vec<f64> = (1..=KEYSTROKES).map(|rank| rank as f64).collect();
    samples.reverse();
    let p95 = percentile(&samples, 0.95);
    assert_eq!(p95, 24.0);
    samples[0] = 1_000.0;
    assert_eq!(percentile(&samples, 0.95), p95);
}

#[test]
fn run_rejects_zero_runs_and_zero_positions() {
    let hooks = LspHooks {
        default_probes: &[],
        language_for: |_| None,
        keystroke_line: |_, text| text.lines().count() / 2,
        kotlin_sites: |_, _| Vec::new(),
    };
    #[derive(Parser)]
    struct Arguments {
        #[command(flatten)]
        lsp: LspArgs,
    }
    let base = |runs: usize, positions: usize, gate: bool| {
        let mut args = vec![
            "bench".to_owned(),
            "--project".to_owned(),
            "hikaricp".to_owned(),
            "--runs".to_owned(),
            runs.to_string(),
            "--positions".to_owned(),
            positions.to_string(),
        ];
        if gate {
            args.push("--gate".to_owned());
        }
        Arguments::parse_from(args).lsp
    };
    assert!(
        run(base(0, 1, false), &hooks)
            .unwrap_err()
            .to_string()
            .contains("--runs")
    );
    assert!(
        run(base(1, 0, false), &hooks)
            .unwrap_err()
            .to_string()
            .contains("--positions")
    );
    assert!(
        run(base(2, 1, true), &hooks)
            .unwrap_err()
            .to_string()
            .contains("--runs 1")
    );
}
