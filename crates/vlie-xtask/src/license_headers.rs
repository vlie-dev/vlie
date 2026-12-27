// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask license-headers`: check or add SPDX headers on the source
//! files Git selects.

mod header;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};

const COPYRIGHT_HOLDER: &str = "Vlie Development Team";

#[derive(clap::Args)]
pub(crate) struct LicenseHeadersArgs {
    /// Add missing headers in the worktree.
    #[arg(long, conflicts_with = "staged")]
    apply: bool,
    /// Check staged versions of changed files.
    #[arg(long)]
    staged: bool,
    /// Copyright notice for --apply, including the year.
    #[arg(long)]
    copyright: Option<String>,
}

/// What one run found, with the report lines in the order they are printed.
struct Report {
    lines: Vec<String>,
    failed: bool,
}

#[derive(Clone, Copy)]
enum Source {
    Worktree,
    Staged,
}

pub(crate) fn run(args: &LicenseHeadersArgs) -> Result<ExitCode> {
    if let Some(notice) = &args.copyright
        && (!args.apply || !is_one_line_notice(notice))
    {
        eprintln!("error: --copyright requires --apply and a non-empty single-line notice");
        return Ok(ExitCode::from(2));
    }
    let notice = args.apply.then(|| {
        args.copyright
            .clone()
            .unwrap_or_else(|| format!("{} {COPYRIGHT_HOLDER}", current_utc_year()))
    });
    let source = if args.staged {
        Source::Staged
    } else {
        Source::Worktree
    };
    let cwd = std::env::current_dir().context("reading the current directory")?;
    let report = check(
        &cwd,
        source,
        notice.as_deref().map(|text| text.trim_matches(is_blank)),
    )?;
    for line in &report.lines {
        println!("{line}");
    }
    Ok(if report.failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}

/// Whitespace in a notice, including the four ASCII information separators.
fn is_blank(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\x1c'..='\x1f')
}

/// Every character a text reader may end a line at.
fn is_line_break(c: char) -> bool {
    matches!(
        c,
        '\n' | '\r' | '\x0b' | '\x0c' | '\x1c'..='\x1e' | '\u{85}' | '\u{2028}' | '\u{2029}'
    )
}

/// Whether `notice` has text and fits on one line. It may end in one line
/// break other than CR or LF, which trimming removes.
fn is_one_line_notice(notice: &str) -> bool {
    let line = notice.strip_suffix(is_line_break).unwrap_or(notice);
    !notice.trim_matches(is_blank).is_empty()
        && !notice.contains(['\r', '\n'])
        && !line.contains(is_line_break)
}

/// Checks the repository holding `cwd`, and adds headers when `notice` is set.
fn check(cwd: &Path, source: Source, notice: Option<&str>) -> Result<Report> {
    let mut top = git(cwd, ["rev-parse", "--show-toplevel"])?;
    if top.last() == Some(&b'\n') {
        top.pop();
    }
    let root = PathBuf::from(os_string(&top));
    let paths = match source {
        Source::Staged => staged_paths(&root)?,
        Source::Worktree => git(
            &root,
            [
                "ls-files",
                "--cached",
                "--others",
                "--exclude-standard",
                "-z",
            ],
        )?
        .split(|&b| b == 0)
        .map(<[u8]>::to_vec)
        .collect(),
    };

    let mut lines = Vec::new();
    let (mut checked, mut changed, mut failures, mut missing) = (0, 0, 0, 0);
    for name in paths.iter().filter(|name| !name.is_empty()) {
        let path = PathBuf::from(os_string(name));
        let Some(comment) = header::comment_for(&path) else {
            continue;
        };
        let file = root.join(&path);
        if matches!(source, Source::Worktree)
            && !file.symlink_metadata().is_ok_and(|meta| meta.is_file())
        {
            continue;
        }
        checked += 1;
        let outcome = (|| -> Result<()> {
            let contents = match source {
                Source::Staged => {
                    let mut spec = OsString::from(":");
                    spec.push(&path);
                    git(&root, [OsStr::new("show"), &spec])?
                }
                Source::Worktree => std::fs::read(&file)?,
            };
            let updated = header::change(&path, &contents, comment, notice)?;
            if updated != contents {
                if notice.is_none() {
                    missing += 1;
                    bail!("missing SPDX-License-Identifier: Apache-2.0");
                }
                std::fs::write(&file, updated)?;
                changed += 1;
            }
            Ok(())
        })();
        if let Err(error) = outcome {
            lines.push(format!("{}: {error}", path.display()));
            failures += 1;
        }
    }
    lines.push(format!(
        "SPDX headers: {checked} checked, {changed} added, {failures} errors."
    ));
    if missing > 0 {
        lines.push(
            "Run `mise run add-license-headers` and stage the updated files before committing."
                .to_owned(),
        );
    }
    Ok(Report {
        lines,
        failed: failures > 0,
    })
}

/// The regular files added or changed in the index.
fn staged_paths(root: &Path) -> Result<BTreeSet<Vec<u8>>> {
    // Rename detection is off so each raw record has one path. A rename then
    // appears as an addition and a deletion, and only the addition is checked.
    let records = git(
        root,
        [
            "diff",
            "--cached",
            "--raw",
            "--no-renames",
            "--diff-filter=AMT",
            "-z",
        ],
    )?;
    let fields: Vec<&[u8]> = records.split(|&b| b == 0).collect();
    Ok(fields
        .as_chunks::<2>()
        .0
        .iter()
        .filter(|[metadata, _]| {
            let mode = metadata.split(u8::is_ascii_whitespace).nth(1);
            matches!(mode, Some(b"100644" | b"100755"))
        })
        .map(|[_, path]| path.to_vec())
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

#[cfg(unix)]
fn os_string(bytes: &[u8]) -> OsString {
    std::os::unix::ffi::OsStringExt::from_vec(bytes.to_vec())
}

/// Git prints paths as UTF-8 where the OS doesn't take bytes.
#[cfg(not(unix))]
fn os_string(bytes: &[u8]) -> OsString {
    String::from_utf8_lossy(bytes).into_owned().into()
}

fn current_utc_year() -> u64 {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    year_of(seconds / 86_400)
}

/// The Gregorian year of a day counted from 1970-01-01.
fn year_of(mut days: u64) -> u64 {
    let mut year = 1970;
    loop {
        let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        let length = if leap { 366 } else { 365 };
        if days < length {
            return year;
        }
        days -= length;
        year += 1;
    }
}
