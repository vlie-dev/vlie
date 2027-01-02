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

use vlie_xtask_core::filesystem::{OsFiles, ReadFileSystem};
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
    Regex::new(r#"(?:^|[\s;&|()`'"/=\\])(?:python(?:[0-9]+(?:\.[0-9]+)*)?|(?i:python(?:[0-9]+(?:\.[0-9]+)*)?\.exe|py\.exe))(?:$|[\s;&|()`'"])"#)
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
pub struct Report {
    /// Number of tracked Python files permitted by name.
    pub allowed: usize,
    /// Number excluded as corpus or test data.
    pub excluded: usize,
    /// Tracked Python files that violate the policy.
    pub disallowed: Vec<String>,
    /// Locations of disallowed Python invocations in tracked sources.
    pub calls: Vec<String>,
}

impl Report {
    /// Whether all tracked Python files and invocations obey the policy.
    pub fn is_clean(&self) -> bool {
        self.disallowed.is_empty() && self.calls.is_empty()
    }

    /// The count summary written on standard output by the command.
    pub fn summary(&self) -> String {
        format!(
            "Python file policy: {} allowed, {} excluded (corpus/test data), {} disallowed.",
            self.allowed,
            self.excluded,
            self.disallowed.len()
        )
    }

    /// The error and allowlist messages written on standard error by the command.
    pub fn diagnostics(&self) -> Vec<String> {
        let mut lines: Vec<_> = self
            .calls
            .iter()
            .map(|call| format!("error: Python is called outside the Sublime Text checks: {call}"))
            .collect();
        lines.extend(
            self.disallowed
                .iter()
                .map(|path| format!("error: tracked Python file is not allowed: {path}")),
        );
        if !self.disallowed.is_empty() {
            lines.push(
                "Only the following tracked Python files are allowed outside corpus and test data:"
                    .to_owned(),
            );
            lines.extend(
                ALLOWED_PYTHON_FILES
                    .iter()
                    .map(|(path, reason)| format!("  - {path}: {reason}")),
            );
        }
        lines
    }
}

/// Verifies that no disallowed `.py` files or `python3` invocations exist.
///
/// # Errors
/// Reports an unavailable or unreadable Git repository or command
/// source.
pub fn run(args: &CheckPythonArgs) -> Result<ExitCode> {
    let cwd = match &args.root {
        Some(path) => path.clone(),
        None => std::env::current_dir().context("reading the current directory")?,
    };
    let report = check_repository(&cwd, &OsFiles, |cwd, args| git(cwd, args.iter().copied()))?;
    for line in report.diagnostics() {
        let _ = writeln!(std::io::stderr(), "{line}");
    }
    let _ = writeln!(std::io::stdout(), "{}", report.summary());
    Ok(if report.is_clean() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

/// Checks the tracked repository using explicit Git and filesystem effects.
/// Deleted or binary sources are ignored; other read failures prevent a verdict.
///
/// # Errors
/// Reports a malformed Git path inventory or a source-read failure.
pub fn check_repository(
    cwd: &Path,
    fs: &impl ReadFileSystem,
    mut git: impl FnMut(&Path, &[&str]) -> Result<Vec<u8>>,
) -> Result<Report> {
    let root = git_top_level(cwd, &mut git)?;
    let tracked = git_ls_files(&root, &mut git)?;
    let mut read_failure = None;
    let report = inspect(tracked.iter().map(String::as_str), |path| {
        let file = root.join(path);
        match fs.read_text(&file) {
            Ok(text) => Some(text),
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::NotFound
                        | std::io::ErrorKind::InvalidData
                        | std::io::ErrorKind::IsADirectory
                ) =>
            {
                None
            }
            Err(error) => {
                read_failure.get_or_insert_with(|| {
                    anyhow::Error::from(error).context(format!("reading {}", file.display()))
                });
                None
            }
        }
    });
    if let Some(error) = read_failure {
        return Err(error);
    }
    Ok(report)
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
        let shebang = index == 0 && line.starts_with("#!");
        let comment = line.trim_start().starts_with('#') && !shebang;
        (!comment && PYTHON_CALL.is_match(line)).then_some(index + 1)
    })
}

/// Inspects tracked paths and the source text of executable repository files.
/// The reader returns no text for a deleted or binary file.
pub fn inspect<'a>(
    paths: impl IntoIterator<Item = &'a str>,
    mut read: impl FnMut(&str) -> Option<String>,
) -> Report {
    let mut allowed = 0;
    let mut excluded = 0;
    let mut disallowed = Vec::new();
    let mut calls = Vec::new();

    for raw in paths {
        if raw.is_empty() {
            continue;
        }
        let normalized = raw.replace('\\', "/");
        if runs_in_ci(&normalized)
            && let Some(text) = read(&normalized)
        {
            calls.extend(python_calls(&text).map(|line| format!("{normalized}:{line}")));
        }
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
        calls,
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

fn git_top_level(
    cwd: &Path,
    git: &mut impl FnMut(&Path, &[&str]) -> Result<Vec<u8>>,
) -> Result<PathBuf> {
    let out = git(cwd, &["rev-parse", "--show-toplevel"])?;
    let out = out.strip_suffix(b"\n").unwrap_or(&out);
    #[cfg(windows)]
    let out = out.strip_suffix(b"\r").unwrap_or(out);
    let text = std::str::from_utf8(out).context("decoding git top-level path")?;
    anyhow::ensure!(!text.is_empty(), "Git returned no worktree root");
    Ok(PathBuf::from(text))
}

fn git_ls_files(
    root: &Path,
    git: &mut impl FnMut(&Path, &[&str]) -> Result<Vec<u8>>,
) -> Result<Vec<String>> {
    let raw = git(root, &["ls-files", "-z"])?;
    if raw.is_empty() {
        return Ok(Vec::new());
    }
    let listing = raw
        .strip_suffix(b"\0")
        .context("unterminated Git path record")?;
    let listing = std::str::from_utf8(listing).context("decoding tracked Git paths")?;
    let paths: std::collections::BTreeSet<_> = listing.split('\0').map(str::to_owned).collect();
    anyhow::ensure!(!paths.contains(""), "empty Git path record");
    Ok(paths.into_iter().collect())
}
