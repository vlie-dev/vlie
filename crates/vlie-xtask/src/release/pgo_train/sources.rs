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
use url::Url;

use super::TIMEOUT;
use crate::release::wait_until;

const IGNORED_KEYWORDS: &[&str] = &["return", "while", "switch", "catch", "super"];

#[derive(Clone, Copy)]
pub(super) struct Position {
    pub(super) line: usize,
    pub(super) character: usize,
}

impl Position {
    pub(super) fn to_json(self) -> Value {
        json!({ "line": self.line, "character": self.character })
    }
}

/// A source file a scenario works on, chosen the same way on each run.
pub(super) struct Source {
    pub(super) path: PathBuf,
    pub(super) name: String,
    pub(super) text: String,
    pub(super) language: &'static str,
    pub(super) lines: Vec<String>,
}

impl Source {
    fn new(root: &Path, name: String, text: String) -> Self {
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
    pub(super) fn words(&self, count: usize) -> Vec<(Position, String)> {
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
pub(super) fn sources(root: &Path) -> Result<Vec<Source>> {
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
            let text = raw.replace("\r\n", "\n");
            let newlines = text.bytes().filter(|&b| b == b'\n').count();
            ranked.push((newlines.abs_diff(400), name, text));
        }
        ranked.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));
        for (_, name, text) in ranked.into_iter().take(2) {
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
pub(super) fn first_per_language(files: &[Source]) -> Vec<&Source> {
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

pub(super) fn file_uri(path: &Path) -> Result<String> {
    Url::from_file_path(path)
        .map(Url::into)
        .map_err(|()| anyhow!("cannot turn {} into a file URI", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_skips_comments_imports_and_keywords_and_counts_utf16() {
        let text = "\
package demo;
import foo.bar();
/* start comment
   hiddenCall();
*/
class A {
    void f() {
        return(1);
        while(true) {}
        String s = \"😀\"; alpha();
        beta.call();
        gamma();
    }
}
";
        let source = Source::new(Path::new("/root"), "src/A.java".to_owned(), text.to_owned());
        let words = source.words(2);
        assert_eq!(words.len(), 2);
        assert_eq!(words[0].1, "alpha");
        assert_eq!(words[0].0.line, 9);
        // UTF-16 length of `        String s = "😀"; ` is 25 (emoji is 2 code units), +1 = 26.
        assert_eq!(words[0].0.character, 26);
        assert_eq!(words[1].1, "beta");
        assert_eq!(words[1].0.line, 10);
    }

    #[test]
    fn first_per_language_preserves_reverse_dedup_order() {
        let files = vec![
            Source::new(Path::new("/root"), "A.java".to_owned(), String::new()),
            Source::new(Path::new("/root"), "B.java".to_owned(), String::new()),
            Source::new(Path::new("/root"), "C.kt".to_owned(), String::new()),
            Source::new(Path::new("/root"), "D.kt".to_owned(), String::new()),
        ];
        let picked: Vec<&str> = first_per_language(&files)
            .into_iter()
            .map(|s| s.name.as_str())
            .collect();
        assert_eq!(picked, vec!["C.kt", "A.java"]);
    }
}
