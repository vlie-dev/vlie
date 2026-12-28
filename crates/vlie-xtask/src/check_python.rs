// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask check-python`: refuse tracked `.py` files outside the
//! documented allowlist and corpus/test-data trees.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use anyhow::{Context, Result, bail};

/// Every tracked `.py` file permitted outside corpus and test-data trees,
/// paired with the reason it remains in Python.
pub(crate) const ALLOWED_PYTHON_FILES: &[(&str, &str)] = &[
    (
        "editors/sublime/plugin.py",
        "Sublime Text loads package plugins in its bundled Python interpreter.",
    ),
    (
        "editors/sublime/test/test_client.py",
        "Sublime Text unit tests import editors/sublime/plugin.py directly in Python against stand-in sublime and LSP.plugin modules.",
    ),
];

#[derive(clap::Args)]
pub(crate) struct CheckPythonArgs {
    /// Repository root to inspect (defaults to the current git worktree).
    #[arg(long)]
    root: Option<PathBuf>,
}

/// Outcome of inspecting tracked repository paths.
struct Report {
    allowed: usize,
    excluded: usize,
    disallowed: Vec<String>,
}

pub(crate) fn run(args: &CheckPythonArgs) -> Result<ExitCode> {
    let cwd = match &args.root {
        Some(path) => path.clone(),
        None => std::env::current_dir().context("reading the current directory")?,
    };
    let root = git_top_level(&cwd)?;
    let tracked = git_ls_files(&root)?;
    let report = check_paths(tracked.iter().map(String::as_str));

    for path in &report.disallowed {
        eprintln!("error: tracked Python file is not allowed: {path}");
    }
    println!(
        "Python file policy: {} allowed, {} excluded (corpus/test data), {} disallowed.",
        report.allowed,
        report.excluded,
        report.disallowed.len(),
    );
    if !report.disallowed.is_empty() {
        eprintln!(
            "Only the following tracked Python files are allowed outside corpus and test data:"
        );
        for (path, reason) in ALLOWED_PYTHON_FILES {
            eprintln!("  - {path}: {reason}");
        }
        return Ok(ExitCode::FAILURE);
    }
    Ok(ExitCode::SUCCESS)
}

fn check_paths<'a>(paths: impl IntoIterator<Item = &'a str>) -> Report {
    let mut allowed = 0;
    let mut excluded = 0;
    let mut disallowed = Vec::new();

    for raw in paths {
        if raw.is_empty() {
            continue;
        }
        let normalized = raw.replace('\\', "/");
        if !is_python_file(&normalized) {
            continue;
        }
        if is_corpus_or_test_data(&normalized) {
            excluded += 1;
        } else if ALLOWED_PYTHON_FILES
            .iter()
            .any(|(allowed_path, _)| *allowed_path == normalized)
        {
            allowed += 1;
        } else {
            disallowed.push(normalized);
        }
    }

    Report {
        allowed,
        excluded,
        disallowed,
    }
}

fn is_python_file(path: &str) -> bool {
    let file_name = path.rsplit('/').next().unwrap_or(path);
    file_name.len() > 3
        && file_name
            .get(file_name.len() - 3..)
            .is_some_and(|suffix| suffix.eq_ignore_ascii_case(".py"))
}

fn is_corpus_or_test_data(path: &str) -> bool {
    let mut parts = path.split('/');
    let first = parts.next();
    if first == Some("tests") {
        return true;
    }
    if first == Some("grammars") && parts.next() == Some("corpus") {
        return true;
    }
    path.split('/')
        .any(|part| matches!(part, "fixtures" | "test-fixtures" | "testdata" | "testData"))
}

fn git_top_level(cwd: &Path) -> Result<PathBuf> {
    let mut out = git(cwd, ["rev-parse", "--show-toplevel"])?;
    while matches!(out.last(), Some(b'\n' | b'\r')) {
        out.pop();
    }
    let text = String::from_utf8(out).context("decoding git top-level path")?;
    Ok(PathBuf::from(text))
}

fn git_ls_files(root: &Path) -> Result<Vec<String>> {
    let raw = git(root, ["ls-files", "-z"])?;
    Ok(raw
        .split(|&b| b == 0)
        .filter(|entry| !entry.is_empty())
        .map(|entry| String::from_utf8_lossy(entry).into_owned())
        .collect())
}

fn git<I, S>(cwd: &Path, args: I) -> Result<Vec<u8>>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let output = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .stderr(std::process::Stdio::inherit())
        .output()
        .context("running git")?;
    if !output.status.success() {
        bail!("git failed: {}", output.status);
    }
    Ok(output.stdout)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn allows_documented_sublime_files_and_ignores_non_python() {
        let report = check_paths([
            "Cargo.toml",
            "editors/sublime/plugin.py",
            "editors/sublime/test/test_client.py",
            "tools/pgo.sh",
            "crates/vlie-xtask/src/main.rs",
        ]);
        assert_eq!(report.allowed, 2);
        assert_eq!(report.excluded, 0);
        assert!(report.disallowed.is_empty());
    }

    #[test]
    fn excludes_corpus_and_test_data_python_files() {
        let report = check_paths([
            "tests/check-corpus/project/helper.py",
            "tests/fixtures/sample.py",
            "grammars/corpus/example.py",
            "crates/vlie-foo/tests/fixtures/snippet.py",
            "tools/test-fixtures/sample.py",
            "crates/vlie-bar/testdata/case.py",
            "crates/vlie-baz/testData/case.py",
        ]);
        assert_eq!(report.allowed, 0);
        assert_eq!(report.excluded, 7);
        assert!(report.disallowed.is_empty());
    }

    #[test]
    fn refuses_disallowed_python_files_including_uppercase_extension() {
        let report = check_paths([
            "editors/sublime/plugin.py",
            "tools/helper.py",
            "editors/vscode/scripts/gen.py",
            "editors/sublime/extra.py",
            "scripts/BUILD.PY",
        ]);
        assert_eq!(report.allowed, 1);
        assert_eq!(
            report.disallowed,
            vec![
                "tools/helper.py",
                "editors/vscode/scripts/gen.py",
                "editors/sublime/extra.py",
                "scripts/BUILD.PY",
            ]
        );
    }

    #[test]
    fn every_allowed_entry_has_non_empty_reason() {
        for (path, reason) in ALLOWED_PYTHON_FILES {
            assert!(is_python_file(path), "{path} must be a .py path");
            assert!(
                !reason.trim().is_empty(),
                "{path} must explain why it stays in Python"
            );
        }
    }

    #[test]
    fn git_repository_check_accepts_allowed_and_rejects_new_tracked_py_file() -> Result<()> {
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

        let ok = run(&CheckPythonArgs {
            root: Some(root.to_path_buf()),
        })?;
        assert_eq!(ok, ExitCode::SUCCESS);

        fs::write(root.join("tools/rogue.py"), "print('hi')\n")?;
        git(root, ["add", "tools/rogue.py"])?;

        let fail = run(&CheckPythonArgs {
            root: Some(root.to_path_buf()),
        })?;
        assert_eq!(fail, ExitCode::FAILURE);
        Ok(())
    }
}
