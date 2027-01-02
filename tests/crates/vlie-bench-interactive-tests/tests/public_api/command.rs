// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The command's arguments, the projects it measures, and the protocol
//! values a session decides on.

use std::path::{Path, PathBuf};

use clap::Parser;
use serde_json::{Value, json};
use vlie_bench_harness::record::Bound;
use vlie_bench_interactive::lsp::{
    Class, KEYSTROKE_BUDGET, KEYSTROKES, LspArgs, LspHooks, Target, file_uri, indexed_event,
    percentile, reply_to, run, targets,
};

#[derive(Parser)]
struct Arguments {
    #[command(flatten)]
    lsp: LspArgs,
}

fn parsed(args: &str) -> Result<LspArgs, clap::Error> {
    let args = ["bench"].into_iter().chain(args.split_whitespace());
    Arguments::try_parse_from(args).map(|parsed| parsed.lsp)
}

#[test]
fn the_defaults_are_three_runs_at_twenty_positions() {
    let args = parsed("").unwrap();
    assert_eq!((args.runs, args.positions, args.max_unresolved), (3, 20, 0));
    assert!(!args.gate && !args.checks_only && args.dir.is_empty());
    let dirs = parsed("--dir a --dir b").unwrap().dir;
    assert_eq!(dirs, [Path::new("a"), Path::new("b")]);
}

/// The gate measures one named project, and only it can skip the latencies.
#[test]
fn the_gate_needs_a_project_and_checks_only_needs_the_gate() {
    for (args, accepted) in [
        ("--gate --project p", true),
        ("--gate --project p --checks-only", true),
        ("--gate", false),
        ("--checks-only --project p", false),
    ] {
        assert_eq!(parsed(args).is_ok(), accepted, "{args}");
    }
}

#[test]
fn run_rejects_counts_it_can_not_measure() {
    let hooks = LspHooks {
        default_probes: &[],
        language_for: |_| None,
        keystroke_line: |_, _| 0,
        kotlin_sites: |_, _| Vec::new(),
    };
    for (args, message) in [
        ("--runs 0", "--runs must be at least 1"),
        ("--positions 0", "--positions must be at least 1"),
        ("--gate --project p --runs 2", "the gate requires --runs 1"),
    ] {
        let error = run(parsed(args).unwrap(), &hooks).unwrap_err();
        assert_eq!(error.to_string(), message, "{args}");
    }
}

const PROBES: &[&str] = &["disruptor", "vavr"];

/// The targets of `args` when every directory but those named `missing` is
/// there.
fn chosen(args: &str) -> anyhow::Result<Vec<(String, PathBuf, bool)>> {
    let mut filesystem = vlie_test_mocks::MockFilesystem::default();
    for path in ["/corpus/p", "/d", "/x/one", "/big", "/present", "/"] {
        filesystem.add_dir(Path::new(path));
    }
    let found = targets(
        &parsed(args).unwrap(),
        Path::new("/corpus"),
        PROBES,
        &filesystem,
    )?;
    Ok(found
        .into_iter()
        .map(|Target { name, dir, named }| (name, dir, named))
        .collect())
}

fn target(name: &str, dir: &str, named: bool) -> (String, PathBuf, bool) {
    (name.to_string(), PathBuf::from(dir), named)
}

#[test]
fn a_command_measures_its_project_else_its_directories_else_the_probes() {
    let probes = [
        target("disruptor", "/corpus/disruptor", false),
        target("vavr", "/corpus/vavr", false),
    ];
    let large = target("large-workspace", "/big", true);
    for (args, expected) in [
        ("", probes.to_vec()),
        ("--project p --dir /d", vec![target("p", "/corpus/p", true)]),
        (
            "--dir /x/one --dir /",
            vec![target("one", "/x/one", true), target("/", "/", true)],
        ),
        (
            "--workspace /big",
            [&probes[..], std::slice::from_ref(&large)].concat(),
        ),
        (
            "--project p --workspace /big",
            vec![target("p", "/corpus/p", true), large.clone()],
        ),
    ] {
        assert_eq!(chosen(args).unwrap(), expected, "{args}");
    }
}

/// A project the command names fails the run when it isn't there, also beside
/// one that is. The gate keeps it, to report it in its record.
#[test]
fn a_missing_project_the_command_names_fails_the_run() {
    for args in [
        "--project missing",
        "--dir /present --dir /missing",
        "--dir /present --workspace /missing",
        "--workspace /missing",
    ] {
        let error = chosen(args).unwrap_err().to_string();
        assert!(error.contains("no project"), "{args}: {error}");
        assert!(
            error.contains("missing isn't a directory"),
            "{args}: {error}"
        );
    }
    assert_eq!(chosen("--gate --project missing").unwrap().len(), 1);
}

#[test]
fn a_probe_that_is_not_there_does_not_fail_the_selection() {
    let args = parsed("").unwrap();
    let filesystem = vlie_test_mocks::MockFilesystem::default();
    let found = targets(&args, Path::new("/corpus"), PROBES, &filesystem).unwrap();
    assert_eq!(found.len(), 2);
}

#[test]
fn each_class_has_its_own_budget_and_the_workspace_none() {
    for (class, budget) in [
        (Class::Syntax, Some(Bound::at_most(0.020))),
        (Class::Semantics, Some(Bound::at_most(0.050))),
        (Class::Typing, Some(Bound::at_most(0.050))),
        (Class::PrivateReferences, Some(Bound::below(0.020))),
        (Class::Formatting, Some(Bound::below(0.100))),
        (Class::Workspace, None),
    ] {
        assert_eq!(class.budget(), budget, "{class:?}");
    }
    assert_eq!(KEYSTROKE_BUDGET, Bound::at_most(0.005));
}

#[test]
fn a_percentile_is_the_sample_at_its_rank() {
    let five = [5.0, 1.0, 3.0, 2.0, 4.0];
    for (samples, quantile, expected) in [
        (&five[..], 0.5, 3.0),
        (&five, 0.95, 5.0),
        (&five, 0.2, 1.0),
        (&five, 0.21, 2.0),
        (&five, 0.0, 1.0),
        (&five, 1.0, 5.0),
        (&five, 2.0, 5.0),
        (&[7.0], 0.5, 7.0),
    ] {
        assert_eq!(
            percentile(samples, quantile),
            expected,
            "{samples:?} at {quantile}"
        );
    }
    assert!(percentile(&[], 0.5).is_nan());
}

/// REQ-3949: the keystroke count puts the p95 below the slowest sample, so one
/// outlier doesn't move it.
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
fn only_the_indexed_trace_ends_the_indexing_wait() {
    for (method, message, indexed) in [
        ("$/logTrace", json!("indexed 12 files"), true),
        ("$/logTrace", json!("indexing 12 files"), false),
        ("$/logTrace", json!("not indexed yet"), false),
        ("$/logTrace", Value::Null, false),
        ("window/logMessage", json!("indexed 12 files"), false),
    ] {
        let event = json!({"method": method, "params": {"message": message}});
        assert_eq!(indexed_event(&event), indexed, "{event}");
    }
}

/// The server's configuration request takes one value per item asked.
#[test]
fn a_configuration_request_is_answered_per_item() {
    for (method, params, reply) in [
        (
            "workspace/configuration",
            json!({"items": [{"section": "vlie"}, {"section": "java"}]}),
            json!([null, null]),
        ),
        ("workspace/configuration", json!({}), json!([])),
        (
            "window/workDoneProgress/create",
            json!({"items": [1]}),
            Value::Null,
        ),
    ] {
        let request = json!({"id": 3, "method": method, "params": params});
        assert_eq!(reply_to(&request), reply, "{request}");
    }
}

#[test]
fn a_file_uri_is_absolute_and_encoded() {
    let uri = file_uri(Path::new("/vlie bench dir/A.java"));
    assert_eq!(uri, "file:///vlie%20bench%20dir/A.java");
}
