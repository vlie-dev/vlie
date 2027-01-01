// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `xtask license-headers` as a contributor and the pre-commit hook run it.

use super::xtask;
use std::path::Path;
use std::process::{Command, Output};

fn git(repo: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(repo)
        .output()
        .expect("git runs");
    assert!(output.status.success(), "git {args:?}: {output:?}");
}

/// A repository with one staged source file that has no header.
fn repository() -> tempfile::TempDir {
    let repo = tempfile::tempdir().expect("a scratch directory");
    git(repo.path(), &["init", "-q"]);
    git(repo.path(), &["config", "core.fsmonitor", "false"]);
    std::fs::write(repo.path().join("lib.rs"), "fn example() {}\n").expect("a source file");
    git(repo.path(), &["add", "lib.rs"]);
    repo
}

fn license_headers(repo: &Path, args: &[&str]) -> Output {
    Command::new(xtask())
        .arg("license-headers")
        .args(args)
        .current_dir(repo)
        .output()
        .expect("xtask runs")
}

fn source(repo: &Path) -> String {
    std::fs::read_to_string(repo.join("lib.rs")).expect("the source file")
}

#[test]
fn apply_and_staged_report_through_output_and_exit_status() {
    let repo = repository();
    let applied = license_headers(repo.path(), &["--apply"]);
    assert_eq!(applied.status.code(), Some(0), "{applied:?}");
    assert!(source(repo.path()).contains(" Vlie Development Team\n"));

    let staged = license_headers(repo.path(), &["--staged"]);
    assert_eq!(staged.status.code(), Some(1), "{staged:?}");
    let report = String::from_utf8(staged.stdout).unwrap();
    assert!(
        report.contains("lib.rs: missing SPDX-FileCopyrightText"),
        "{report}"
    );

    git(repo.path(), &["add", "lib.rs"]);
    let staged = license_headers(repo.path(), &["--staged"]);
    assert_eq!(staged.status.code(), Some(0), "{staged:?}");
}

#[test]
fn a_copyright_notice_must_be_one_line_of_apply() {
    let repo = repository();
    let original = source(repo.path());
    let mut rejected: Vec<Vec<String>> = ["", "  \t", "2026 A\n", "2026 A\r"]
        .iter()
        .map(|notice| vec!["--apply".into(), "--copyright".into(), (*notice).into()])
        .collect();
    for separator in [
        '\n', '\r', '\x0b', '\x0c', '\x1c', '\x1d', '\x1e', '\u{85}', '\u{2028}', '\u{2029}',
    ] {
        rejected.push(vec![
            "--apply".into(),
            "--copyright".into(),
            format!("2026 A{separator}2026 B"),
        ]);
    }
    rejected.push(vec!["--copyright".into(), "2026 A".into()]);
    for args in rejected {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let output = license_headers(repo.path(), &args);
        assert_eq!(output.status.code(), Some(2), "{args:?}: {output:?}");
        assert_eq!(source(repo.path()), original, "{args:?}");
    }

    // A trailing separator ends the one line, and is trimmed away.
    let accepted = license_headers(repo.path(), &["--apply", "--copyright", " 2026 A\u{2028}"]);
    assert_eq!(accepted.status.code(), Some(0), "{accepted:?}");
    assert!(source(repo.path()).starts_with("// SPDX-FileCopyrightText: 2026 A\n"));
}

const COPYRIGHT: Option<&str> = Some("2026 Example Team");
const PUBLIC_CHILD: &str = "VLIE_LICENSE_PUBLIC_CHILD";
const PUBLIC_RESULT: &str = "VLIE_LICENSE_PUBLIC_RESULT=";

fn public_child() -> bool {
    use clap::Parser;
    use std::io::Write as _;
    use std::process::ExitCode;
    use vlie_xtask_verify::license_headers::{self, LicenseHeadersArgs};

    let Some(arguments) = std::env::var_os(PUBLIC_CHILD) else {
        return false;
    };
    let arguments: Vec<String> = serde_json::from_str(&arguments.to_string_lossy()).unwrap();
    #[derive(Parser)]
    struct Cli {
        #[command(flatten)]
        args: LicenseHeadersArgs,
    }
    let result = license_headers::run(&Cli::parse_from(arguments).args).unwrap();
    let code = [0, 1, 2]
        .into_iter()
        .find(|code| result == ExitCode::from(*code))
        .unwrap();
    writeln!(std::io::stdout(), "{PUBLIC_RESULT}{code}").unwrap();
    true
}

fn public_license(repo: &Path, args: &[&str]) -> (u8, String) {
    let test = std::thread::current();
    let name = test.name().unwrap();
    let arguments: Vec<_> = std::iter::once("license-headers")
        .chain(args.iter().copied())
        .collect();
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--nocapture"])
        .env(PUBLIC_CHILD, serde_json::to_string(&arguments).unwrap())
        .current_dir(repo)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    let result = stdout
        .lines()
        .find_map(|line| line.strip_prefix(PUBLIC_RESULT))
        .unwrap();
    (result.parse().unwrap(), stdout)
}

fn fixture_repository(path: &str, contents: &[u8]) -> tempfile::TempDir {
    let repo = tempfile::tempdir().unwrap();
    git(repo.path(), &["init", "-q"]);
    git(repo.path(), &["config", "core.fsmonitor", "false"]);
    let source = repo.path().join(path);
    std::fs::create_dir_all(source.parent().unwrap()).unwrap();
    std::fs::write(&source, contents).unwrap();
    git(repo.path(), &["add", path]);
    repo
}

fn update(path: &str, contents: &[u8], copyright: Option<&str>) -> Vec<u8> {
    let repo = fixture_repository(path, contents);
    let (code, output) = match copyright {
        Some(copyright) => public_license(repo.path(), &["--apply", "--copyright", copyright]),
        None => public_license(repo.path(), &[]),
    };
    assert_eq!(code, 0, "{path}: {output}");
    std::fs::read(repo.path().join(path)).unwrap()
}

fn rejection(path: &str, contents: &[u8]) -> String {
    let repo = fixture_repository(path, contents);
    let (code, output) = public_license(repo.path(), &[]);
    assert_eq!(code, 1, "{path}: {output}");
    output
}

#[test]
fn preserves_script_header_and_line_endings() {
    if public_child() {
        return;
    }
    let source = b"#!/usr/bin/env python3\r\n# coding: utf-8\r\nprint(1)\r\n";
    let result = update("tools/example.py", source, COPYRIGHT);
    assert_eq!(
        result,
        b"#!/usr/bin/env python3\r\n# coding: utf-8\r\n\
          # SPDX-FileCopyrightText: 2026 Example Team\r\n\
          # SPDX-License-Identifier: Apache-2.0\r\n\r\nprint(1)\r\n"
    );
    assert_eq!(update("tools/example.py", &result, None), result);
}

#[test]
fn preserves_rust_inner_attributes_and_emacs_file_header() {
    if public_child() {
        return;
    }
    assert_eq!(
        update("src/lib.rs", b"#![no_std]\n", COPYRIGHT),
        b"// SPDX-FileCopyrightText: 2026 Example Team\n\
          // SPDX-License-Identifier: Apache-2.0\n\n#![no_std]\n"
    );
    assert_eq!(
        update(
            "vlie.el",
            b";;; vlie.el --- Vlie -*- lexical-binding: t -*-\n",
            COPYRIGHT
        ),
        b";;; vlie.el --- Vlie -*- lexical-binding: t -*-\n\
          ;; SPDX-FileCopyrightText: 2026 Example Team\n\
          ;; SPDX-License-Identifier: Apache-2.0\n"
    );
}

#[test]
fn excludes_fixtures_and_rejects_conflicting_identifiers() {
    if public_child() {
        return;
    }
    for path in [
        "tests/recovery/A.java",
        "tools/test-fixtures/Box.java",
        "grammars/corpus/Modern.kt",
        "crates/plugin/vendor/lib.rs",
    ] {
        let repo = fixture_repository(path, b"unlicensed fixture\n");
        let (code, output) = public_license(repo.path(), &[]);
        assert_eq!(code, 0, "{path}: {output}");
        assert!(output.contains("0 checked"), "{path}: {output}");
    }
    let error = rejection("src/lib.rs", b"// SPDX-License-Identifier: MIT\n");
    assert!(error.contains("existing license 'MIT'"), "{error}");
}

#[test]
fn distinguishes_license_headers_from_comment_examples() {
    if public_child() {
        return;
    }
    let example = b"// Example: SPDX-License-Identifier: Apache-2.0\nint x;\n";
    let mut expected = b"// SPDX-FileCopyrightText: 2026 Example Team\n\
                         // SPDX-License-Identifier: Apache-2.0\n\n"
        .to_vec();
    expected.extend_from_slice(example);
    assert_eq!(update("src/fault.c", example, COPYRIGHT), expected);
    let apache = b"/*\n * SPDX-FileCopyrightText: 2019 Original author\n \
                   * SPDX-License-Identifier: Apache-2.0\n */\nint x;\n";
    assert_eq!(update("src/fault.c", apache, None), apache);
    assert_eq!(update("src/fault.c", apache, COPYRIGHT), apache);
    let error = rejection(
        "src/fault.c",
        b"/* SPDX-License-Identifier: MIT */\nint x;\n",
    );
    assert!(error.contains("existing license 'MIT'"), "{error}");
    let error = rejection("src/fault.c", b"/* Copyright 2019 Example */\nint x;\n");
    assert!(
        error.contains("attribution or license notice needs review"),
        "{error}"
    );
    let error = rejection("plugin.lua", b"--[=[\nSPDX-License-Identifier: MIT\n]=]\n");
    assert!(error.contains("existing license 'MIT'"), "{error}");
}

#[test]
fn completes_an_existing_spdx_header_without_replacing_notices() {
    if public_child() {
        return;
    }
    let license = b"// SPDX-License-Identifier: Apache-2.0\n";
    let original = b"// SPDX-FileCopyrightText: 2019 Original author\n";
    let error = rejection("src/lib.rs", license);
    assert!(error.contains("missing SPDX-FileCopyrightText"), "{error}");
    assert_eq!(
        update("src/lib.rs", license, COPYRIGHT),
        [
            b"// SPDX-FileCopyrightText: 2026 Example Team\n".as_slice(),
            license
        ]
        .concat()
    );
    assert_eq!(
        update("src/lib.rs", original, COPYRIGHT),
        [license.as_slice(), original].concat()
    );
}

#[test]
fn checks_the_staged_blob_without_mutating_the_index() {
    if public_child() {
        return;
    }
    let repo = fixture_repository("lib.rs", b"fn example() {}\n");
    let source = repo.path().join("lib.rs");
    let (code, output) = public_license(
        repo.path(),
        &["--apply", "--copyright", "2026 Vlie Development Team"],
    );
    assert_eq!(code, 0, "{output}");
    assert!(
        std::fs::read_to_string(&source)
            .unwrap()
            .contains(" Vlie Development Team\n")
    );
    let (code, output) = public_license(repo.path(), &["--staged"]);
    assert_eq!(code, 1, "{output}");
    assert!(
        output.contains("lib.rs: missing SPDX-FileCopyrightText"),
        "{output}"
    );
    git(repo.path(), &["add", "lib.rs"]);
    let (code, output) = public_license(repo.path(), &["--staged"]);
    assert_eq!(code, 0, "{output}");
}

#[test]
fn checks_a_staged_change_from_symlink_to_regular_source() {
    if public_child() {
        return;
    }
    let repo = tempfile::tempdir().unwrap();
    git(repo.path(), &["init", "-q"]);
    git(repo.path(), &["config", "core.fsmonitor", "false"]);
    std::fs::write(repo.path().join("target"), "target.rs").unwrap();
    let target = Command::new("git")
        .args(["hash-object", "-w", "target"])
        .current_dir(repo.path())
        .output()
        .unwrap();
    assert!(target.status.success(), "{target:?}");
    let target = String::from_utf8(target.stdout).unwrap();
    let target = target.trim();
    std::fs::remove_file(repo.path().join("target")).unwrap();
    let entry = format!("120000,{target},lib.rs");
    git(
        repo.path(),
        &["update-index", "--add", "--cacheinfo", &entry],
    );
    let (code, output) = public_license(repo.path(), &["--staged"]);
    assert_eq!(code, 0, "{output}");
    assert!(output.contains("0 checked"), "{output}");
    git(
        repo.path(),
        &[
            "-c",
            "core.hooksPath=.no-hooks",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "symlink fixture",
        ],
    );
    std::fs::write(repo.path().join("lib.rs"), "fn example() {}\n").unwrap();
    git(repo.path(), &["add", "lib.rs"]);
    let (code, output) = public_license(repo.path(), &["--staged"]);
    assert_eq!(code, 1, "{output}");
    assert!(
        output.contains("lib.rs: missing SPDX-FileCopyrightText"),
        "{output}"
    );
}
