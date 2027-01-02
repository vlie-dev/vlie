// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask license-headers`: check or add SPDX headers on the source
//! files Git selects.

mod header;

pub use header::Header;

use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};

use vlie_xtask_core::filesystem::{
    OsFiles,
    effects::{EntryKind, FileSystem},
};
use vlie_xtask_core::workspace::git;

const COPYRIGHT_HOLDER: &str = "Vlie Development Team";

/// Arguments for `cargo xtask license-headers`.
#[derive(clap::Args)]
pub struct LicenseHeadersArgs {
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
pub struct Report {
    /// Lines printed on standard output.
    pub lines: Vec<String>,
    /// Invalid command usage, printed on standard error.
    pub usage_error: Option<String>,
    /// The command's numeric exit status.
    pub status: u8,
}

#[derive(Clone, Copy)]
enum Source {
    Worktree,
    Staged,
}

/// Checks or adds SPDX license headers on selected source files.
///
/// # Errors
/// Reports an unavailable worktree directory or Git failure.
pub fn run(args: &LicenseHeadersArgs) -> Result<ExitCode> {
    let cwd = std::env::current_dir().context("reading the current directory")?;
    let report = check_with(args, &cwd, current_utc_year(), &mut OsFiles, |cwd, args| {
        git(cwd, args.iter().copied())
    })?;
    if let Some(error) = &report.usage_error {
        let _ = writeln!(std::io::stderr(), "{error}");
    }
    for line in &report.lines {
        let _ = writeln!(std::io::stdout(), "{line}");
    }
    Ok(ExitCode::from(report.status))
}

/// Checks the same source selection and reports as the command through the
/// supplied Git and filesystem boundaries. A staged check reads only staged
/// blobs, and applies never write to the index.
///
/// # Errors
/// Reports an invalid Git inventory or unavailable worktree; per-file
/// failures are returned in the report.
pub fn check_with(
    args: &LicenseHeadersArgs,
    cwd: &Path,
    utc_year: u64,
    fs: &mut impl FileSystem,
    git: impl FnMut(&Path, &[&OsStr]) -> Result<Vec<u8>>,
) -> Result<Report> {
    if let Some(notice) = &args.copyright
        && (!args.apply || !is_one_line_notice(notice))
    {
        return Ok(Report {
            lines: Vec::new(),
            usage_error: Some(
                "error: --copyright requires --apply and a non-empty single-line notice".to_owned(),
            ),
            status: 2,
        });
    }
    let notice = args.apply.then(|| {
        args.copyright
            .clone()
            .unwrap_or_else(|| format!("{utc_year} {COPYRIGHT_HOLDER}"))
    });
    let source = if args.staged {
        Source::Staged
    } else {
        Source::Worktree
    };
    check(
        cwd,
        source,
        notice.as_deref().map(|text| text.trim_matches(is_blank)),
        fs,
        git,
    )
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
fn check(
    cwd: &Path,
    source: Source,
    notice: Option<&str>,
    fs: &mut impl FileSystem,
    mut git: impl FnMut(&Path, &[&OsStr]) -> Result<Vec<u8>>,
) -> Result<Report> {
    let mut top = git(
        cwd,
        &[OsStr::new("rev-parse"), OsStr::new("--show-toplevel")],
    )?;
    if top.last() == Some(&b'\n') {
        top.pop();
    }
    #[cfg(windows)]
    if top.last() == Some(&b'\r') {
        top.pop();
    }
    anyhow::ensure!(!top.is_empty(), "Git returned no worktree root");
    let root = PathBuf::from(os_string(&top));
    let paths = match source {
        Source::Staged => {
            let records = git(
                &root,
                &[
                    "diff",
                    "--cached",
                    "--raw",
                    "--no-renames",
                    "--diff-filter=AMT",
                    "-z",
                ]
                .map(OsStr::new),
            )?;
            staged_paths(&records)?
        }
        Source::Worktree => {
            let records = git(
                &root,
                &[
                    "ls-files",
                    "--cached",
                    "--others",
                    "--exclude-standard",
                    "-z",
                ]
                .map(OsStr::new),
            )?;
            nul_records(&records)?
                .into_iter()
                .map(<[u8]>::to_vec)
                .collect()
        }
    };

    let mut lines = Vec::new();
    let (mut checked, mut changed, mut failures, mut missing) = (0, 0, 0, 0);
    for name in paths.iter().filter(|name| !name.is_empty()) {
        let path = PathBuf::from(os_string(name));
        let Some(header) = Header::for_path(&path) else {
            continue;
        };
        let file = root.join(&path);
        if matches!(source, Source::Worktree) {
            match fs.entry_kind(&file) {
                Ok(EntryKind::File) => {}
                Ok(_) => continue,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => {
                    checked += 1;
                    failures += 1;
                    lines.push(format!("{}: {error}", path.display()));
                    continue;
                }
            }
        }
        checked += 1;
        let outcome = (|| -> Result<()> {
            let contents = match source {
                Source::Staged => {
                    let mut spec = OsString::from(":");
                    spec.push(&path);
                    git(&root, &[OsStr::new("show"), &spec])?
                }
                Source::Worktree => fs.read_bytes(&file)?,
            };
            let updated = header.update(&contents, notice)?;
            if updated != contents {
                if notice.is_none() {
                    missing += 1;
                    bail!("missing SPDX-License-Identifier: Apache-2.0");
                }
                fs.write(&file, &updated)?;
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
        usage_error: None,
        status: u8::from(failures > 0),
    })
}

/// The regular files added or changed in the index.
fn staged_paths(records: &[u8]) -> Result<BTreeSet<Vec<u8>>> {
    // Rename detection is off so each raw record has one path. A rename then
    // appears as an addition and a deletion, and only the addition is checked.
    let fields = nul_records(records)?;
    anyhow::ensure!(
        fields.len().is_multiple_of(2),
        "incomplete Git index record"
    );
    let mut paths = BTreeSet::new();
    for [metadata, path] in fields.as_chunks::<2>().0 {
        let metadata = metadata
            .strip_prefix(b":")
            .context("invalid Git index metadata")?;
        let mode = metadata
            .split(u8::is_ascii_whitespace)
            .nth(1)
            .context("Git index record has no new mode")?;
        if matches!(mode, b"100644" | b"100755") {
            paths.insert(path.to_vec());
        }
    }
    Ok(paths)
}

fn nul_records(records: &[u8]) -> Result<Vec<&[u8]>> {
    if records.is_empty() {
        return Ok(Vec::new());
    }
    let records = records
        .strip_suffix(b"\0")
        .context("unterminated Git path record")?;
    let fields: Vec<_> = records.split(|&byte| byte == 0).collect();
    anyhow::ensure!(
        fields.iter().all(|field| !field.is_empty()),
        "empty Git path record"
    );
    Ok(fields)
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
pub fn year_of(mut days: u64) -> u64 {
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
