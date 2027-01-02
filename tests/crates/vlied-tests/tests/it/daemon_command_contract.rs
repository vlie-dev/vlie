// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Contract tests for `vlied::command::run_command`, `vlied::invocation`, and
//! `vlied::process` direct dispatch paths.

use std::ffi::OsString;
use std::io::Read as _;
use std::path::Path;

use vlie::handoff::Handoff;
use vlie::terminal::TerminalState;
use vlied::command::run_command;

fn run_with_session(
    args: &[&str],
    session: &mut vlied::WorkspaceSession,
    dir: &Path,
) -> (i32, String) {
    let os_args: Vec<OsString> = args.iter().map(OsString::from).collect();
    let invocation = vlie::cli::parse(&os_args, TerminalState::new(false, None)).unwrap();
    let handoff = Handoff::default();
    let (mut reader, writer) = std::io::pipe().unwrap();
    std::thread::scope(|scope| {
        let reader_handle = scope.spawn(move || {
            let mut stdout = String::new();
            reader.read_to_string(&mut stdout).unwrap();
            stdout
        });
        let code = {
            let _stdout = vlied_output::streams::set_stdout(writer);
            run_command(&os_args, &handoff, invocation, Some((session, dir)))
        };
        let stdout = reader_handle.join().unwrap();
        (code, stdout)
    })
}

#[test]
fn run_command_covers_fast_subcommands_and_error_paths() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("Clean.java"), "class Clean {}\n").unwrap();
    let mut session = vlied::WorkspaceSession::retained();

    // `lsp --settings-schema` emits valid JSON schema on redirected stdout.
    let (code, stdout) = run_with_session(
        &["vlie", "lsp", "--settings-schema"],
        &mut session,
        dir.path(),
    );
    assert_eq!(code, 0);
    let schema: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert!(schema.is_object());

    // `check --list-groups --format json` succeeds and emits JSON.
    let (code, stdout) = run_with_session(
        &["vlie", "check", "--list-groups", "--format", "json"],
        &mut session,
        dir.path(),
    );
    assert_eq!(code, 0);
    let groups: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert!(groups.is_array() || groups.is_object());

    // `check --dump-cst` without `--file` is rejected by CLI parsing with exit 2,
    // while `--dump-cst --file <missing>` exits 2 in `run_command`.
    let missing_file_args = ["vlie", "check", "--dump-cst"].map(OsString::from);
    assert_eq!(
        vlie::cli::parse(&missing_file_args, TerminalState::new(false, None)).err(),
        Some(2)
    );
    let missing_cst = dir.path().join("NoSuch.java");
    let (code, _) = run_with_session(
        &[
            "vlie",
            "check",
            "--dump-cst",
            "--file",
            missing_cst.to_str().unwrap(),
        ],
        &mut session,
        dir.path(),
    );
    assert_eq!(code, 2);

    // `check` on a non-directory project root exits 2.
    let not_a_dir = dir.path().join("Clean.java");
    let (code, _) = run_with_session(
        &[
            "vlie",
            "check",
            "--quiet",
            "--project",
            not_a_dir.to_str().unwrap(),
        ],
        &mut session,
        dir.path(),
    );
    assert_eq!(code, 2);

    // `check` with a missing path argument exits 2.
    let (code, _) = run_with_session(
        &["vlie", "check", "--quiet", "Missing.java"],
        &mut session,
        dir.path(),
    );
    assert_eq!(code, 2);

    // `check` with a path outside the project directory exits 2.
    let outside = tempfile::tempdir().unwrap();
    let outside_file = outside.path().join("Out.java");
    std::fs::write(&outside_file, "class Out {}\n").unwrap();
    let (code, _) = run_with_session(
        &["vlie", "check", "--quiet", outside_file.to_str().unwrap()],
        &mut session,
        dir.path(),
    );
    assert_eq!(code, 2);

    // `check --all --quiet` on a clean Java file exits 0 and writes `--output`.
    let report_path = dir.path().join("report.json");
    let (code, _) = run_with_session(
        &[
            "vlie",
            "check",
            "--all",
            "--quiet",
            "--format",
            "json",
            "--output",
            report_path.to_str().unwrap(),
        ],
        &mut session,
        dir.path(),
    );
    assert_eq!(code, 0);
    assert!(report_path.exists());

    // `check --output <directory>` fails to write the report and exits 2.
    let (code, _) = run_with_session(
        &[
            "vlie",
            "check",
            "--all",
            "--quiet",
            "--output",
            dir.path().to_str().unwrap(),
        ],
        &mut session,
        dir.path(),
    );
    assert_eq!(code, 2);

    // `check --agent-hook` on a non-source file returns 0 immediately.
    let readme = dir.path().join("README.md");
    std::fs::write(&readme, "hello\n").unwrap();
    let (code, _) = run_with_session(
        &[
            "vlie",
            "check",
            "--agent-hook",
            "--no-sync",
            "--disk",
            "README.md",
        ],
        &mut session,
        dir.path(),
    );
    assert_eq!(code, 0);

    // `check --all --quiet` with a syntax error exits 1.
    std::fs::write(
        dir.path().join("Broken.java"),
        "class Broken { int x = ; }\n",
    )
    .unwrap();
    let (code, stdout) = run_with_session(
        &["vlie", "check", "--all", "--quiet", "--format", "compact"],
        &mut session,
        dir.path(),
    );
    assert_eq!(
        code, 1,
        "expected diagnostics for Broken.java, stdout={stdout:?}"
    );
    assert!(stdout.contains("Broken.java"), "{stdout}");

    // `bench query` runs on the shared session and prints a count.
    let (code, stdout) = run_with_session(
        &["vlie", "bench", "query", ".", "symbols"],
        &mut session,
        dir.path(),
    );
    assert_eq!(code, 0);
    assert!(stdout.trim().parse::<usize>().is_ok(), "{stdout:?}");

    // `daemon status` is handled by `vlie`, not `vlied::command::run_command`, so it exits 2.
    let (code, _) = run_with_session(&["vlie", "daemon", "status"], &mut session, dir.path());
    assert_eq!(code, 2);

    // `refactor` without `<RANGE>` fails CLI parsing with exit 2, and a
    // missing range target exits 2 in `run_command`.
    let missing_range = ["vlie", "refactor", "extract"].map(OsString::from);
    assert_eq!(
        vlie::cli::parse(&missing_range, TerminalState::new(false, None)).err(),
        Some(2)
    );
    let missing_target = format!("{}:1:1", dir.path().join("Absent.java").display());
    let (code, _) = run_with_session(
        &["vlie", "refactor", "--no-sync", "extract", &missing_target],
        &mut session,
        dir.path(),
    );
    assert_eq!(code, 2);

    // `panic-probe --caught` catches the panic and exits 0.
    let (code, _) = run_with_session(
        &["vlie", "panic-probe", "--caught"],
        &mut session,
        dir.path(),
    );
    assert_eq!(code, 0);
}

#[test]
fn invocation_report_editor_protocol_and_refuse_return_expected_codes() {
    let (mut reader, writer) = std::io::pipe().unwrap();
    let code = {
        let _stdout = vlied_output::streams::set_stdout(writer);
        vlied::invocation::report_editor_protocol()
    };
    let mut stdout = String::new();
    reader.read_to_string(&mut stdout).unwrap();
    assert_eq!(code, 0);
    let identity: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(identity["build_id"], vlie::BUILD_ID);
    assert_eq!(
        identity["editor_protocol"],
        vlie_lsp::protocol::EDITOR_PROTOCOL
    );
    assert_eq!(
        identity["editor_features"],
        vlie_lsp::protocol::experimental()["vlie"]
    );

    assert_eq!(vlied::invocation::refuse(), 2);
}
