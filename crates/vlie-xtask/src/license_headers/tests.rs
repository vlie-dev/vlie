// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use std::process::Command;

use super::header::{change, comment_for};
use super::{Source, check, year_of};

const COPYRIGHT: Option<&str> = Some("2026 Example Team");

fn update(path: &str, contents: &[u8], comment: &[u8], copyright: Option<&str>) -> Vec<u8> {
    change(Path::new(path), contents, comment, copyright).unwrap()
}

fn rejection(path: &str, contents: &[u8], comment: &[u8]) -> String {
    change(Path::new(path), contents, comment, None)
        .unwrap_err()
        .to_string()
}

#[test]
fn preserves_script_header_and_line_endings() {
    let source = b"#!/usr/bin/env python3\r\n# coding: utf-8\r\nprint(1)\r\n";
    let result = update("tools/example.py", source, b"#", COPYRIGHT);
    assert_eq!(
        result,
        b"#!/usr/bin/env python3\r\n# coding: utf-8\r\n\
          # SPDX-FileCopyrightText: 2026 Example Team\r\n\
          # SPDX-License-Identifier: Apache-2.0\r\n\r\nprint(1)\r\n"
    );
    assert_eq!(update("tools/example.py", &result, b"#", None), result);
}

#[test]
fn preserves_rust_inner_attributes_and_emacs_file_header() {
    assert_eq!(
        update("src/lib.rs", b"#![no_std]\n", b"//", COPYRIGHT),
        b"// SPDX-FileCopyrightText: 2026 Example Team\n\
          // SPDX-License-Identifier: Apache-2.0\n\n#![no_std]\n"
    );
    assert_eq!(
        update(
            "vlie.el",
            b";;; vlie.el --- Vlie -*- lexical-binding: t -*-\n",
            b";;",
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
        assert_eq!(comment_for(Path::new(path)), None, "{path}");
    }
    let error = rejection("src/lib.rs", b"// SPDX-License-Identifier: MIT\n", b"//");
    assert!(error.contains("existing license 'MIT'"), "{error}");
}

#[test]
fn distinguishes_license_headers_from_comment_examples() {
    let example = b"// Example: SPDX-License-Identifier: Apache-2.0\nint x;\n";
    let mut expected = b"// SPDX-FileCopyrightText: 2026 Example Team\n\
                         // SPDX-License-Identifier: Apache-2.0\n\n"
        .to_vec();
    expected.extend_from_slice(example);
    assert_eq!(update("src/fault.c", example, b"//", COPYRIGHT), expected);
    let apache = b"/*\n * SPDX-FileCopyrightText: 2019 Original author\n \
                   * SPDX-License-Identifier: Apache-2.0\n */\nint x;\n";
    assert_eq!(update("src/fault.c", apache, b"//", None), apache);
    assert_eq!(update("src/fault.c", apache, b"//", COPYRIGHT), apache);
    let error = rejection(
        "src/fault.c",
        b"/* SPDX-License-Identifier: MIT */\nint x;\n",
        b"//",
    );
    assert!(error.contains("existing license 'MIT'"), "{error}");
    let error = rejection(
        "src/fault.c",
        b"/* Copyright 2019 Example */\nint x;\n",
        b"//",
    );
    assert!(
        error.contains("attribution or license notice needs review"),
        "{error}"
    );
    let error = rejection(
        "plugin.lua",
        b"--[=[\nSPDX-License-Identifier: MIT\n]=]\n",
        b"--",
    );
    assert!(error.contains("existing license 'MIT'"), "{error}");
}

#[test]
fn completes_an_existing_spdx_header_without_replacing_notices() {
    let license = b"// SPDX-License-Identifier: Apache-2.0\n";
    let original = b"// SPDX-FileCopyrightText: 2019 Original author\n";
    let error = rejection("src/lib.rs", license, b"//");
    assert!(error.contains("missing SPDX-FileCopyrightText"), "{error}");
    assert_eq!(
        update("src/lib.rs", license, b"//", COPYRIGHT),
        [
            b"// SPDX-FileCopyrightText: 2026 Example Team\n".as_slice(),
            license
        ]
        .concat()
    );
    assert_eq!(
        update("src/lib.rs", original, b"//", COPYRIGHT),
        [license.as_slice(), original].concat()
    );
}

fn git(repo: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(args)
        .current_dir(repo)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn repository() -> tempfile::TempDir {
    let repo = tempfile::tempdir().unwrap();
    git(repo.path(), &["init", "-q"]);
    git(repo.path(), &["config", "core.fsmonitor", "false"]);
    repo
}

#[test]
fn checks_the_staged_blob_without_mutating_the_index() {
    let repo = repository();
    let source = repo.path().join("lib.rs");
    std::fs::write(&source, "fn example() {}\n").unwrap();
    git(repo.path(), &["add", "lib.rs"]);
    let applied = check(
        repo.path(),
        Source::Worktree,
        Some("2026 Vlie Development Team"),
    )
    .unwrap();
    assert!(!applied.failed);
    assert!(
        std::fs::read_to_string(&source)
            .unwrap()
            .contains(" Vlie Development Team\n")
    );
    let staged = check(repo.path(), Source::Staged, None).unwrap();
    assert!(staged.failed);
    assert!(
        staged.lines[0].contains("lib.rs: missing SPDX-FileCopyrightText"),
        "{:?}",
        staged.lines
    );
    git(repo.path(), &["add", "lib.rs"]);
    assert!(!check(repo.path(), Source::Staged, None).unwrap().failed);
}

#[test]
fn checks_a_staged_change_from_symlink_to_regular_source() {
    let repo = repository();
    std::fs::write(repo.path().join("target"), "target.rs").unwrap();
    let target = git(repo.path(), &["hash-object", "-w", "target"]);
    std::fs::remove_file(repo.path().join("target")).unwrap();
    let entry = format!("120000,{target},lib.rs");
    git(
        repo.path(),
        &["update-index", "--add", "--cacheinfo", &entry],
    );
    let result = check(repo.path(), Source::Staged, None).unwrap();
    assert!(!result.failed);
    assert!(result.lines[0].contains("0 checked"), "{:?}", result.lines);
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
    let result = check(repo.path(), Source::Staged, None).unwrap();
    assert!(result.failed);
    assert!(
        result.lines[0].contains("lib.rs: missing SPDX-FileCopyrightText"),
        "{:?}",
        result.lines
    );
}

#[test]
fn counts_utc_years_across_leap_days() {
    assert_eq!(year_of(0), 1970);
    assert_eq!(year_of(10_956), 1999);
    assert_eq!(year_of(10_957), 2000);
    assert_eq!(year_of(11_323), 2001);
}
