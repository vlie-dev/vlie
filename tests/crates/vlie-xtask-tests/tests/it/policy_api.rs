// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public verification commands and their policy diagnostics.

use std::io::Write as _;
use std::path::Path;
use std::process::{Command, ExitCode};

use clap::{Parser, Subcommand};
use vlie_xtask_verify::{check_python, check_zed};

#[derive(Parser)]
struct Cli {
    #[command(subcommand)]
    command: Policy,
}

#[derive(Subcommand)]
enum Policy {
    CheckZed(check_zed::CheckZedArgs),
    CheckPython(check_python::CheckPythonArgs),
}

const CHILD: &str = "VLIE_PUBLIC_POLICY_CHILD";
const RESULT: &str = "VLIE_PUBLIC_POLICY_RESULT=";

fn public_child() -> bool {
    let Some(arguments) = std::env::var_os(CHILD) else {
        return false;
    };
    let arguments: Vec<String> = serde_json::from_str(&arguments.to_string_lossy()).unwrap();
    let result = match Cli::parse_from(arguments).command {
        Policy::CheckZed(args) => check_zed::run(args),
        Policy::CheckPython(args) => check_python::run(&args),
    }
    .unwrap();
    writeln!(std::io::stdout(), "{RESULT}{}", result == ExitCode::SUCCESS).unwrap();
    true
}

fn run_policy(command: &str, root: &Path) -> (bool, String, String) {
    let test = std::thread::current();
    let name = test.name().unwrap();
    let arguments = ["policy", command, "--root", root.to_str().unwrap()];
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--nocapture"])
        .env(CHILD, serde_json::to_string(&arguments).unwrap())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    let success = stdout
        .lines()
        .find_map(|line| line.strip_prefix(RESULT))
        .unwrap()
        .parse()
        .unwrap();
    (success, stdout, stderr)
}

mod check_zed_public {
    use super::{Path, public_child, run_policy};
    use std::path::PathBuf;

    const FILES: [&str; 5] = [
        "Cargo.toml",
        "grammars/tree-sitter/pins.toml",
        "editors/zed/extension.toml",
        "editors/zed/Cargo.toml",
        "editors/zed/Cargo.lock",
    ];

    fn repository() -> PathBuf {
        crate::support::repo_root().unwrap()
    }

    /// The server's version, which the extension files repeat.
    fn version() -> String {
        let workspace: toml::Table =
            toml::from_str(&std::fs::read_to_string(repository().join("Cargo.toml")).unwrap())
                .unwrap();
        workspace["workspace"]["package"]["version"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    /// A scratch repository holding just the files the check reads.
    fn copy() -> tempfile::TempDir {
        let scratch = tempfile::tempdir().unwrap();
        for name in FILES {
            let to = scratch.path().join(name);
            std::fs::create_dir_all(to.parent().unwrap()).unwrap();
            std::fs::copy(repository().join(name), to).unwrap();
        }
        scratch
    }

    fn problems(root: &Path) -> Vec<String> {
        let (success, _, stderr) = run_policy("check-zed", root);
        let messages: Vec<_> = stderr
            .lines()
            .filter_map(|line| line.strip_prefix("error: "))
            .map(str::to_owned)
            .collect();
        assert_eq!(success, messages.is_empty(), "{stderr}");
        messages
    }

    fn edit(scratch: &Path, name: &str, old: &str, new: &str) {
        let path = scratch.join(name);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains(old), "{name}: {old}");
        std::fs::write(path, text.replacen(old, new, 1)).unwrap();
    }

    #[test]
    fn the_repository_agrees() {
        if public_child() {
            return;
        }
        assert_eq!(problems(&repository()), Vec::<String>::new());
    }

    #[test]
    fn a_moved_commit_fails() {
        if public_child() {
            return;
        }
        let scratch = copy();
        edit(
            scratch.path(),
            "grammars/tree-sitter/pins.toml",
            "d6af96d2",
            "00000000",
        );
        let found = problems(scratch.path());
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("[grammars.kotlin] commit"), "{found:?}");
    }

    #[test]
    fn a_moved_repository_fails() {
        if public_child() {
            return;
        }
        let scratch = copy();
        edit(
            scratch.path(),
            "editors/zed/extension.toml",
            "https://github.com/fwcd/tree-sitter-kotlin",
            "https://example.com/tree-sitter-kotlin",
        );
        let found = problems(scratch.path());
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(
            found[0].contains("[grammars.kotlin] repository"),
            "{found:?}"
        );
    }

    #[test]
    fn a_missing_pinned_grammar_fails() {
        if public_child() {
            return;
        }
        let scratch = copy();
        let path = scratch.path().join("editors/zed/extension.toml");
        let text = std::fs::read_to_string(&path).unwrap();
        let without_kotlin = text.split("[grammars.kotlin]").next().unwrap();
        std::fs::write(path, without_kotlin).unwrap();
        let found = problems(scratch.path());
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("no [grammars.kotlin]"), "{found:?}");
    }

    #[test]
    fn an_unpinned_grammar_fails() {
        if public_child() {
            return;
        }
        let scratch = copy();
        let path = scratch.path().join("editors/zed/extension.toml");
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::write(
            path,
            format!("{text}\n[grammars.scala]\nrepository = \"x\"\ncommit = \"y\"\n"),
        )
        .unwrap();
        let found = problems(scratch.path());
        assert!(found[0].contains("no pin"), "{found:?}");
    }

    #[test]
    fn a_version_skew_fails() {
        if public_child() {
            return;
        }
        let scratch = copy();
        let current = format!("version = \"{}\"", version());
        for (name, skewed) in [
            ("editors/zed/extension.toml", "version = \"9.9.8\""),
            ("editors/zed/Cargo.toml", "version = \"9.9.9\""),
        ] {
            edit(scratch.path(), name, &current, skewed);
        }
        assert_eq!(problems(scratch.path()).len(), 2);
    }

    #[test]
    fn a_stale_lockfile_fails() {
        if public_child() {
            return;
        }
        let scratch = copy();
        edit(
            scratch.path(),
            "editors/zed/Cargo.lock",
            &format!("name = \"vlie-zed\"\nversion = \"{}\"", version()),
            "name = \"vlie-zed\"\nversion = \"0.0.0\"",
        );
        let found = problems(scratch.path());
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("Cargo.lock"), "{found:?}");
    }

    #[test]
    fn each_language_offers_the_sync_task() {
        if public_child() {
            return;
        }
        for language in ["java", "kotlin"] {
            let path = repository()
                .join("editors/zed/languages")
                .join(language)
                .join("tasks.json");
            let tasks: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
            let tasks = tasks.as_array().unwrap();
            assert_eq!(tasks.len(), 1);
            assert_eq!(tasks[0]["label"], "Vlie: sync project");
            assert_eq!(tasks[0]["command"], "vlie");
            assert_eq!(tasks[0]["args"], serde_json::json!(["sync"]));
            assert_eq!(tasks[0]["cwd"], "$ZED_WORKTREE_ROOT");
        }
    }
}

mod check_python_public {
    use super::{public_child, run_policy};
    use anyhow::Result;
    use std::fs;
    use vlie_xtask_core::workspace::git;

    const PYTHON_WORKFLOW: &str = ".github/workflows/editor-sublime.yml";

    fn fixture<const N: usize>(paths: [&str; N]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        git(root, ["init", "-q"]).unwrap();
        for path in paths {
            let file = root.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, "# fixture\n").unwrap();
            git(root, ["add", path]).unwrap();
        }
        dir
    }

    fn calls(path: &str, text: &str) -> Vec<usize> {
        let repo = fixture([path]);
        fs::write(repo.path().join(path), text).unwrap();
        let (success, _, stderr) = run_policy("check-python", repo.path());
        let prefix = format!("error: Python is called outside the Sublime Text checks: {path}:");
        let lines: Vec<_> = stderr
            .lines()
            .filter_map(|line| line.strip_prefix(&prefix))
            .map(|line| line.parse().unwrap())
            .collect();
        assert_eq!(success, lines.is_empty(), "{stderr}");
        lines
    }

    #[test]
    fn allows_documented_sublime_files_and_ignores_non_python() {
        if public_child() {
            return;
        }
        let repo = fixture([
            "Cargo.toml",
            "editors/sublime/plugin.py",
            "editors/sublime/test/test_client.py",
            "tools/install-bolt.sh",
            "crates/vlie-xtask/src/main.rs",
        ]);
        let (success, stdout, stderr) = run_policy("check-python", repo.path());
        assert!(success, "{stderr}");
        assert!(
            stdout.contains("2 allowed, 0 excluded (corpus/test data), 0 disallowed."),
            "{stdout}"
        );
    }

    #[test]
    fn excludes_corpus_and_test_data_python_files() {
        if public_child() {
            return;
        }
        let repo = fixture([
            "tests/check-corpus/project/helper.py",
            "tests/fixtures/sample.py",
            "grammars/corpus/example.py",
            "crates/vlie-foo/tests/fixtures/snippet.py",
            "tools/test-fixtures/sample.py",
            "crates/vlie-bar/testdata/case.py",
            "crates/vlie-baz/testData/case.py",
        ]);
        let (success, stdout, stderr) = run_policy("check-python", repo.path());
        assert!(success, "{stderr}");
        assert!(
            stdout.contains("0 allowed, 7 excluded (corpus/test data), 0 disallowed."),
            "{stdout}"
        );
    }

    #[test]
    fn refuses_disallowed_python_files_including_uppercase_extension() {
        if public_child() {
            return;
        }
        let repo = fixture([
            "editors/sublime/plugin.py",
            "tools/helper.py",
            "editors/vscode/scripts/gen.py",
            "editors/sublime/extra.py",
            "scripts/BUILD.PY",
        ]);
        let (success, stdout, stderr) = run_policy("check-python", repo.path());
        assert!(!success, "{stderr}");
        assert!(
            stdout.contains("1 allowed, 0 excluded (corpus/test data), 4 disallowed."),
            "{stdout}"
        );
        let disallowed: Vec<_> = stderr
            .lines()
            .filter_map(|line| line.strip_prefix("error: tracked Python file is not allowed: "))
            .collect();
        assert_eq!(
            disallowed,
            vec![
                "editors/sublime/extra.py",
                "editors/vscode/scripts/gen.py",
                "scripts/BUILD.PY",
                "tools/helper.py",
            ]
        );
    }

    #[test]
    fn finds_calls_of_python_and_no_other_mention() {
        if public_child() {
            return;
        }
        for line in [
            "python3 - <<'PY'",
            "  run: python -c 'print(1)'",
            "  shell: python",
            "version=$(python3.12 --version)",
            "/usr/bin/python3 script",
            "#!/usr/bin/env python3",
            "          tools: python",
            "command -v python3 && exit",
        ] {
            assert_eq!(calls("tools/sample.sh", line), [1], "{line}");
        }
        for line in [
            "# python3 isn't installed here",
            "run: mise run check-python",
            "run: cargo test --locked -p vlie-xtask-verify -p vlie-xtask-tests check_python",
            "name: Test Python file policy",
            "path: tools/pythonic.sh",
        ] {
            assert!(calls("tools/sample.sh", line).is_empty(), "{line}");
        }
        assert_eq!(calls("tools/sample.sh", "a\nb\npython3 x\n"), [3]);
    }

    #[test]
    fn reads_what_ci_runs_except_the_sublime_text_checks() {
        if public_child() {
            return;
        }
        for path in [
            ".github/workflows/ci.yml",
            ".github/actions/setup-mise/action.yml",
            "tools/install-bolt.sh",
            "tools/acceptance/run",
        ] {
            assert_eq!(calls(path, "python3 -c 'print(1)'"), [1], "{path}");
        }
        for path in [
            PYTHON_WORKFLOW,
            "editors/sublime/mise.toml",
            "tools/README.md",
            "tools/third-party/server-notices/PSF",
            "tools/test-fixtures/sample.sh",
        ] {
            assert!(calls(path, "python3 -c 'print(1)'").is_empty(), "{path}");
        }
    }

    #[test]
    fn every_allowed_entry_has_non_empty_reason() {
        if public_child() {
            return;
        }
        let repo = fixture(["tools/disallowed.py"]);
        let (success, _, stderr) = run_policy("check-python", repo.path());
        assert!(!success);
        let entries: Vec<_> = stderr
            .lines()
            .filter_map(|line| line.strip_prefix("  - "))
            .collect();
        assert!(!entries.is_empty());
        for entry in entries {
            let (path, reason) = entry.split_once(": ").unwrap();
            assert!(
                path.to_ascii_lowercase().ends_with(".py"),
                "{path} must be a .py path"
            );
            assert!(
                !reason.trim().is_empty(),
                "{path} must explain why it stays in Python"
            );
        }
    }

    #[test]
    fn git_repository_check_accepts_allowed_and_rejects_new_tracked_py_file() -> Result<()> {
        if public_child() {
            return Ok(());
        }
        let dir = tempfile::tempdir()?;
        let root = dir.path();

        git(root, ["init", "-q"])?;
        fs::create_dir_all(root.join("editors/sublime/test"))?;
        fs::create_dir_all(root.join("tests/fixtures"))?;
        fs::create_dir_all(root.join("tools"))?;
        fs::write(root.join("editors/sublime/plugin.py"), "# ok\n")?;
        fs::write(root.join("editors/sublime/test/test_client.py"), "# ok\n")?;
        fs::write(root.join("tests/fixtures/sample.py"), "# test data\n")?;
        git(
            root,
            [
                "add",
                "editors/sublime/plugin.py",
                "editors/sublime/test/test_client.py",
                "tests/fixtures/sample.py",
            ],
        )?;

        let (ok, _, _) = run_policy("check-python", root);
        assert!(ok);

        fs::write(root.join("tools/rogue.py"), "print('hi')\n")?;
        git(root, ["add", "tools/rogue.py"])?;

        let (fail, _, _) = run_policy("check-python", root);
        assert!(!fail);

        git(root, ["rm", "-qf", "tools/rogue.py"])?;
        fs::create_dir_all(root.join(".github/workflows"))?;
        let step = "steps:\n  - run: python3 -c 'print(1)'\n";
        for (workflow, expected) in [(PYTHON_WORKFLOW, true), (".github/workflows/ci.yml", false)] {
            fs::write(root.join(workflow), step)?;
            git(root, ["add", workflow])?;
            let (outcome, _, _) = run_policy("check-python", root);
            assert_eq!(outcome, expected, "{workflow}");
        }
        Ok(())
    }
}
