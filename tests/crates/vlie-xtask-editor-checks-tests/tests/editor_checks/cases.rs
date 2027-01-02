// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use anyhow::bail;
use std::process::{Command, ExitCode};
use std::time::{Duration, Instant};
use vlie_xtask_editor_checks::editor_test::{
    Cases, ClientTestArgs, Outcome, Prerequisites, missing, run_within, run_within_clock,
};

#[test]
fn a_missing_tool_skips_unless_it_is_required() {
    assert!(matches!(
        missing(Prerequisites::Optional, "Emacs").unwrap(),
        Outcome::Skipped(reason) if reason == "Emacs is required"
    ));
    assert_eq!(
        missing(Prerequisites::Required, "Emacs")
            .unwrap_err()
            .to_string(),
        "Emacs is required"
    );
}

#[cfg(unix)]
#[test]
fn a_process_that_outlives_its_limit_is_killed_and_reaped() {
    let directory = tempfile::tempdir().unwrap();
    let pid = directory.path().join("pid");
    let mut sleeper = Command::new("sh");
    sleeper
        .args([
            "-c",
            "echo $$ > \"$1.part\"; mv \"$1.part\" \"$1\"; exec sleep 30",
            "sh",
        ])
        .arg(&pid);
    let started = Instant::now();
    let limit = Duration::from_millis(100);
    let mut first = true;
    let error = run_within_clock(&mut sleeper, limit, true, || {
        if std::mem::take(&mut first) || !pid.exists() {
            started
        } else {
            started + limit
        }
    })
    .err()
    .expect("a process past its limit fails");
    assert!(error.to_string().contains("didn't finish in 0 seconds"));
    let pid = std::fs::read_to_string(pid).unwrap();
    let alive = Command::new("kill")
        .args(["-0", pid.trim()])
        .output()
        .unwrap();
    assert!(!alive.status.success(), "process {pid} still runs");
}

fn selection(tests: &[&str]) -> ClientTestArgs {
    ClientTestArgs {
        quiet: true,
        verbose: false,
        failfast: false,
        tests: tests.iter().map(|test| (*test).to_owned()).collect(),
    }
}

#[test]
fn selectors_name_a_case_its_class_or_its_test() {
    for selector in ["Specs.test_client", "Specs", "test_client"] {
        assert!(Cases::selects(selector, "Specs.test_client"), "{selector}");
    }
    assert!(!Cases::selects("test_trust", "Specs.test_client"));
}

#[test]
fn only_the_selected_cases_run_and_an_unknown_selector_fails() {
    let mut ran = Vec::new();
    let mut output = std::io::sink();
    let mut error = std::io::sink();
    let mut cases = Cases::new(
        &selection(&["test_b"]),
        Prerequisites::Optional,
        &mut output,
        &mut error,
    );
    for name in ["A.test_a", "A.test_b"] {
        cases.case(name, || {
            ran.push(name);
            Ok(Outcome::Passed)
        });
    }
    assert_eq!(ran, ["A.test_b"]);
    assert_eq!(cases.finish(), ExitCode::SUCCESS);
    let mut unknown = Cases::new(
        &selection(&["test_c"]),
        Prerequisites::Optional,
        &mut output,
        &mut error,
    );
    unknown.case("A.test_a", || Ok(Outcome::Passed));
    assert_eq!(unknown.finish(), ExitCode::FAILURE);
}

#[test]
fn failfast_stops_after_the_first_failure() {
    let mut args = selection(&[]);
    args.failfast = true;
    let mut output = std::io::sink();
    let mut error = std::io::sink();
    let mut cases = Cases::new(&args, Prerequisites::Optional, &mut output, &mut error);
    let mut ran = 0;
    for _ in 0..3 {
        cases.case("A.test_a", || {
            ran += 1;
            bail!("broken")
        });
    }
    assert_eq!(ran, 1);
    assert_eq!(cases.finish(), ExitCode::FAILURE);
}

#[test]
fn a_selected_case_behind_a_failure_is_not_reported_as_unknown() {
    let mut args = selection(&["test_a", "test_b", "test_c"]);
    args.failfast = true;
    let mut output = std::io::sink();
    let mut error = std::io::sink();
    let mut cases = Cases::new(&args, Prerequisites::Optional, &mut output, &mut error);
    cases.case("A.test_a", || bail!("broken"));
    cases.case("A.test_b", || Ok(Outcome::Passed));
    assert_eq!(cases.unknown(), ["test_c"]);
}

#[test]
fn report_streams_distinguish_verbose_success_skip_failure_and_unknown_selector() {
    for (quiet, verbose, shows_success) in [
        (true, false, false),
        (true, true, true),
        (false, false, true),
    ] {
        let mut args = selection(&[]);
        args.quiet = quiet;
        args.verbose = verbose;
        let mut output = Vec::new();
        let mut error = Vec::new();
        let mut cases = Cases::new(&args, Prerequisites::Required, &mut output, &mut error);
        assert_eq!(cases.prerequisites(), Prerequisites::Required);
        cases.case("A.ok", || Ok(Outcome::Passed));
        cases.case("A.skip", || Ok(Outcome::Skipped("missing".to_owned())));
        cases.case("A.fail", || anyhow::bail!("broken"));
        assert_eq!(cases.finish(), ExitCode::FAILURE);
        let output = String::from_utf8(output).unwrap();
        assert_eq!(output.lines().any(|line| line == "ok A.ok"), shows_success);
        assert!(output.contains("skip A.skip: missing\n"));
        assert!(output.contains("FAIL A.fail\nbroken\n"));
        assert_eq!(
            String::from_utf8(error).unwrap(),
            "error: 1 case(s) failed\n"
        );
    }
    let mut output = Vec::new();
    let mut error = Vec::new();
    let mut cases = Cases::new(
        &selection(&["unknown"]),
        Prerequisites::Optional,
        &mut output,
        &mut error,
    );
    cases.case("A.valid", || panic!("unselected"));
    assert_eq!(cases.finish(), ExitCode::FAILURE);
    assert!(output.is_empty());
    assert!(String::from_utf8(error).unwrap().contains("unknown"));
}

#[cfg(unix)]
#[test]
fn a_killed_process_shows_what_it_had_written() {
    let mut stuck = Command::new("sh");
    stuck.args(["-c", "echo reached the sync; exec sleep 30"]);
    let error = run_within(&mut stuck, Duration::from_secs(1), true)
        .err()
        .expect("a process past its limit fails");
    assert!(error.to_string().contains("reached the sync"), "{error}");
}

#[cfg(unix)]
#[test]
fn captured_output_comes_back() {
    let mut echo = Command::new("sh");
    echo.args(["-c", "echo out; echo err >&2; exit 3"]);
    let finished = run_within(&mut echo, Duration::from_secs(30), true).unwrap();
    assert_eq!(finished.status.code(), Some(3));
    assert_eq!(
        (finished.stdout.trim(), finished.stderr.trim()),
        ("out", "err")
    );
}
