// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! javac's own command line, run so that each diagnostic names its file by
//! its full path, and what such a run's output says.

use std::fs;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};

use super::check::first_line;
use super::parse::{Level, ToolDiagnostic, parse_javac_line};

/// The launcher that runs javac's own command line and prints each raw
/// diagnostic with its file's full path (ADR-0576).
const FULL_PATH_JAVAC: &str = include_str!("FullPathJavac.java");

/// The `jdk.compiler` packages [`FULL_PATH_JAVAC`] reads.
const FULL_PATH_JAVAC_EXPORTS: &[&str] = &[
    "com.sun.tools.javac.api",
    "com.sun.tools.javac.file",
    "com.sun.tools.javac.main",
    "com.sun.tools.javac.util",
];

/// The arguments that open the launcher's packages.
fn exports() -> impl Iterator<Item = String> {
    FULL_PATH_JAVAC_EXPORTS.iter().flat_map(|package| {
        [
            "--add-exports".to_string(),
            format!("jdk.compiler/{package}=ALL-UNNAMED"),
        ]
    })
}

/// One JDK's javac behind [`FULL_PATH_JAVAC`].
pub(super) struct FullPathJavac {
    java: PathBuf,
    classes: PathBuf,
}

impl FullPathJavac {
    /// Compiles the launcher with `javac` into `classes`. Each JDK needs its
    /// own, because a toolchain's older `java` can't load the launcher a
    /// newer javac compiled (REQ-7063).
    pub(super) fn build(javac: &Path, classes: PathBuf) -> Result<Self> {
        fs::create_dir_all(&classes).with_context(|| format!("creating {}", classes.display()))?;
        let source = classes.join("FullPathJavac.java");
        fs::write(&source, FULL_PATH_JAVAC)
            .with_context(|| format!("writing {}", source.display()))?;
        let output = Command::new(javac)
            .args(exports())
            .arg("-d")
            .arg(&classes)
            .arg(&source)
            .output()
            .with_context(|| format!("running {}", javac.display()))?;
        if !output.status.success() {
            bail!(
                "compiling {}: {}",
                source.display(),
                String::from_utf8_lossy(&output.stderr)
            );
        }
        let java = javac.with_file_name(format!("java{}", std::env::consts::EXE_SUFFIX));
        Ok(Self { java, classes })
    }

    /// The command that takes javac's arguments. Its output is UTF-8 in any
    /// locale, so a path prints as it is.
    pub(super) fn command(&self) -> Command {
        let mut command = Command::new(&self.java);
        command
            .args(["-Dstdout.encoding=UTF-8", "-Dstderr.encoding=UTF-8"])
            .args(exports())
            .arg("-cp")
            .arg(&self.classes)
            .arg("FullPathJavac");
        command
    }
}

/// Writes `sources` as a javac argument file at `path`.
pub(super) fn write_argfile(path: &Path, sources: &[PathBuf]) -> Result<()> {
    let write = || -> std::io::Result<()> {
        let mut file = BufWriter::new(fs::File::create(path)?);
        for source in sources {
            let quoted = source.display().to_string();
            let quoted = quoted.replace('\\', "\\\\").replace('"', "\\\"");
            writeln!(file, "\"{quoted}\"")?;
        }
        file.flush()
    };
    write().with_context(|| format!("writing {}", path.display()))
}

/// Whether `line` is a javac diagnostic at error level, whatever it names.
fn is_error(line: &str) -> bool {
    line.starts_with("- compiler.err.") || line.contains(": compiler.err.")
}

/// Why a javac run gave no verdict, or `None` when it compiled its files or
/// rejected them.
///
/// A run that compiled exits `0` or `1` and prints an error with a `1`. javac
/// reports a bad command line, such as a release it doesn't support, with
/// `CMDERR` and plain `error: …` text even under `-XDrawDiagnostics`, which no
/// diagnostic parser reads, and exits with `SYSERR` or `ABNORMAL` after an
/// exception of its own. A JVM that can't start javac exits with `1` as well,
/// so an error exit that names no error is no rejection.
pub(super) fn failure(code: Option<i32>, text: &str) -> Option<Vec<String>> {
    match code {
        Some(0) => return None,
        Some(1) if text.lines().any(is_error) => return None,
        Some(1) => {
            return Some(vec![format!(
                "javac exited with 1 and printed no error{}",
                first_line(text)
            )]);
        }
        _ => {}
    }
    let mut lines: Vec<String> = text
        .lines()
        .filter(|l| l.starts_with("error:") || l.starts_with("- compiler.err."))
        .map(str::to_string)
        .collect();
    if lines.is_empty() {
        let printed = first_line(text);
        lines.push(match code {
            Some(code) => format!("javac exited with {code}{printed}"),
            None => format!("javac was killed by a signal{printed}"),
        });
    }
    Some(lines)
}

/// The errors and warnings one javac run printed, by what each names.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Printed {
    /// Those at a line of a file, which the diagnostic names by the path
    /// javac read it from.
    pub(super) placed: Vec<ToolDiagnostic>,
    /// Those that name nothing, `- compiler.err.module.not.found: x` among
    /// them, without the dash.
    pub(super) unattributed: Vec<String>,
    /// The level and key of each that names a class file.
    pub(super) of_class_files: Vec<(Level, String)>,
}

impl Printed {
    /// Reads a run's whole output.
    pub(super) fn read(text: &str) -> Self {
        let mut printed = Self::default();
        for line in text.lines() {
            if let Some(diagnostic) = parse_javac_line(line) {
                printed.placed.push(diagnostic);
            } else if let Some(rest) = line.strip_prefix("- ") {
                if level_of(rest).is_some() {
                    printed.unattributed.push(rest.to_string());
                }
            } else if let Some((_, rest)) = line.split_once(":-:-: ")
                && let Some(level) = level_of(rest)
            {
                printed.of_class_files.push((level, key_of(rest)));
            }
        }
        printed
    }
}

/// The key a raw diagnostic `text` starts with.
pub(super) fn key_of(text: &str) -> String {
    text.split(':').next().unwrap_or(text).trim().to_string()
}

/// The level of a raw diagnostic `text`, or `None` for a note.
pub(super) fn level_of(text: &str) -> Option<Level> {
    if text.starts_with("compiler.err.") {
        Some(Level::Error)
    } else if text.starts_with("compiler.warn.") {
        Some(Level::Warning)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// REQ-9809: a run that ended before it compiled, or as nothing javac
    /// does, holds no verdict.
    #[test]
    fn only_an_exit_with_its_verdict_is_no_failure() {
        let rejected = "/p/A.java:1:1: compiler.err.cant.resolve: x\n1 error\n";
        assert_eq!(failure(Some(0), ""), None);
        assert_eq!(failure(Some(1), rejected), None);
        assert_eq!(
            failure(Some(1), "- compiler.err.warnings.and.werror\n"),
            None
        );
        let missing = "Error: Could not find or load main class FullPathJavac\n";
        assert_eq!(
            failure(Some(1), missing),
            Some(vec![
                "javac exited with 1 and printed no error: Error: Could not find or load main \
                 class FullPathJavac"
                    .to_string()
            ])
        );
        let warned = "/p/A.java:1:1: compiler.warn.raw.class.use: x\n";
        assert!(failure(Some(1), warned).is_some());
    }

    /// REQ-9809: a run javac exits from before compiling reports its
    /// `error:` lines; one that compiled, with or without errors, reports none.
    #[test]
    fn a_run_javac_did_not_start_is_a_failure() {
        let usage = "error: release version 26 not supported\nUsage: javac <options> <source files>\nuse --help for a list of possible options\n";
        assert_eq!(
            failure(Some(2), usage),
            Some(vec!["error: release version 26 not supported".to_string()])
        );
        let removed = "- compiler.warn.source.no.bootclasspath: 7\n- compiler.err.option.removed.source: 7, 8\n";
        assert_eq!(
            failure(Some(2), removed),
            Some(vec![
                "- compiler.err.option.removed.source: 7, 8".to_string()
            ])
        );
        assert_eq!(
            failure(Some(4), ""),
            Some(vec!["javac exited with 4".to_string()])
        );
        assert_eq!(
            failure(
                Some(3),
                "\nAn exception has occurred in the compiler\n  at x\n"
            ),
            Some(vec![
                "javac exited with 3: An exception has occurred in the compiler".to_string()
            ])
        );
        assert_eq!(
            failure(None, "Terminated\n"),
            Some(vec!["javac was killed by a signal: Terminated".to_string()])
        );
        assert_eq!(
            failure(Some(1), "A.java:1:1: compiler.err.x\n1 error\n"),
            None
        );
        assert_eq!(failure(Some(0), ""), None);
    }

    /// REQ-9791: a diagnostic that names no line of a file is kept by its key.
    #[test]
    fn a_diagnostic_is_read_by_what_it_names() {
        let printed = Printed::read(
            "/p/A.java:1:2: compiler.err.cant.resolve: x\n\
             - compiler.warn.option.obsolete.source: 8\n\
             X.class:-:-: compiler.warn.annotation.method.not.found: a, b\n\
             - compiler.note.unchecked.filename: A.java\n\
             1 error\n",
        );
        assert_eq!(printed.placed.len(), 1);
        assert_eq!(
            printed.unattributed,
            ["compiler.warn.option.obsolete.source: 8"]
        );
        assert_eq!(
            printed.of_class_files,
            [(
                Level::Warning,
                "compiler.warn.annotation.method.not.found".to_string()
            )]
        );
    }
}
