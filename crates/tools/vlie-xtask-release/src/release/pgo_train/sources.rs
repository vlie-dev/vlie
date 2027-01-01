// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Deterministic source file and identifier selection for PGO/BOLT training.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::thread;
use std::time::Instant;

use anyhow::{Context, Result, anyhow, bail};
use regex::Regex;
use serde_json::{Value, json};

use super::TIMEOUT;
use crate::release::{universal_newlines, wait_until};

const IGNORED_KEYWORDS: &[&str] = &["return", "while", "switch", "catch", "super"];

/// Zero-based line and UTF-16 code unit offset in a source document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Position {
    /// Zero-based line index.
    pub line: usize,
    /// Zero-based UTF-16 code unit column.
    pub character: usize,
}

impl Position {
    /// Convert this position to an LSP JSON position object.
    pub fn to_json(self) -> Value {
        json!({ "line": self.line, "character": self.character })
    }
}

/// A source file a scenario works on, chosen the same way on each run.
#[derive(Debug)]
pub struct Source {
    pub path: PathBuf,
    pub name: String,
    pub text: String,
    pub language: &'static str,
    pub lines: Vec<String>,
}

impl Source {
    pub fn new(root: &Path, name: String, text: String) -> Self {
        let mut path = root.to_path_buf();
        for segment in name.split('/') {
            path.push(segment);
        }
        let language = if name.ends_with(".kt") {
            "kotlin"
        } else {
            "java"
        };
        let lines = text.split('\n').map(str::to_owned).collect();
        Self {
            path,
            name,
            text,
            language,
            lines,
        }
    }

    /// Positions of up to `count` identifiers, spread through the file.
    pub fn words(&self, count: usize) -> Vec<(Position, String)> {
        let ident_re = ident_regex();
        let mut found = Vec::new();
        let mut comment = false;
        for (row, line) in self.lines.iter().enumerate() {
            // A block comment need not start its lines with an asterisk.
            let inside = comment;
            let trimmed = line.trim_start();
            comment = if comment {
                !line.contains("*/")
            } else {
                trimmed.starts_with("/*") && !line.contains("*/")
            };
            if inside
                || trimmed.starts_with('*')
                || trimmed.starts_with('/')
                || trimmed.starts_with("import ")
                || trimmed.starts_with("package ")
            {
                continue;
            }
            if let Some(captures) = ident_re.captures(line)
                && let Some(m) = captures.get(1)
                && !IGNORED_KEYWORDS.contains(&m.as_str())
            {
                // LSP counts UTF-16 units.
                let column = line[..m.start()].encode_utf16().count();
                found.push((
                    Position {
                        line: row,
                        character: column + 1,
                    },
                    m.as_str().to_owned(),
                ));
            }
        }
        let step = (found.len() / count).max(1);
        found.into_iter().step_by(step).take(count).collect()
    }
}

fn ident_regex() -> &'static Regex {
    static IDENT_RE: OnceLock<Regex> = OnceLock::new();
    IDENT_RE.get_or_init(|| {
        Regex::new(r"\b([a-zA-Z_]\w{3,})\b\s*[(.]").unwrap_or_else(|_| unreachable!("static regex"))
    })
}

fn skip_source_regex() -> &'static Regex {
    static SKIP_RE: OnceLock<Regex> = OnceLock::new();
    SKIP_RE.get_or_init(|| {
        Regex::new(r"(?i)test|sample|example|benchmark")
            .unwrap_or_else(|_| unreachable!("static regex"))
    })
}

/// For each language, the production file nearest 400 lines and the next one,
/// which a tracked file list and a tie on the name make repeatable.
pub fn sources(root: &Path) -> Result<Vec<Source>> {
    let mut child = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["ls-files", "-z", "*.java", "*.kt"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("spawning git ls-files")?;

    let mut stdout = child.stdout.take().context("missing git ls-files stdout")?;
    let mut stderr = child.stderr.take().context("missing git ls-files stderr")?;
    let out_handle = thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.read_to_end(&mut buf);
        buf
    });
    let err_handle = thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stderr.read_to_end(&mut buf);
        buf
    });

    let status = wait_until(&mut child, Instant::now() + TIMEOUT)?;
    let stdout_bytes = out_handle
        .join()
        .map_err(|_| anyhow!("git ls-files stdout reader panicked"))?;
    let stderr_bytes = err_handle
        .join()
        .map_err(|_| anyhow!("git ls-files stderr reader panicked"))?;
    if !status.success() {
        bail!(
            "git ls-files failed: {}",
            String::from_utf8_lossy(&stderr_bytes)
        );
    }

    let stdout_text = String::from_utf8(stdout_bytes).context("decoding git ls-files output")?;
    let mut names: Vec<&str> = stdout_text.split('\0').filter(|n| !n.is_empty()).collect();
    names.sort_unstable();

    let skip_re = skip_source_regex();
    let main_files: Vec<&str> = names
        .into_iter()
        .filter(|name| !skip_re.is_match(name))
        .collect();

    let mut chosen = Vec::new();
    for suffix in [".java", ".kt"] {
        let mut ranked: Vec<(usize, &str, String)> = Vec::new();
        for &name in &main_files {
            if !name.ends_with(suffix) {
                continue;
            }
            let Ok(raw) = fs::read_to_string(root.join(name)) else {
                continue;
            };
            let text = universal_newlines(&raw);
            let newlines = text.bytes().filter(|&b| b == b'\n').count();
            ranked.push((newlines.abs_diff(400), name, text));
            // Only the two nearest so far keep their text.
            ranked.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));
            ranked.truncate(2);
        }
        for (_, name, text) in ranked {
            chosen.push(Source::new(root, name.to_owned(), text));
        }
    }

    if chosen.is_empty() {
        let root_name = root.file_name().map_or_else(
            || root.display().to_string(),
            |n| n.to_string_lossy().into(),
        );
        bail!("{root_name} has no source file to work on");
    }
    Ok(chosen)
}

/// One file of each language (the first in `files` for each language), preserving
/// the reverse-deduplication order used by the training workload.
pub fn first_per_language(files: &[Source]) -> Vec<&Source> {
    let mut chosen: Vec<(&'static str, &Source)> = Vec::new();
    for source in files.iter().rev() {
        if let Some(slot) = chosen.iter_mut().find(|(lang, _)| *lang == source.language) {
            slot.1 = source;
        } else {
            chosen.push((source.language, source));
        }
    }
    chosen.into_iter().map(|(_, s)| s).collect()
}

