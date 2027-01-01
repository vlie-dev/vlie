// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The exit codes of every command but `vlie lsp` (`REQ-0729`) and the form
//! of a usage error (`REQ-0731`).

fn run(args: &[&str]) -> (i32, String) {
    let output = crate::vlie_command()
        .args(args)
        .env("VLIE_STORE", "0")
        .output()
        .expect("vlie runs");
    (
        output.status.code().expect("vlie exits with a code"),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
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
        (&["fmt", "--stdin"], "usage: vlie fmt"),
        (&["fmt", "--language", "java"], "usage: vlie fmt"),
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
        let (code, stderr) = run(args);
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
    let (_, stderr) = run(&["sync", "--build-system", "ant"]);
    assert_eq!(
        stderr.lines().next(),
        Some(
            "vlie: invalid value 'ant' for '--build-system <BUILD_SYSTEM>': expected 'gradle', 'maven', or 'bazel'"
        )
    );
}

/// A project path that holds no directory fails the run instead of passing
/// as a clean project with nothing in it.
#[test]
fn check_of_a_path_that_is_not_a_directory_exits_2() {
    let temp = tempfile::TempDir::new().expect("temp dir");
    let source = temp.path().join("Main.java");
    std::fs::write(&source, "class Main {}\n").expect("source written");
    let missing = temp.path().join("missing");
    for path in [&source, &missing] {
        let path = path.to_str().expect("UTF-8 temp path");
        for args in [
            &["check", "--project", path][..],
            &["check", "--project", path, "--watch"],
        ] {
            let (code, stderr) = run(args);
            assert_eq!(code, 2, "{args:?}: {stderr}");
            assert!(stderr.contains("is not a directory"), "{args:?}: {stderr}");
        }
    }
}

/// `--dump-cst` reads only `--file`, so the project path isn't checked.
#[test]
fn dump_cst_ignores_an_invalid_project_directory() {
    let temp = tempfile::TempDir::new().expect("temp dir");
    let source = temp.path().join("Main.java");
    std::fs::write(&source, "class Main {}\n").expect("source written");
    let missing = temp.path().join("missing");
    let (code, stderr) = run(&[
        "check",
        "--project",
        missing.to_str().expect("UTF-8 temp path"),
        "--dump-cst",
        "--file",
        source.to_str().expect("UTF-8 temp path"),
    ]);
    assert_eq!(code, 0, "{stderr}");
}

/// A panic no boundary catches, on any thread, exits 2, never Rust's 101.
#[test]
fn a_panic_on_any_thread_exits_2() {
    let (code, stderr) = run(&["panic-probe"]);
    assert_eq!(code, 2, "{stderr}");
    assert!(stderr.contains("panic-probe"), "{stderr}");
}

/// A panic an isolation boundary catches, like the per-file boundary of
/// `vlie check`, leaves the run going.
#[test]
fn a_caught_panic_does_not_end_the_run() {
    let (code, stderr) = run(&["panic-probe", "--caught"]);
    assert_eq!(code, 0, "{stderr}");
    assert!(stderr.contains("recovered: true"), "{stderr}");
}

#[test]
fn help_and_version_exit_0() {
    assert_eq!(run(&["--help"]).0, 0);
    assert_eq!(run(&["version"]).0, 0);
}
