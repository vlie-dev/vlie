// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Policy diagnostics through the same repository boundaries as the commands.

use std::path::Path;
use vlie_test_mocks::xtask_effects::MemoryFileSystem;

mod check_zed_public {
    use super::{MemoryFileSystem, Path};
    use std::path::PathBuf;
    use vlie_xtask_core::filesystem::{OsFiles, ReadFileSystem};
    use vlie_xtask_verify::check_zed;

    const VERSION: &str = "1.2.3";
    const ROOT: &str = "repo";

    fn repository() -> PathBuf {
        vlie_xtask_core::workspace::workspace_root().unwrap()
    }

    fn fixture() -> MemoryFileSystem {
        let mut fs = MemoryFileSystem::default();
        for (name, text) in [
            ("Cargo.toml", format!("[workspace.package]\nversion = \"{VERSION}\"\n")),
            ("editors/zed/Cargo.toml", format!("[package]\nversion = \"{VERSION}\"\n")),
            ("editors/zed/Cargo.lock", format!("[[package]]\nname = \"vlie-zed\"\nversion = \"{VERSION}\"\n")),
            ("grammars/tree-sitter/pins.toml", "[grammars.java]\nrepository = \"java\"\ncommit = \"j\"\n[grammars.kotlin]\nrepository = \"https://github.com/fwcd/tree-sitter-kotlin\"\ncommit = \"d6af96d2\"\n".to_owned()),
            ("editors/zed/extension.toml", format!("version = \"{VERSION}\"\n[grammars.java]\nrepository = \"java\"\ncommit = \"j\"\n[grammars.kotlin]\nrepository = \"https://github.com/fwcd/tree-sitter-kotlin\"\ncommit = \"d6af96d2\"\n")),
        ] {
            fs.put_file(Path::new(ROOT).join(name), text);
        }
        fs
    }

    fn problems(fs: &MemoryFileSystem) -> Vec<String> {
        check_zed::inspect(Path::new(ROOT), fs).unwrap()
    }

    fn edit(fs: &mut MemoryFileSystem, name: &str, old: &str, new: &str) {
        let path = Path::new(ROOT).join(name);
        let text = fs.read_text(&path).unwrap();
        assert!(text.contains(old), "{name}: {old}");
        fs.put_file(path, text.replacen(old, new, 1));
    }

    #[test]
    fn the_repository_agrees() {
        assert_eq!(
            check_zed::inspect(&repository(), &OsFiles).unwrap(),
            Vec::<String>::new()
        );
    }

    #[test]
    fn a_moved_commit_fails() {
        let mut scratch = fixture();
        edit(
            &mut scratch,
            "grammars/tree-sitter/pins.toml",
            "d6af96d2",
            "00000000",
        );
        let found = problems(&scratch);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("[grammars.kotlin] commit"), "{found:?}");
    }

    #[test]
    fn a_moved_repository_fails() {
        let mut scratch = fixture();
        edit(
            &mut scratch,
            "editors/zed/extension.toml",
            "https://github.com/fwcd/tree-sitter-kotlin",
            "https://example.com/tree-sitter-kotlin",
        );
        let found = problems(&scratch);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(
            found[0].contains("[grammars.kotlin] repository"),
            "{found:?}"
        );
    }

    #[test]
    fn a_missing_pinned_grammar_fails() {
        let mut scratch = fixture();
        let path = Path::new(ROOT).join("editors/zed/extension.toml");
        let text = scratch.read_text(&path).unwrap();
        let without_kotlin = text.split("[grammars.kotlin]").next().unwrap();
        scratch.put_file(path, without_kotlin);
        let found = problems(&scratch);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("no [grammars.kotlin]"), "{found:?}");
    }

    #[test]
    fn an_unpinned_grammar_fails() {
        let mut scratch = fixture();
        let path = Path::new(ROOT).join("editors/zed/extension.toml");
        let text = scratch.read_text(&path).unwrap();
        scratch.put_file(
            path,
            format!("{text}\n[grammars.scala]\nrepository = \"x\"\ncommit = \"y\"\n"),
        );
        let found = problems(&scratch);
        assert!(found[0].contains("no pin"), "{found:?}");
    }

    #[test]
    fn a_version_skew_fails() {
        let mut scratch = fixture();
        let current = format!("version = \"{}\"", VERSION);
        for (name, skewed) in [
            ("editors/zed/extension.toml", "version = \"9.9.8\""),
            ("editors/zed/Cargo.toml", "version = \"9.9.9\""),
        ] {
            edit(&mut scratch, name, &current, skewed);
        }
        assert_eq!(problems(&scratch).len(), 2);
    }

    #[test]
    fn a_stale_lockfile_fails() {
        let mut scratch = fixture();
        edit(
            &mut scratch,
            "editors/zed/Cargo.lock",
            &format!("name = \"vlie-zed\"\nversion = \"{}\"", VERSION),
            "name = \"vlie-zed\"\nversion = \"0.0.0\"",
        );
        let found = problems(&scratch);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("Cargo.lock"), "{found:?}");
    }

    #[test]
    fn each_language_offers_the_sync_task() {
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
    use super::{MemoryFileSystem, Path};
    use std::collections::BTreeSet;
    use std::path::PathBuf;
    use vlie_test_mocks::xtask_effects::FileOperation;
    use vlie_test_mocks::xtask_external::ScriptedCalls;
    use vlie_xtask_verify::check_python;

    const PYTHON_WORKFLOW: &str = ".github/workflows/editor-sublime.yml";

    struct Fixture {
        fs: MemoryFileSystem,
        tracked: BTreeSet<String>,
    }

    impl Fixture {
        fn put(&mut self, path: &str, text: &str) {
            self.fs.put_file(Path::new("repo").join(path), text);
            self.tracked.insert(path.to_owned());
        }
    }

    fn fixture<const N: usize>(paths: [&str; N]) -> Fixture {
        let mut fixture = Fixture {
            fs: MemoryFileSystem::default(),
            tracked: BTreeSet::new(),
        };
        for path in paths {
            fixture.put(path, "# fixture\n");
        }
        fixture
    }

    fn repository_check(
        fs: &MemoryFileSystem,
        root: &[u8],
        listing: &[u8],
    ) -> anyhow::Result<check_python::Report> {
        let mut script = ScriptedCalls::new([Ok(root.to_vec()), Ok(listing.to_vec())]);
        let answer = check_python::check_repository(Path::new("repo/sub"), fs, |cwd, args| {
            script
                .call((
                    cwd.to_owned(),
                    args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>(),
                ))
                .expect("prescribed Git response")
        });
        assert_eq!(
            script.calls()[0],
            (
                PathBuf::from("repo/sub"),
                vec!["rev-parse".to_owned(), "--show-toplevel".to_owned()]
            )
        );
        if script.calls().len() == 2 {
            assert_eq!(
                script.calls()[1],
                (
                    PathBuf::from("repo"),
                    vec!["ls-files".to_owned(), "-z".to_owned()]
                )
            );
        }
        answer
    }

    fn run_policy(repo: &Fixture) -> (bool, String, String) {
        let listing = repo
            .tracked
            .iter()
            .map(|path| format!("{path}\0"))
            .collect::<String>();
        let report = repository_check(&repo.fs, b"repo\n", listing.as_bytes()).unwrap();
        (
            report.is_clean(),
            report.summary(),
            report.diagnostics().join("\n"),
        )
    }

    fn calls(path: &str, text: &str) -> Vec<usize> {
        let mut repo = fixture([path]);
        repo.put(path, text);
        let (success, _, stderr) = run_policy(&repo);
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
    fn check_python_passes_on_repository_root() -> anyhow::Result<()> {
        let root = vlie_xtask_core::workspace::workspace_root()?;
        let report = check_python::check_repository(
            &root,
            &vlie_xtask_core::filesystem::OsFiles,
            |cwd, args| vlie_xtask_core::workspace::git(cwd, args.iter().copied()),
        )?;
        assert!(report.is_clean(), "{:?}", report.diagnostics());
        assert!(report.summary().contains("0 disallowed"));
        Ok(())
    }

    #[test]
    fn allows_documented_sublime_files_and_ignores_non_python() {
        let repo = fixture([
            "Cargo.toml",
            "editors/sublime/plugin.py",
            "editors/sublime/test/test_client.py",
            "tools/install-bolt.sh",
            "crates/vlie-xtask/src/main.rs",
        ]);
        let (success, stdout, stderr) = run_policy(&repo);
        assert!(success, "{stderr}");
        assert!(
            stdout.contains("2 allowed, 0 excluded (corpus/test data), 0 disallowed."),
            "{stdout}"
        );
    }

    #[test]
    fn excludes_corpus_and_test_data_python_files() {
        let repo = fixture([
            "tests/check-corpus/project/helper.py",
            "tests/fixtures/sample.py",
            "grammars/corpus/example.py",
            "crates/vlie-foo/tests/fixtures/snippet.py",
            "tools/test-fixtures/sample.py",
            "crates/vlie-bar/testdata/case.py",
            "crates/vlie-baz/testData/case.py",
        ]);
        let (success, stdout, stderr) = run_policy(&repo);
        assert!(success, "{stderr}");
        assert!(
            stdout.contains("0 allowed, 7 excluded (corpus/test data), 0 disallowed."),
            "{stdout}"
        );
    }

    #[test]
    fn refuses_disallowed_python_files_including_uppercase_extension() {
        let repo = fixture([
            "editors/sublime/plugin.py",
            "tools/helper.py",
            "editors/vscode/scripts/gen.py",
            "editors/sublime/extra.py",
            "scripts/BUILD.PY",
        ]);
        let (success, stdout, stderr) = run_policy(&repo);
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
        for line in [
            "python3 - <<'PY'",
            "  run: python -c 'print(1)'",
            "  shell: python",
            "version=$(python3.12 --version)",
            "/usr/bin/python3 script",
            "#!/usr/bin/env python3",
            "          tools: python",
            "command -v python3 && exit",
            "C:\\Python\\Python3.EXE script.py",
            "& py.exe -3 script.py",
            "python3.12.exe -V",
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
        let repo = fixture(["tools/disallowed.py"]);
        let (success, _, stderr) = run_policy(&repo);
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
    fn git_repository_check_accepts_allowed_and_rejects_new_tracked_py_file() {
        let mut repo = fixture([
            "editors/sublime/plugin.py",
            "editors/sublime/test/test_client.py",
            "tests/fixtures/sample.py",
        ]);
        assert!(run_policy(&repo).0);
        repo.put("tools/rogue.py", "print('hi')\n");
        assert!(!run_policy(&repo).0);
        repo.tracked.remove("tools/rogue.py");
        let step = "steps:\n  - run: python3 -c 'print(1)'\n";
        for (workflow, expected) in [(PYTHON_WORKFLOW, true), (".github/workflows/ci.yml", false)] {
            repo.put(workflow, step);
            assert_eq!(run_policy(&repo).0, expected, "{workflow}");
        }
    }

    #[test]
    fn an_unreadable_tracked_workflow_cannot_pass_as_a_deleted_or_binary_file() {
        let mut fs = MemoryFileSystem::default();
        fs.put_file("repo/tools/binary.sh", b"\xff");
        let listing = b"tools/deleted.sh\0tools/binary.sh\0";
        let report = repository_check(&fs, b"repo\n", listing).unwrap();
        assert!(report.is_clean());
        fs.put_file("repo/tools/private.sh", b"python -V");
        fs.set_failure(
            FileOperation::Read,
            "repo/tools/private.sh",
            std::io::ErrorKind::PermissionDenied,
        );
        let error = repository_check(&fs, b"repo\n", b"tools/private.sh\0")
            .err()
            .unwrap();
        assert!(format!("{error:#}").contains("reading repo/tools/private.sh"));
    }

    #[test]
    fn invalid_git_inventory_fails_and_duplicate_paths_count_once() {
        let fs = MemoryFileSystem::default();
        for root in [b"".as_slice(), b"\xff\n"] {
            assert!(repository_check(&fs, root, b"").is_err());
        }
        for listing in [b"unterminated".as_slice(), b"tools/\xff.sh\0", b"\0"] {
            assert!(repository_check(&fs, b"repo\n", listing).is_err());
        }
        let report = repository_check(
            &fs,
            b"repo\n",
            b"editors/sublime/plugin.py\0editors/sublime/plugin.py\0",
        )
        .unwrap();
        assert_eq!(report.allowed, 1);
    }
}
