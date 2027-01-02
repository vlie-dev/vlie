// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use vlie_test_mocks::xtask_external::ScriptedCalls;
use vlie_test_mocks::xtask_files::MemoryFiles;
use vlie_xtask_core::filesystem::ReadFileSystem;
use vlie_xtask_verify::{check_python, check_zed, contribution, license_headers, server_notices};

#[test]
fn python_classifies_tracked_paths_and_reads_only_executable_sources() {
    let paths = [
        "editors/sublime/plugin.py",
        "editors\\sublime\\test\\test_client.py",
        "tests/check-corpus/project/helper.py",
        "grammars/corpus/example.py",
        "tools/test-fixtures/sample.py",
        "crates/thing/testData/case.py",
        "tools/helper.PY",
        "tools/.py",
        "tools/source.sh",
        "tools/notebooks.md",
        ".github/workflows/editor-sublime.yml",
        "tools/third-party/script.sh",
        "",
    ];
    // Every eligible file yields a separate source response.
    let mut read = ScriptedCalls::new((0..3).map(|_| "python3 script".to_owned()));
    let report = check_python::inspect(paths, |path| read.call(path.to_owned()));
    assert_eq!(report.allowed, 2);
    assert_eq!(report.excluded, 4);
    assert_eq!(report.disallowed, ["tools/helper.PY"]);
    assert_eq!(
        read.calls(),
        ["tools/helper.PY", "tools/.py", "tools/source.sh"]
    );
    assert_eq!(
        report.calls,
        ["tools/helper.PY:1", "tools/.py:1", "tools/source.sh:1"]
    );
}

#[test]
fn python_shebang_only_at_first_line() {
    let mut fs = MemoryFiles::default();
    fs.insert(
        PathBuf::from("tools/run.sh"),
        b"#!/usr/bin/env python3\n# python3 example\n#! python3 example\n\
             run: mise run check-python\npython3.12 -V\n/usr/bin/python3 script\n"
            .to_vec(),
    );
    let report = check_python::inspect(["tools/run.sh", "tools/deleted.sh"], |path| {
        fs.read_text(Path::new(path)).ok()
    });
    assert_eq!(
        report.calls,
        ["tools/run.sh:1", "tools/run.sh:5", "tools/run.sh:6"]
    );
    assert!(report.disallowed.is_empty());
}

fn zed_documents() -> BTreeMap<&'static str, String> {
    BTreeMap::from([
        (
            "Cargo.toml",
            "[workspace.package]\nversion = '1.0.0'".to_owned(),
        ),
        (
            "editors/zed/Cargo.toml",
            "[package]\nversion = '1.0.0'".to_owned(),
        ),
        (
            "editors/zed/Cargo.lock",
            "[[package]]\nname = 'vlie-zed'\nversion = '1.0.0'".to_owned(),
        ),
        (
            "editors/zed/extension.toml",
            "version = '1.0.0'\n[grammars.java]\nrepository='r'\ncommit='a'".to_owned(),
        ),
        (
            "grammars/tree-sitter/pins.toml",
            "[grammars.java]\nrepository='r'\ncommit='a'".to_owned(),
        ),
    ])
}

fn zed_check(input: &BTreeMap<&str, String>) -> anyhow::Result<Vec<String>> {
    let mut fs = MemoryFiles::default();
    for (path, text) in input {
        fs.insert(PathBuf::from(*path), text.as_bytes().to_vec());
    }
    check_zed::inspect(Path::new(""), &fs)
}

#[test]
fn zed_compares_pinned_names_fields_and_all_three_versions() {
    let mut sources = zed_documents();
    assert_eq!(zed_check(&sources).unwrap(), Vec::<String>::new());
    sources.insert("editors/zed/extension.toml", "version='2'\n[grammars.java]\nrepository='different'\n[grammars.kotlin]\nrepository='r'\ncommit='a'".to_owned());
    sources.insert(
        "editors/zed/Cargo.toml",
        "[package]\nversion='3'".to_owned(),
    );
    sources.insert(
        "editors/zed/Cargo.lock",
        "[[package]]\nname='other'\nversion='4'".to_owned(),
    );
    assert_eq!(
        zed_check(&sources).unwrap(),
        [
            "[grammars.java] repository is 'different' in extension.toml but 'r' in pins.toml",
            "[grammars.java] commit is None in extension.toml but 'a' in pins.toml",
            "extension.toml's [grammars.kotlin] has no pin in pins.toml",
            "editors/zed/extension.toml version is '2', the server's is '1.0.0'",
            "editors/zed/Cargo.toml version is '3', the server's is '1.0.0'",
            "editors/zed/Cargo.lock version is None, the server's is '1.0.0'",
        ]
    );
}

#[test]
fn zed_rejects_missing_or_malformed_authoritative_documents() {
    let mut sources = zed_documents();
    for (path, text, expected) in [
        (
            "grammars/tree-sitter/pins.toml",
            "[other]",
            "pins.toml has no [grammars]",
        ),
        (
            "grammars/tree-sitter/pins.toml",
            "[grammars.java]\nrepository='r'",
            "has no commit",
        ),
        (
            "Cargo.toml",
            "[package]",
            "Cargo.toml has no workspace version",
        ),
        (
            "editors/zed/Cargo.lock",
            "[package]",
            "Cargo.lock has no packages",
        ),
        (
            "editors/zed/extension.toml",
            "[broken",
            "parsing editors/zed/extension.toml",
        ),
    ] {
        let old = sources.insert(path, text.to_owned()).unwrap();
        assert!(format!("{:#}", zed_check(&sources).unwrap_err()).contains(expected));
        sources.insert(path, old);
    }
    sources.remove("Cargo.toml");
    assert!(format!("{:#}", zed_check(&sources).unwrap_err()).contains("reading Cargo.toml"));
}

#[test]
fn contribution_checks_squash_title_length_body_and_closed_issue_trailers() {
    assert!(
        contribution::check_message(
            "test(tools): cover decisions",
            "Body.\n\nCloses #1\nRefs: #1, #2\nSigned-off-by: Example <example@example.invalid>",
            12
        )
        .is_empty()
    );
    let invalid =
        contribution::check_message("fix: missing scope.", "Closes #2\nRefs: #1\nExtra", 12);
    assert_eq!(invalid.len(), 3);
    assert!(invalid[0].contains("Conventional Commit"));
    assert!(invalid[1].contains("End the PR description"));
    assert!(invalid[2].contains("each closed issue"));
    let title = format!("test(tools): {}", "x".repeat(54));
    assert!(contribution::check_message(&title, "Body.\nRefs: #1", 1).is_empty());
    assert!(
        contribution::check_message(&title, "Body.\nRefs: #1", 10)[0].contains("72 characters")
    );
    assert!(
        contribution::check_message(
            "fix(tools): ok",
            &format!("{}\nRefs: #1", "é".repeat(320)),
            1
        )
        .is_empty()
    );
    assert!(
        contribution::check_message(
            "fix(tools): ok",
            &format!("{}\nRefs: #1", "é".repeat(321)),
            1
        )[0]
        .contains("1–320 characters")
    );
}

#[test]
fn license_header_preserves_original_notices_and_rejects_conflicts() {
    let header = license_headers::Header::for_path(Path::new("src/lib.rs")).unwrap();
    let original = b"// SPDX-FileCopyrightText: 2019 Original author\nfn f() {}\n";
    assert_eq!(
        header.update(original, None).unwrap(),
        [
            b"// SPDX-License-Identifier: Apache-2.0\n".as_slice(),
            original
        ]
        .concat()
    );
    let complete = b"/* SPDX-License-Identifier: Apache-2.0\n * SPDX-FileCopyrightText: 2019 Original author\n */\nfn f() {}\n";
    assert_eq!(header.update(complete, Some("2027 New")).unwrap(), complete);
    for (source, error) in [
        (
            b"/* SPDX-License-Identifier: MIT */\n".as_slice(),
            "existing license 'MIT'",
        ),
        (
            b"// SPDX-FileCopyrightText:  \n",
            "empty SPDX-FileCopyrightText",
        ),
        (
            b"// Copyright 2020 Someone\n",
            "attribution or license notice",
        ),
        (b"fn f() {}", "missing SPDX-FileCopyrightText"),
    ] {
        assert!(
            header
                .update(source, None)
                .unwrap_err()
                .to_string()
                .contains(error)
        );
    }
}

#[test]
fn license_header_keeps_bom_and_cr_only_script_preamble() {
    let header = license_headers::Header::for_path(Path::new("tools/run.sh")).unwrap();
    let source = b"\xef\xbb\xbf#!/bin/sh\recho yes\r";
    let expected = b"\xef\xbb\xbf#!/bin/sh\r# SPDX-FileCopyrightText: 2027 Team\r# SPDX-License-Identifier: Apache-2.0\r\recho yes\r";
    assert_eq!(header.update(source, Some("2027 Team")).unwrap(), expected);
}

#[test]
fn license_headers_skip_non_source_and_external_paths() {
    for path in [
        "tests/foo.rs",
        "grammars/corpus/a.kt",
        "src/fixtures/a.java",
        "tools/vendor/source.sh",
        "x.toml",
    ] {
        assert!(
            license_headers::Header::for_path(Path::new(path)).is_none(),
            "{path}"
        );
    }
    for path in [
        "a.rs",
        "a.java",
        "a.kts",
        "a.py",
        "a.lua",
        "a.el",
        ".githooks/pre-commit",
    ] {
        assert!(
            license_headers::Header::for_path(Path::new(path)).is_some(),
            "{path}"
        );
    }
}

#[test]
fn server_license_policy_matches_sets_and_exceptions_independent_of_order() {
    let deny = "[licenses]\nallow=['MIT', 'Apache-2.0']\n[[licenses.exceptions]]\ncrate='one'\nallow=['BSL-1.0', 'MIT']";
    let about = "accepted=['Apache-2.0', 'MIT']\n[one]\naccepted=['MIT', 'BSL-1.0']";
    assert!(server_notices::check_policy(&deny.parse().unwrap(), &about.parse().unwrap()).is_ok());
    let different = about.replace("BSL-1.0", "ISC");
    assert!(
        server_notices::check_policy(&deny.parse().unwrap(), &different.parse().unwrap())
            .unwrap_err()
            .to_string()
            .contains("must match")
    );
    let missing = "accepted=['Apache-2.0', 'MIT']";
    assert!(
        server_notices::check_policy(&deny.parse().unwrap(), &missing.parse().unwrap()).is_err()
    );
    let invalid = "accepted=['Apache-2.0', 2]";
    assert!(
        server_notices::check_policy(&deny.parse().unwrap(), &invalid.parse().unwrap())
            .unwrap_err()
            .to_string()
            .contains("not a string")
    );
}

#[test]
fn dependency_policy_verifies_complete_signed_same_repository_updates() {
    use serde_json::json;
    use vlie_xtask_verify::contribution::{DependencyPolicy, Update};

    let members = ["crates/tools/one".to_owned()];
    let configuration = "updates:\n  - package-ecosystem: cargo\n    directories: [/]\n  - package-ecosystem: github-actions\n    directories: [/.github/actions/*/]\n";
    let policy = DependencyPolicy::parse(configuration, &members).unwrap();
    assert!(
        DependencyPolicy::parse(
            "updates: [{package-ecosystem: unsupported, directories: ['/']}]",
            &members
        )
        .is_err()
    );
    let pr = json!({
        "user": { "login": "dependabot[bot]", "type": "Bot" },
        "state": "open", "commits": 1, "changed_files": 2,
        "head": { "sha": "sha", "repo": {"full_name": "owner/repo"} },
        "base": { "ref": "main", "repo": {"full_name": "owner/repo"} }
    });
    let commit = json!({
        "sha": "sha", "author": {"login": "dependabot[bot]"},
        "committer": {"login": "web-flow"},
        "commit": {"verification": {"verified": true}}
    });
    let files = [
        json!({"filename": "crates/tools/one/Cargo.toml", "status": "modified"}),
        json!({"filename": ".github/actions/setup/action.yml", "status": "modified"}),
    ];
    let verify =
        |pr: &serde_json::Value, commits: &[serde_json::Value], files: &[serde_json::Value]| {
            policy.verify(Update {
                repository: "owner/repo",
                pull_request: pr,
                commits,
                files,
            })
        };
    assert_eq!(
        verify(&pr, std::slice::from_ref(&commit), &files).unwrap(),
        [
            "crates/tools/one/Cargo.toml",
            ".github/actions/setup/action.yml"
        ]
    );
    assert!(
        verify(&pr, &[], &files)
            .unwrap_err()
            .to_string()
            .contains("reviewed head")
    );
    assert!(
        verify(&pr, std::slice::from_ref(&commit), &files[..1])
            .unwrap_err()
            .to_string()
            .contains("incomplete")
    );
    let mut unverified = commit.clone();
    unverified["commit"]["verification"]["verified"] = json!(false);
    assert!(
        verify(&pr, &[unverified], &files)
            .unwrap_err()
            .to_string()
            .contains("verified and signed")
    );
    let mut fork = pr.clone();
    fork["head"]["repo"]["full_name"] = json!("other/repo");
    assert!(
        verify(&fork, std::slice::from_ref(&commit), &files)
            .unwrap_err()
            .to_string()
            .contains("this repository")
    );
    let mut wrong = files;
    wrong[1]["status"] = json!("added");
    assert!(
        verify(&pr, std::slice::from_ref(&commit), &wrong)
            .unwrap_err()
            .to_string()
            .contains("outside the supported")
    );
    wrong[1]["status"] = json!("modified");
    wrong[1]["filename"] = json!(".github/actions/nested/path/action.yml");
    assert!(verify(&pr, &[commit], &wrong).is_err());
}
