// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The exit codes of every command but `vlie lsp` (`REQ-0729`) and the form
//! of a usage error (`REQ-0731`).

use std::ffi::OsString;

use vlie::cli::{ParseOutput, parse_with_output};
use vlie::terminal::TerminalState;
use vlie::usage::UsageError;

#[derive(Default)]
struct CapturedOutput {
    stdout: String,
    stderr: String,
}

impl ParseOutput for CapturedOutput {
    fn help_or_version(&mut self, output: &clap::Error) {
        self.stdout.push_str(&output.render().to_string());
    }

    fn usage_error(&mut self, error: &UsageError) {
        self.stderr.push_str(&error.to_string());
    }

    fn parser_start_error(&mut self, error: &std::io::Error) {
        panic!("argument parser did not start: {error}");
    }
}

fn parse_output(args: &[&str]) -> (i32, CapturedOutput) {
    let args: Vec<OsString> = std::iter::once("vlie")
        .chain(args.iter().copied())
        .map(OsString::from)
        .collect();
    let mut output = CapturedOutput::default();
    let code = parse_with_output(&args, TerminalState::new(false, None), &mut output)
        .err()
        .expect("an invocation that ends at argument parsing");
    (code, output)
}

/// A usage error prints `vlie: …` and the usage line of the invoked
/// command, with no `error:` prefix and no diagnostic code, and exits 2.
#[test]
fn a_usage_error_exits_2_in_every_command() {
    for (args, usage) in [
        (&["check", "--bogus"][..], "usage: vlie check"),
        (&["check", "--jobs", "abc"], "usage: vlie check"),
        (&["sync", "--build-system", "ant"], "usage: vlie sync"),
        (&["sync", "--build-system"], "usage: vlie sync"),
        (&["fmt", "--bogus"], "usage: vlie fmt"),
        (&["trust", "--bogus"], "usage: vlie trust"),
        (&["version", "--bogus"], "usage: vlie version"),
        (&["def"], "usage: vlie def"),
        (&["type-def"], "usage: vlie type-def"),
        (&["impls"], "usage: vlie impls"),
        (&["refs"], "usage: vlie refs"),
        (&["hierarchy", "A"], "usage: vlie hierarchy"),
        (&["symbols"], "usage: vlie symbols"),
        (&["outline"], "usage: vlie outline"),
        (&["hover"], "usage: vlie hover"),
        (&["type-at"], "usage: vlie type-at"),
        (&["bench"], "usage: vlie bench"),
        (&["-q", "version", "-v"], "usage: vlie version"),
        (&["bogus"], "usage: vlie"),
    ] {
        let (code, output) = parse_output(args);
        assert!(output.stdout.is_empty(), "{args:?}");
        let stderr = output.stderr;
        assert_eq!(code, 2, "{args:?}: {stderr}");
        let lines: Vec<&str> = stderr.lines().collect();
        assert_eq!(lines.len(), 2, "{args:?}: {stderr}");
        assert!(lines[0].starts_with("vlie: "), "{args:?}: {stderr}");
        assert!(lines[1].starts_with(usage), "{args:?}: {stderr}");
        assert!(!stderr.contains("error:"), "{args:?}: {stderr}");
        assert!(!stderr.contains("Error:"), "{args:?}: {stderr}");
        assert!(
            !lines[0]
                .split(|c: char| !c.is_ascii_alphanumeric())
                .any(|word| word.len() == 6
                    && word.starts_with(['J', 'K'])
                    && word[1..].bytes().all(|b| b.is_ascii_digit())),
            "{args:?}: no diagnostic code: {stderr}"
        );
    }
}

/// A value-parser error says its reason once.
#[test]
fn an_invalid_value_names_its_reason_once() {
    let (code, output) = parse_output(&["sync", "--build-system", "ant"]);
    assert_eq!(code, 2);
    assert!(output.stdout.is_empty());
    let stderr = output.stderr;
    assert_eq!(
        stderr.lines().next(),
        Some(
            "vlie: invalid value 'ant' for '--build-system <BUILD_SYSTEM>': expected 'gradle', 'maven', or 'bazel'"
        )
    );
}

#[test]
fn parser_help_and_version_use_stdout_without_usage_error() {
    for (args, headline) in [
        (&["--help"][..], "Vlie"),
        (&["--version"][..], "vlie "),
        (&["check", "--help"][..], "Usage: vlie check"),
    ] {
        let (code, output) = parse_output(args);
        assert_eq!(code, 0, "{args:?}");
        assert!(output.stderr.is_empty(), "{args:?}");
        assert!(output.stdout.contains(headline), "{args:?}");
    }
}

#[test]
fn valid_invocation_produces_no_parse_output() {
    let args = ["vlie", "check"].map(OsString::from);
    let mut output = CapturedOutput::default();
    assert!(parse_with_output(&args, TerminalState::new(false, None), &mut output).is_ok());
    assert!(output.stdout.is_empty());
    assert!(output.stderr.is_empty());
}

#[test]
fn parser_output_boundary_runs_on_a_one_mib_caller_stack() {
    std::thread::Builder::new()
        .stack_size(1024 * 1024)
        .spawn(|| {
            let (code, help) = parse_output(&["--help"]);
            assert_eq!(code, 0);
            assert!(help.stdout.contains("Vlie"));
            assert!(help.stderr.is_empty());
            let (code, usage) = parse_output(&["check", "--unknown"]);
            assert_eq!(code, 2);
            assert!(usage.stdout.is_empty());
            assert!(usage.stderr.contains("usage: vlie check"));
        })
        .unwrap()
        .join()
        .unwrap();
}
