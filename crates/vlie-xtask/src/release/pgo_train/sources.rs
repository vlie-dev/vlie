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

/// Zero-based line and UTF-16 code unit offset in a source document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Position {
    /// Zero-based line index.
    pub(super) line: usize,
    /// Zero-based UTF-16 code unit column.
    pub(super) character: usize,
}

impl Position {
    /// Convert this position to an LSP JSON position object.
    pub(super) fn to_json(self) -> Value {
        json!({ "line": self.line, "character": self.character })
    }
}

/// Normalize CRLF and lone CR line endings to LF, matching Python's universal newlines.
fn normalize_newlines(raw: &str) -> String {
    raw.replace("\r\n", "\n").replace('\r', "\n")
}

/// A source file a scenario works on, chosen the same way on each run.
#[derive(Debug)]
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
            let text = normalize_newlines(&raw);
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

/// Convert an absolute filesystem path into a `file://` URI string.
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

    #[test]
    fn normalize_newlines_handles_lf_crlf_and_lone_cr() {
        let lf = "class A {\n    void run() {\n        alpha();\n    }\n}\n";
        let crlf = lf.replace('\n', "\r\n");
        let cr = lf.replace('\n', "\r");
        assert_eq!(normalize_newlines(lf), lf);
        assert_eq!(normalize_newlines(&crlf), lf);
        assert_eq!(normalize_newlines(&cr), lf);

        let root = Path::new("/root");
        let from_lf = Source::new(root, "src/A.java".to_owned(), normalize_newlines(lf));
        let from_crlf = Source::new(root, "src/A.java".to_owned(), normalize_newlines(&crlf));
        let from_cr = Source::new(root, "src/A.java".to_owned(), normalize_newlines(&cr));
        assert_eq!(from_lf.lines, from_crlf.lines);
        assert_eq!(from_lf.lines, from_cr.lines);
        assert_eq!(from_lf.words(4), from_crlf.words(4));
        assert_eq!(from_lf.words(4), from_cr.words(4));
        assert_eq!(from_lf.path, root.join("src").join("A.java"));
    }

    fn git_init_and_add(root: &Path) -> Result<()> {
        assert!(
            Command::new("git")
                .args(["init", "-q", "--template="])
                .arg(root)
                .status()?
                .success()
        );
        assert!(
            Command::new("git")
                .arg("-C")
                .arg(root)
                .args(["add", "."])
                .status()?
                .success()
        );
        Ok(())
    }

    fn lines_with_ending(count: usize, sep: &str) -> String {
        use std::fmt::Write as _;
        let mut out = String::new();
        for i in 0..count {
            let _ = write!(out, "call{i}();{sep}");
        }
        out
    }

    #[test]
    fn sources_ranks_competing_files_with_tie_break_filters_and_line_endings() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().join("proj");
        let pkg = root.join("pkg");
        fs::create_dir_all(&pkg)?;

        // Competing Java files using CR, CRLF, and LF line endings.
        fs::write(pkg.join("Closest.java"), lines_with_ending(398, "\r"))?;
        fs::write(pkg.join("TieA.java"), lines_with_ending(390, "\r\n"))?;
        fs::write(pkg.join("TieB.java"), lines_with_ending(410, "\n"))?;
        fs::write(pkg.join("Far.java"), lines_with_ending(50, "\n"))?;

        // Ignored categories (case-insensitive) at exact 400 lines.
        for ignored in [
            "MyTest.java",
            "SampleApp.java",
            "EXAMPLE.java",
            "BenchmarkRunner.java",
        ] {
            fs::write(pkg.join(ignored), lines_with_ending(400, "\n"))?;
        }

        // Invalid UTF-8 file must be skipped rather than failing selection.
        fs::write(pkg.join("BadUtf8.java"), [0xff, 0xfe, b'\n'])?;

        // Competing Kotlin files with lone CR and LF endings.
        fs::write(pkg.join("First.kt"), lines_with_ending(401, "\r"))?;
        fs::write(pkg.join("Second.kt"), lines_with_ending(395, "\n"))?;
        fs::write(pkg.join("Third.kt"), lines_with_ending(10, "\n"))?;

        git_init_and_add(&root)?;

        let chosen = sources(&root)?;
        let names: Vec<&str> = chosen.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "pkg/Closest.java",
                "pkg/TieA.java",
                "pkg/First.kt",
                "pkg/Second.kt",
            ]
        );
        assert!(!chosen[0].text.contains('\r'));
        assert!(!chosen[1].text.contains('\r'));
        assert!(!chosen[2].text.contains('\r'));
        assert_eq!(chosen[0].path, root.join("pkg").join("Closest.java"));
        Ok(())
    }

    #[test]
    fn sources_fails_when_no_eligible_sources_exist() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().join("emptyproj");
        fs::create_dir_all(&root)?;
        fs::write(root.join("OnlyTest.java"), "class OnlyTest {}\n")?;
        git_init_and_add(&root)?;

        let err = sources(&root).unwrap_err();
        assert!(
            err.to_string()
                .contains("emptyproj has no source file to work on"),
            "{err:#}"
        );
        Ok(())
    }
}
