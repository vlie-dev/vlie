// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask check-editor-protocol`: require an editor protocol bump for
//! changes to its Rust wire surface.

mod ranges;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};
use std::sync::LazyLock;

use anyhow::{Context, Result, anyhow, bail};
use regex::{Captures, Regex};

use ranges::{LSP, RANGES, SERVICE, ranges_of};

static VERSION: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"pub const EDITOR_PROTOCOL: u32 = (\d+);"));
static CUSTOM: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"Lsp(?:Request|Notification)Method::Custom\("));
static METHOD: LazyLock<Regex> =
    LazyLock::new(|| pattern(r#"Lsp(?:Request|Notification)Method::Custom\(\s*("[^"\n]+")"#));
static COMMENT_LINE: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?m)^\s*//[^\n]*"));
static SPACE_OR_STRING: LazyLock<Regex> = LazyLock::new(|| pattern(r#"\s+|"(?:\\.|[^"\\])*""#));
static DECLARATION: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^pub(?:\([^)]*\))? (?:struct|enum) "));

fn pattern(source: &str) -> Regex {
    Regex::new(source).expect("a constant pattern compiles")
}

#[derive(clap::Args)]
pub(crate) struct CheckEditorProtocolArgs {
    /// Git revision before the change.
    #[arg(long)]
    base: String,
}

/// Source text by repository-relative path, with `/` separators.
type Sources = BTreeMap<String, String>;

#[derive(PartialEq, Eq)]
enum Surface {
    /// A file that declares a custom method outside the listed ranges.
    Whole(String),
    /// The listed ranges of a file, `None` where the start marker is absent.
    Ranges(Vec<Option<String>>),
    Methods(Vec<(String, String)>),
}

pub(crate) fn run(args: &CheckEditorProtocolArgs) -> Result<ExitCode> {
    let root = Path::new(".");
    let current = files_now(root)?;
    let base = files_at(root, &args.base)?;
    Ok(match check(&base, &current) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    })
}

/// Drops comment-only lines and formatting, keeping string contents.
fn normalize(source: &str) -> String {
    let code = COMMENT_LINE.replace_all(source, "");
    SPACE_OR_STRING
        .replace_all(&code, |token: &Captures| {
            if token[0].starts_with('"') {
                token[0].to_owned()
            } else {
                String::new()
            }
        })
        .into_owned()
}

fn unversioned(source: &str) -> String {
    normalize(&VERSION.replace_all(source, ""))
}

/// The code before the test module.
fn production(source: &str) -> &str {
    source.split("\n#[cfg(test)]").next().unwrap_or(source)
}

/// Whether `path` holds only a test module, whose methods no client sees:
/// `tests.rs`, `*_tests.rs` or a file under `tests/`.
fn test_module(path: &str) -> bool {
    path.split('/')
        .any(|part| matches!(part, "tests" | "tests.rs") || part.ends_with("_tests.rs"))
}

fn range(source: &str, start: &str, end: &str) -> Option<String> {
    let mut index = source.find(start)?;
    let after = index + start.len();
    let stop = source[after..]
        .find(end)
        .map_or(source.len(), |at| after + at);
    if DECLARATION.is_match(start) {
        // The declaration's adjacent derives and serde attributes describe
        // its wire shape as much as the fields do.
        index = source[..index].rfind("\n\n").map_or(1, |at| at + 2);
    }
    Some(unversioned(&source[index..stop]))
}

fn surface(files: &Sources) -> BTreeMap<String, Surface> {
    let mut result = BTreeMap::new();
    let mut methods = Vec::new();
    for (path, source) in files.iter().filter(|(path, _)| !test_module(path)) {
        let source = production(source);
        methods.extend(
            METHOD
                .captures_iter(source)
                .map(|found| (path.clone(), found[1].to_owned())),
        );
        match ranges_of(path) {
            Some(ranges) => {
                let ranges = ranges
                    .iter()
                    .map(|(start, end)| range(source, start, end))
                    .collect();
                result.insert(path.clone(), Surface::Ranges(ranges));
            }
            // Includes serde declarations and the wire-facing implementation.
            None if CUSTOM.is_match(source) => {
                result.insert(path.clone(), Surface::Whole(unversioned(source)));
            }
            None => {}
        }
    }
    methods.sort();
    result.insert(
        "custom method declarations".to_owned(),
        Surface::Methods(methods),
    );
    result
}

fn version(source: &str) -> Option<u64> {
    VERSION.captures(source)?[1].parse().ok()
}

fn check(base: &Sources, current: &Sources) -> Result<()> {
    let protocol = format!("{LSP}protocol.rs");
    let old = base.get(&protocol).and_then(|source| version(source));
    let source = current
        .get(&protocol)
        .ok_or_else(|| anyhow!("Missing {protocol}"))?;
    let new = version(source)
        .filter(|&new| new >= 1)
        .ok_or_else(|| anyhow!("Missing positive editor protocol version"))?;
    let Some(old) = old else {
        return Ok(()); // Introduction of the protocol.
    };
    if new < old {
        bail!("Editor protocol version decreased");
    }
    let previous = surface(base);
    let candidate = surface(current);
    let changed: BTreeSet<&str> = previous
        .keys()
        .chain(candidate.keys())
        .filter(|path| previous.get(*path) != candidate.get(*path))
        .map(String::as_str)
        .collect();
    if !changed.is_empty() && new == old {
        let changed: Vec<&str> = changed.into_iter().collect();
        bail!(
            "Raise EDITOR_PROTOCOL for custom surface changes in:\n{}",
            changed.join("\n")
        );
    }
    Ok(())
}

fn universal_newlines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// The LSP sources and the listed service sources of the worktree at `root`.
fn files_now(root: &Path) -> Result<Sources> {
    let mut paths: Vec<String> = RANGES
        .iter()
        .map(|(path, _)| (*path).to_owned())
        .filter(|path| path.starts_with(SERVICE))
        .collect();
    let mut directories = vec![LSP.trim_end_matches('/').to_owned()];
    while let Some(directory) = directories.pop() {
        let Ok(entries) = std::fs::read_dir(root.join(&directory)) else {
            continue;
        };
        for entry in entries {
            let entry = entry.with_context(|| format!("listing {directory}"))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = format!("{directory}/{name}");
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                directories.push(path);
            } else if path.ends_with(".rs") {
                paths.push(path);
            }
        }
    }
    let mut sources = Sources::new();
    for path in paths {
        let file = root.join(&path);
        if file.is_file() {
            let source =
                std::fs::read_to_string(&file).with_context(|| format!("reading {path}"))?;
            sources.insert(path, universal_newlines(&source));
        }
    }
    Ok(sources)
}

fn git(root: &Path, args: &[&str]) -> Result<String> {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .stderr(Stdio::inherit())
        .output()
        .context("running git")?;
    if !output.status.success() {
        bail!("git {} failed: {}", args.join(" "), output.status);
    }
    let text = String::from_utf8(output.stdout).context("git printed non-UTF-8 text")?;
    Ok(universal_newlines(&text))
}

fn files_at(root: &Path, revision: &str) -> Result<Sources> {
    let listed = git(
        root,
        &["ls-tree", "-r", "--name-only", revision, LSP, SERVICE],
    )?;
    listed
        .lines()
        .filter(|path| {
            path.ends_with(".rs") && (path.starts_with(LSP) || ranges_of(path).is_some())
        })
        .map(|path| {
            let source = git(root, &["show", &format!("{revision}:{path}")])?;
            Ok((path.to_owned(), source))
        })
        .collect()
}
