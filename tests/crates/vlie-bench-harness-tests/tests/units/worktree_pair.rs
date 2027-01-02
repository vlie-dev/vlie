// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};

use vlie_bench_harness::worktree_pair::commit_with_worktree;
use vlie_core::ProcessOutput;
use vlie_test_mocks::MockProcessRunner;

fn output(success: bool, code: Option<i32>, stderr: &[u8]) -> ProcessOutput {
    ProcessOutput {
        success,
        code,
        stdout: Vec::new(),
        stderr: stderr.to_vec(),
    }
}

#[test]
fn the_generated_worktree_is_committed_with_its_own_identity() {
    let runner = MockProcessRunner::new();
    runner.script_ok("git", output(true, Some(0), b""));
    let base = Path::new("/base");
    let target = Path::new("/target with spaces");
    commit_with_worktree(&runner, base, target).unwrap();
    let requests = runner.recorded_requests();
    assert_eq!(requests.len(), 4);
    for (request, args) in requests.iter().zip([
        &["init", "-q"][..],
        &["add", "-A"][..],
        &["commit", "-qm", "base"][..],
        &["worktree", "add", "-q", "--detach", "/target with spaces"][..],
    ]) {
        assert_eq!(request.program, Path::new("git"));
        assert_eq!(request.current_dir.as_deref(), Some(base));
        assert_eq!(
            &request.args[..8],
            [
                "-c",
                "user.name=bench",
                "-c",
                "user.email=bench@example.com",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.hooksPath=/dev/null"
            ]
        );
        assert_eq!(&request.args[8..], args);
    }
}

#[test]
fn git_failure_stops_preparation_and_reports_its_output() {
    for code in [Some(128), None] {
        let runner = MockProcessRunner::new();
        runner.script_ok("git", output(false, code, b"cannot initialize"));
        let error =
            commit_with_worktree(&runner, Path::new("/base"), Path::new("/target")).unwrap_err();
        assert!(format!("{error:#}").contains("cannot initialize"));
        assert_eq!(runner.recorded_requests().len(), 1);
    }
}

#[test]
fn an_unavailable_git_stops_before_creating_a_worktree() {
    let runner = MockProcessRunner::new();
    runner.script_err("git", std::io::ErrorKind::NotFound, "missing git");
    let error =
        commit_with_worktree(&runner, Path::new("/base"), Path::new("/target")).unwrap_err();
    assert!(format!("{error:#}").contains("starting git: missing git"));
    assert_eq!(runner.recorded_requests().len(), 1);
}

#[test]
fn the_generated_pair_changes_ten_files_spread_over_the_packages() {
    let changed: Vec<usize> = vlie_bench_harness::worktree_pair::changed_sources(10_000, 10)
        .map(|(index, _)| index)
        .collect();
    assert_eq!(
        changed,
        [0, 1000, 2000, 3000, 4000, 5000, 6000, 7000, 8000, 9000]
    );
    // Twenty files to a package directory.
    for (index, path) in [
        (0, "src/main/java/p0/C0.java"),
        (19, "src/main/java/p0/C19.java"),
        (20, "src/main/java/p1/C20.java"),
        (9999, "src/main/java/p499/C9999.java"),
    ] {
        assert_eq!(
            vlie_bench_harness::worktree_pair::java_source_path(index),
            PathBuf::from(path),
            "{index}"
        );
    }
}

#[test]
fn the_summary_sorts_the_times_and_counts_those_under_20_ms() {
    assert_eq!(
        vlie_bench_harness::worktree_pair::delta_summary(
            10_000,
            10,
            0.020,
            &[0.030, 0.010, 0.020, 0.015]
        ),
        "delta of 10000 files with 10 changes: median 20.0 ms, min 10.0 ms, max 30.0 ms, \
         2 of 4 runs within the 20 ms budget"
    );
}
