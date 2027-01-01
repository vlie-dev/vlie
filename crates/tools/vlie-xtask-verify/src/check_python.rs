// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask check-python`: refuse tracked `.py` files outside the
//! documented allowlist and corpus/test-data trees, and calls of Python in the
//! workflows, the local actions, and `tools/`.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::LazyLock;

use anyhow::{Context, Result};
use regex::Regex;

use vlie_xtask_core::workspace::git;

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

/// The one workflow that starts Python: it tests the Sublime Text package.
const PYTHON_WORKFLOW: &str = ".github/workflows/editor-sublime.yml";

/// Python as a word of a command or a value, such as `python3 -c` or
/// `shell: python`. A longer name that holds the word, such as `check-python`,
/// isn't one.
static PYTHON_CALL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?:^|[\s;&|()`'"/=])python[0-9.]*(?:$|[\s;&|()`'"])"#)
        .unwrap_or_else(|error| unreachable!("the pattern is valid: {error}"))
});

/// Arguments for `cargo xtask check-python`.
#[derive(clap::Args)]
pub struct CheckPythonArgs {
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

/// Verifies that no disallowed `.py` files or `python3` invocations exist.
pub fn run(args: &CheckPythonArgs) -> Result<ExitCode> {
    let cwd = match &args.root {
        Some(path) => path.clone(),
        None => std::env::current_dir().context("reading the current directory")?,
    };
    let root = git_top_level(&cwd)?;
    let tracked = git_ls_files(&root)?;
    let report = check_paths(tracked.iter().map(String::as_str));
    let mut calls = Vec::new();
    for path in tracked.iter().filter(|path| runs_in_ci(path)) {
        // A path that is tracked and deleted has no text, and neither does a
        // binary file.
        if let Ok(text) = std::fs::read_to_string(root.join(path)) {
            calls.extend(python_calls(&text).map(|line| format!("{path}:{line}")));
        }
    }
    for call in &calls {
        let _ = writeln!(
            std::io::stderr(),
            "error: Python is called outside the Sublime Text checks: {call}"
        );
    }

    for path in &report.disallowed {
        let _ = writeln!(
            std::io::stderr(),
            "error: tracked Python file is not allowed: {path}"
        );
    }
    let _ = writeln!(
        std::io::stdout(),
        "Python file policy: {} allowed, {} excluded (corpus/test data), {} disallowed.",
        report.allowed,
        report.excluded,
        report.disallowed.len(),
    );
    if !report.disallowed.is_empty() {
        let _ = writeln!(
            std::io::stderr(),
            "Only the following tracked Python files are allowed outside corpus and test data:"
        );
        for (path, reason) in ALLOWED_PYTHON_FILES {
            let _ = writeln!(std::io::stderr(), "  - {path}: {reason}");
        }
        return Ok(ExitCode::FAILURE);
    }
    Ok(if calls.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

/// Whether `path` is a workflow, part of a local action, or a tool. The texts
/// of others and the data of tests are not.
fn runs_in_ci(path: &str) -> bool {
    let markdown = Path::new(path)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("md"));
    path != PYTHON_WORKFLOW
        && [".github/workflows/", ".github/actions/", "tools/"]
            .iter()
            .any(|prefix| path.starts_with(prefix))
        && !path.starts_with("tools/third-party/")
        && !markdown
        && !is_corpus_or_test_data(path)
}

/// The numbers of the lines of `text` that call Python. A comment calls
/// nothing, unless it is the first line and names the interpreter.
fn python_calls(text: &str) -> impl Iterator<Item = usize> + '_ {
    text.lines().enumerate().filter_map(|(index, line)| {
        let comment = line.trim_start().starts_with('#') && !line.starts_with("#!");
        (!comment && PYTHON_CALL.is_match(line)).then_some(index + 1)
    })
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
