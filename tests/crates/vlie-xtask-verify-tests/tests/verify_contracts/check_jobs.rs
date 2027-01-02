// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) mod cases {
    use vlie_xtask_verify::check_jobs::{Run, describe_difference};

    #[test]
    fn a_run_that_did_not_analyze_the_project_is_not_a_result() {
        assert!(Run::new(Some(0), b"").is_some());
        assert!(Run::new(Some(1), b"error").is_some());
        assert_eq!(Run::new(Some(2), b"same"), None);
        assert_eq!(Run::new(Some(101), b""), None);
        assert_eq!(Run::new(None, b""), None);
    }

    #[test]
    fn runs_differing_only_in_exit_status_differ() {
        let clean = Run::new(Some(0), b"same");
        let failed = Run::new(Some(1), b"same");
        assert_ne!(clean, failed);
        let report = clean
            .zip(failed)
            .map(|(a, b)| describe_difference("p", "1", &a, "2", &b));
        assert!(report.is_some_and(|r| r.contains("exit status: 0 and 1")));
    }
}

#[test]
fn diagnostics_report_the_first_difference_after_matching_prefix() {
    use vlie_xtask_verify::check_jobs::{Run, describe_difference};
    let base = Run::new(Some(1), b"same\nbase\nlast\n").unwrap();
    let other = Run::new(Some(1), b"same\nchanged\n").unwrap();
    assert_ne!(base, other);
    assert_eq!(
        describe_difference("project", "1", &base, "0", &other),
        "project: --jobs 1 produced 3 diagnostic line(s), --jobs 0 produced 2\n  first difference at line 2:\n    --jobs 1: base\n    --jobs 0: changed"
    );
}

#[test]
fn malformed_utf8_is_an_incomplete_diagnostic_run() {
    use vlie_xtask_verify::check_jobs::Run;
    assert_eq!(Run::new(Some(0), b"\xff"), None);
    assert_eq!(Run::new(Some(1), b"\xfe"), None);
    assert!(Run::new(Some(1), "failure \u{fffd}".as_bytes()).is_some());
}

mod batch {
    use std::path::{Path, PathBuf};
    use std::process::{ExitStatus, Output};

    use anyhow::Result;
    use clap::Parser;
    use vlie_test_mocks::xtask_external::ScriptedCalls;
    use vlie_test_mocks::xtask_files::MemoryFiles;
    use vlie_xtask_verify::check_jobs::{CheckJobsArgs, CheckPlan};

    #[derive(Parser)]
    struct Cli {
        #[command(flatten)]
        args: CheckJobsArgs,
    }

    fn root() -> PathBuf {
        PathBuf::from("workspace")
    }

    fn plan(args: &[&str], fs: &MemoryFiles) -> Result<CheckPlan> {
        let parsed = Cli::parse_from(std::iter::once("check-jobs").chain(args.iter().copied()));
        CheckPlan::resolve(parsed.args, &root(), fs)
    }

    fn default_binary() -> PathBuf {
        root()
            .join("target/release")
            .join(format!("vlie{}", std::env::consts::EXE_SUFFIX))
    }

    fn files() -> MemoryFiles {
        let mut fs = MemoryFiles::default();
        fs.insert(default_binary(), b"binary".to_vec());
        fs.directory(&root().join("tests/.cache/check-corpus/z"));
        fs.directory(&root().join("tests/.cache/check-corpus/a"));
        fs.insert(
            root().join("tests/.cache/check-corpus/manifest.txt"),
            b"data".to_vec(),
        );
        fs
    }

    #[test]
    fn discovers_only_selected_project_directories_in_sorted_order() {
        let fs = files();
        let all = plan(&[], &fs).unwrap();
        assert_eq!(all.binary(), default_binary());
        assert_eq!(
            all.projects(),
            [
                root().join("tests/.cache/check-corpus/a"),
                root().join("tests/.cache/check-corpus/z")
            ]
        );
        assert_eq!(
            plan(&["--project", "z"], &fs).unwrap().projects(),
            [root().join("tests/.cache/check-corpus/z")]
        );
        for name in ["absent", "manifest.txt", "a/z"] {
            assert!(
                plan(&["--project", name], &fs)
                    .err()
                    .unwrap()
                    .to_string()
                    .contains("no corpus projects")
            );
        }
    }

    #[test]
    fn rejects_missing_binary_or_corpus_and_accepts_explicit_binary_paths() {
        let mut fs = files();
        assert!(
            plan(&["--binary", "missing"], &fs)
                .err()
                .unwrap()
                .to_string()
                .contains("not found")
        );
        fs.directory(&root().join("directory"));
        assert!(plan(&["--binary", "directory"], &fs).is_err());
        fs.insert(root().join("debug/vlie"), b"custom".to_vec());
        assert_eq!(
            plan(&["--binary", "debug/vlie"], &fs).unwrap().binary(),
            root().join("debug/vlie")
        );
        let absolute = if cfg!(windows) {
            Path::new("C:\\custom\\vlie.exe")
        } else {
            Path::new("/custom/vlie")
        };
        fs.insert(absolute.to_path_buf(), b"custom".to_vec());
        assert_eq!(
            plan(&["--binary", absolute.to_str().unwrap()], &fs)
                .unwrap()
                .binary(),
            absolute
        );
        let mut empty = MemoryFiles::default();
        empty.insert(default_binary(), b"binary".to_vec());
        assert!(
            plan(&[], &empty)
                .err()
                .unwrap()
                .to_string()
                .contains("reading")
        );
        empty.directory(&root().join("tests/.cache/check-corpus"));
        assert!(
            plan(&[], &empty)
                .err()
                .unwrap()
                .to_string()
                .contains("no corpus projects")
        );
    }

    #[cfg(unix)]
    fn status(code: i32) -> ExitStatus {
        use std::os::unix::process::ExitStatusExt as _;
        ExitStatus::from_raw(code << 8)
    }

    #[cfg(windows)]
    fn status(code: i32) -> ExitStatus {
        use std::os::windows::process::ExitStatusExt as _;
        ExitStatus::from_raw(u32::try_from(code).unwrap())
    }

    fn results(
        outputs: &[Option<(i32, &str)>],
    ) -> ScriptedCalls<(PathBuf, String), std::io::Result<Output>> {
        ScriptedCalls::new(outputs.iter().map(|run| match run {
            Some((code, text)) => Ok(Output {
                status: status(*code),
                stdout: text.as_bytes().to_vec(),
                stderr: b"analyzer status details".to_vec(),
            }),
            None => Err(std::io::Error::other("analyzer refused project")),
        }))
    }

    struct BatchOutcome {
        result: Result<()>,
        calls: Vec<(PathBuf, String)>,
        progress: String,
        errors: String,
    }

    fn check(outputs: &[Option<(i32, &str)>], all: bool) -> BatchOutcome {
        let fs = files();
        let plan = plan(if all { &[] } else { &["--project", "a"] }, &fs).unwrap();
        let mut script = results(outputs);
        let mut progress = Vec::new();
        let mut errors = Vec::new();
        let result = plan.compare(
            |command| {
                assert_eq!(Path::new(command.get_program()), default_binary());
                let args = command
                    .get_args()
                    .map(|arg| arg.to_str().unwrap())
                    .collect::<Vec<_>>();
                assert_eq!(args.len(), 7);
                assert_eq!(&args[..4], ["check", "--all", "--no-sync", "--jobs"]);
                assert_eq!(args[5], "--project");
                assert!(
                    command
                        .get_envs()
                        .any(|(key, value)| key == "VLIE_NO_DAEMON"
                            && value.is_some_and(|value| value == "1"))
                );
                script
                    .call((PathBuf::from(args[6]), args[4].to_owned()))
                    .unwrap()
            },
            &mut progress,
            &mut errors,
        );
        BatchOutcome {
            result,
            calls: script.calls().to_vec(),
            progress: String::from_utf8(progress).unwrap(),
            errors: String::from_utf8(errors).unwrap(),
        }
    }

    #[test]
    fn identical_diagnostics_with_nonzero_analyzer_exit_status_pass() {
        let BatchOutcome {
            result,
            calls,
            progress,
            errors,
        } = check(&[Some((1, "same")); 4], false);
        assert!(result.is_ok());
        assert!(errors.is_empty());
        assert!(progress.contains("1 project(s) identical across 4 runs each"));
        assert_eq!(
            calls
                .iter()
                .map(|(_, jobs)| jobs.as_str())
                .collect::<Vec<_>>(),
            ["1", "1", "2", "0"]
        );
    }

    #[test]
    fn divergent_same_worker_control_never_attributes_the_difference_to_parallelism() {
        let BatchOutcome {
            result,
            calls,
            progress,
            errors,
        } = check(&[Some((0, "first")), Some((0, "second"))], false);
        assert_eq!(calls.len(), 2);
        assert!(
            result
                .unwrap_err()
                .to_string()
                .contains("nondeterministic at a fixed worker count")
        );
        assert!(progress.contains("NONDETERMINISTIC"));
        assert!(errors.contains("--jobs 1 (first run): first"));
        assert!(errors.contains("--jobs 1 (second run): second"));
    }

    #[test]
    fn different_worker_counts_report_once_per_project_and_preserve_both_differences() {
        let BatchOutcome {
            result,
            calls,
            progress,
            errors,
        } = check(
            &[
                Some((0, "same")),
                Some((0, "same")),
                Some((1, "two")),
                Some((0, "all")),
            ],
            false,
        );
        assert_eq!(calls.len(), 4);
        assert!(result.unwrap_err().to_string().starts_with("1 project(s)"));
        assert!(progress.contains("DIFFERS"));
        assert!(errors.contains("--jobs 2: two"));
        assert!(errors.contains("--jobs 0: all"));
        assert!(errors.contains("exit status: 0 and 1"));
    }

    #[test]
    fn an_incomplete_project_precedes_other_differences_and_is_not_counted_twice() {
        let BatchOutcome {
            result,
            calls,
            progress,
            errors,
        } = check(
            &[
                Some((0, "same")),
                Some((0, "same")),
                Some((0, "two")),
                None,
                Some((0, "same")),
                Some((0, "different")),
            ],
            true,
        );
        assert_eq!(calls.len(), 6);
        assert_eq!(
            result.unwrap_err().to_string(),
            "`vlie check` did not complete on 1 project(s); 1 more differed"
        );
        assert!(progress.contains("INCOMPLETE"));
        assert!(progress.contains("NONDETERMINISTIC"));
        assert!(errors.contains("--jobs 2: two"));
        assert!(errors.contains("analyzer refused project"));
    }

    #[test]
    fn an_incomplete_control_stops_before_parallel_runs() {
        for outputs in [vec![None], vec![Some((0, "same")), None]] {
            let BatchOutcome {
                result,
                calls,
                errors,
                ..
            } = check(&outputs, false);
            assert_eq!(calls.len(), outputs.len());
            assert!(
                result
                    .unwrap_err()
                    .to_string()
                    .contains("1 project(s); 0 more differed")
            );
            assert!(errors.contains("analyzer refused project"));
        }
    }

    #[test]
    fn refused_process_status_produces_an_incomplete_verdict_with_stderr() {
        let BatchOutcome {
            result,
            calls,
            errors,
            ..
        } = check(&[Some((2, "unusable diagnostics"))], false);
        assert_eq!(calls.len(), 1);
        assert!(result.unwrap_err().to_string().contains("did not complete"));
        assert!(errors.contains("`vlie check --jobs 1` did not complete"));
        assert!(errors.contains("analyzer status details"));
    }
}

#[test]
fn first_difference_reports_a_missing_line_or_different_line_endings() {
    use vlie_xtask_verify::check_jobs::{Run, describe_difference};
    let base = Run::new(Some(0), b"same\nextra\n").unwrap();
    let short = Run::new(Some(0), b"same\n").unwrap();
    assert!(describe_difference("p", "1", &base, "2", &short).contains(
        "first difference at line 2:\n    --jobs 1: extra\n    --jobs 2: <end of diagnostics>"
    ));
    let crlf = Run::new(Some(0), b"same\r\nextra\r\n").unwrap();
    assert!(
        describe_difference("p", "1", &base, "2", &crlf).contains("diagnostic line endings differ")
    );
}
