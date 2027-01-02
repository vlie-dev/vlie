// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use clap::Parser;
use vlie_test_mocks::xtask_effects::{FileOperation, MemoryFileSystem};
use vlie_test_mocks::xtask_external::ScriptedCalls;
use vlie_xtask_core::filesystem::{ReadFileSystem, effects::FileSystem};
use vlie_xtask_verify::license_headers::{LicenseHeadersArgs, Report, check_with};

const COPYRIGHT: Option<&str> = Some("2026 Example Team");
const ORIGINAL: &[u8] = b"fn example() {}\n";
const REGULAR: &[u8] = b":000000 100644 0000000 abcd123 A\0lib.rs\0";
const ROOT: &str = "repo";

#[derive(Parser)]
struct Cli {
    #[command(flatten)]
    args: LicenseHeadersArgs,
}

type GitRequest = (PathBuf, Vec<OsString>);

fn invoke(
    fs: &mut MemoryFileSystem,
    args: &[&str],
    responses: Vec<anyhow::Result<Vec<u8>>>,
) -> (anyhow::Result<Report>, Vec<GitRequest>) {
    let mut script = ScriptedCalls::new(responses);
    let arguments = Cli::parse_from(std::iter::once("license-headers").chain(args.iter().copied()));
    let report = check_with(
        &arguments.args,
        Path::new("repo/crate"),
        2027,
        fs,
        |cwd, args| {
            script
                .call((
                    cwd.to_owned(),
                    args.iter().map(|arg| arg.to_os_string()).collect(),
                ))
                .expect("prescribed Git request")
        },
    );
    (report, script.calls().to_vec())
}

fn worktree(fs: &mut MemoryFileSystem, path: &str, args: &[&str]) -> Report {
    let (result, calls) = invoke(
        fs,
        args,
        vec![Ok(b"repo\n".to_vec()), Ok(format!("{path}\0").into_bytes())],
    );
    let report = result.unwrap();
    if report.status == 2 {
        assert!(calls.is_empty());
        assert!(report.usage_error.is_some());
    } else {
        assert_eq!(
            calls[0],
            (
                PathBuf::from("repo/crate"),
                ["rev-parse", "--show-toplevel"]
                    .map(OsString::from)
                    .to_vec()
            )
        );
        assert_eq!(
            calls[1],
            (
                PathBuf::from(ROOT),
                [
                    "ls-files",
                    "--cached",
                    "--others",
                    "--exclude-standard",
                    "-z"
                ]
                .map(OsString::from)
                .to_vec()
            )
        );
    }
    report
}

fn staged(fs: &mut MemoryFileSystem, raw: &[u8], contents: Option<&[u8]>) -> Report {
    let mut responses = vec![Ok(b"repo\n".to_vec()), Ok(raw.to_vec())];
    if let Some(contents) = contents {
        responses.push(Ok(contents.to_vec()));
    }
    let (result, calls) = invoke(fs, &["--staged"], responses);
    assert_eq!(
        calls[1],
        (
            PathBuf::from(ROOT),
            [
                "diff",
                "--cached",
                "--raw",
                "--no-renames",
                "--diff-filter=AMT",
                "-z"
            ]
            .map(OsString::from)
            .to_vec()
        )
    );
    if contents.is_some() {
        assert_eq!(
            calls[2],
            (
                PathBuf::from(ROOT),
                ["show", ":lib.rs"].map(OsString::from).to_vec()
            )
        );
    } else {
        assert_eq!(calls.len(), 2);
    }
    result.unwrap()
}

fn fixture_repository(path: &str, contents: &[u8]) -> MemoryFileSystem {
    let mut fs = MemoryFileSystem::default();
    fs.put_file(Path::new(ROOT).join(path), contents);
    fs
}

fn update(path: &str, contents: &[u8], copyright: Option<&str>) -> Vec<u8> {
    let mut fs = fixture_repository(path, contents);
    let report = match copyright {
        Some(copyright) => worktree(&mut fs, path, &["--apply", "--copyright", copyright]),
        None => worktree(&mut fs, path, &[]),
    };
    assert_eq!(report.status, 0, "{path}: {:?}", report.lines);
    fs.read_bytes(&Path::new(ROOT).join(path)).unwrap()
}

fn rejection(path: &str, contents: &[u8]) -> String {
    let mut fs = fixture_repository(path, contents);
    let report = worktree(&mut fs, path, &[]);
    assert_eq!(report.status, 1, "{path}: {:?}", report.lines);
    report.lines.join("\n")
}

#[test]
fn apply_and_staged_report_through_output_and_exit_status() {
    let mut fs = fixture_repository("lib.rs", ORIGINAL);
    let applied = worktree(&mut fs, "lib.rs", &["--apply"]);
    assert_eq!(applied.status, 0);
    assert_eq!(
        applied.lines,
        ["SPDX headers: 1 checked, 1 added, 0 errors."]
    );
    let path = Path::new("repo/lib.rs");
    let updated = fs.read_bytes(path).unwrap();
    assert!(String::from_utf8_lossy(&updated).contains("2027 Vlie Development Team\n"));
    let report = staged(&mut fs, REGULAR, Some(ORIGINAL));
    assert_eq!(report.status, 1);
    assert!(report.lines[0].contains("lib.rs: missing SPDX-FileCopyrightText"));
    assert_eq!(fs.read_bytes(path).unwrap(), updated);
    assert_eq!(staged(&mut fs, REGULAR, Some(&updated)).status, 0);
}

#[test]
fn a_copyright_notice_must_be_one_line_of_apply() {
    let mut fs = fixture_repository("lib.rs", ORIGINAL);
    let path = Path::new("repo/lib.rs");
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
        let args: Vec<_> = args.iter().map(String::as_str).collect();
        let (report, calls) = invoke(&mut fs, &args, Vec::new());
        let report = report.unwrap();
        assert_eq!(report.status, 2, "{args:?}");
        assert!(report.usage_error.unwrap().contains("single-line notice"));
        assert!(calls.is_empty());
        assert_eq!(fs.read_bytes(path).unwrap(), ORIGINAL);
    }
    let accepted = worktree(
        &mut fs,
        "lib.rs",
        &["--apply", "--copyright", " 2026 A\u{2028}"],
    );
    assert_eq!(accepted.status, 0);
    assert!(
        fs.read_text(path)
            .unwrap()
            .starts_with("// SPDX-FileCopyrightText: 2026 A\n")
    );
}

#[test]
fn preserves_script_header_and_line_endings() {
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
    for path in [
        "tests/recovery/A.java",
        "tools/test-fixtures/Box.java",
        "grammars/corpus/Modern.kt",
        "crates/plugin/vendor/lib.rs",
    ] {
        let mut fs = fixture_repository(path, b"unlicensed fixture\n");
        let report = worktree(&mut fs, path, &[]);
        assert_eq!(report.status, 0, "{path}: {:?}", report.lines);
        assert!(
            report.lines.join("\n").contains("0 checked"),
            "{path}: {:?}",
            report.lines
        );
    }
    let error = rejection("src/lib.rs", b"// SPDX-License-Identifier: MIT\n");
    assert!(error.contains("existing license 'MIT'"), "{error}");
}

#[test]
fn distinguishes_license_headers_from_comment_examples() {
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
    let mut fs = fixture_repository("lib.rs", ORIGINAL);
    let applied = worktree(
        &mut fs,
        "lib.rs",
        &["--apply", "--copyright", "2026 Vlie Development Team"],
    );
    assert_eq!(applied.status, 0);
    let updated = fs.read_bytes(Path::new("repo/lib.rs")).unwrap();
    let report = staged(&mut fs, REGULAR, Some(ORIGINAL));
    assert_eq!(report.status, 1);
    assert!(report.lines[0].contains("lib.rs: missing SPDX-FileCopyrightText"));
    assert_eq!(fs.read_bytes(Path::new("repo/lib.rs")).unwrap(), updated);
    let report = staged(&mut fs, REGULAR, Some(&updated));
    assert_eq!(report.status, 0);
    assert_eq!(
        report.lines,
        ["SPDX headers: 1 checked, 0 added, 0 errors."]
    );
}

#[test]
fn checks_a_staged_change_from_symlink_to_regular_source() {
    let mut fs = MemoryFileSystem::default();
    let symlink = b":000000 120000 0000000 abcd123 A\0lib.rs\0";
    let report = staged(&mut fs, symlink, None);
    assert_eq!(report.status, 0);
    assert!(report.lines[0].contains("0 checked"));
    let changed = b":120000 100644 abcd123 dcba123 T\0lib.rs\0";
    let report = staged(&mut fs, changed, Some(ORIGINAL));
    assert_eq!(report.status, 1);
    assert!(report.lines[0].contains("lib.rs: missing SPDX-FileCopyrightText"));
}

#[test]
fn unreadable_or_unwritable_regular_sources_are_reported_while_worktree_skips_links_and_deletions()
{
    let mut fs = MemoryFileSystem::default();
    for name in ["meta.rs", "read.rs", "write.rs", "good.rs"] {
        fs.put_file(Path::new(ROOT).join(name), ORIGINAL);
    }
    fs.put_symlink("repo/link.rs", "good.rs");
    fs.set_failure(
        FileOperation::Metadata,
        "repo/meta.rs",
        std::io::ErrorKind::PermissionDenied,
    );
    fs.set_failure(
        FileOperation::Read,
        "repo/read.rs",
        std::io::ErrorKind::PermissionDenied,
    );
    fs.set_failure(
        FileOperation::Write,
        "repo/write.rs",
        std::io::ErrorKind::PermissionDenied,
    );
    let paths = b"meta.rs\0read.rs\0write.rs\0good.rs\0link.rs\0deleted.rs\0good.rs\0";
    let (report, _) = invoke(
        &mut fs,
        &["--apply"],
        vec![Ok(b"repo\n".to_vec()), Ok(paths.to_vec())],
    );
    let report = report.unwrap();
    assert_eq!(report.status, 1);
    for name in ["meta.rs", "read.rs", "write.rs"] {
        assert!(report.lines.iter().any(|line| line.starts_with(name)));
    }
    assert_eq!(
        report.lines.last().unwrap(),
        "SPDX headers: 4 checked, 1 added, 3 errors."
    );
    assert!(
        fs.read_text(Path::new("repo/good.rs"))
            .unwrap()
            .contains("SPDX-License-Identifier")
    );
    assert_eq!(fs.read_bytes(Path::new("repo/write.rs")).unwrap(), ORIGINAL);
}

#[test]
fn invalid_git_index_records_fail_before_any_blob_is_read() {
    let mut fs = MemoryFileSystem::default();
    for raw in [
        b"unterminated".as_slice(),
        b":100644 100755 f f M\0",
        b"bad\0lib.rs\0",
        b":100644\0lib.rs\0",
        b":100644 100755 f f M\0\0",
    ] {
        let (report, calls) = invoke(
            &mut fs,
            &["--staged"],
            vec![Ok(b"repo\n".to_vec()), Ok(raw.to_vec())],
        );
        assert!(report.is_err(), "{raw:?}");
        assert_eq!(calls.len(), 2);
    }
    let (report, calls) = invoke(&mut fs, &[], vec![Ok(Vec::new())]);
    assert!(report.is_err());
    assert_eq!(calls.len(), 1);
}

#[test]
fn a_missing_license_with_existing_copyright_has_an_actionable_report() {
    let source = b"// SPDX-FileCopyrightText: 2019 Author\n";
    let mut fs = fixture_repository("src/lib.rs", source);
    let report = worktree(&mut fs, "src/lib.rs", &[]);
    assert_eq!(report.status, 1);
    assert_eq!(
        report.lines,
        [
            "src/lib.rs: missing SPDX-License-Identifier: Apache-2.0",
            "SPDX headers: 1 checked, 0 added, 1 errors.",
            "Run `mise run add-license-headers` and stage the updated files before committing."
        ]
    );
    assert_eq!(fs.read_bytes(Path::new("repo/src/lib.rs")).unwrap(), source);
}

#[test]
fn git_worktree_root_handles_platform_line_endings() {
    let mut fs = MemoryFileSystem::default();
    let root = if cfg!(windows) { "repo" } else { "repo\r" };
    fs.put_file(Path::new(root).join("lib.rs"), ORIGINAL);
    let (report, calls) = invoke(
        &mut fs,
        &["--apply"],
        vec![Ok(b"repo\r\n".to_vec()), Ok(b"lib.rs\0".to_vec())],
    );
    assert_eq!(report.unwrap().status, 0);
    assert_eq!(calls[1].0, PathBuf::from(root));
    assert!(
        fs.read_text(&Path::new(root).join("lib.rs"))
            .unwrap()
            .contains("SPDX-License-Identifier")
    );
}
