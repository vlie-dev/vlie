// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Choosing the source files a run measures, and what a run lacks when a
//! project has none or can't be read.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use super::tokens;

/// The most lines of a document the requests are measured on.
pub(super) const LARGEST_DOCUMENT_LINES: usize = 5000;

/// The largest source file of `language` under `dir` with at most
/// [`LARGEST_DOCUMENT_LINES`] lines. `Ok(None)` when every source was read and
/// none is that short.
pub(crate) fn measured_file(dir: &Path, language: &str) -> Result<Option<PathBuf>> {
    let sources = source_files(dir, language)?;
    Ok(largest_up_to(&sources, LARGEST_DOCUMENT_LINES).map(Path::to_path_buf))
}

/// The largest of `sources` with at most `max_lines` lines, ties broken by
/// path, so two runs measure the same file.
pub(super) fn largest_up_to(sources: &[(usize, PathBuf)], max_lines: usize) -> Option<&Path> {
    sources
        .iter()
        .filter(|(lines, _)| *lines <= max_lines)
        .max()
        .map(|(_, path)| path.as_path())
}

/// Each source file of `language` under `dir`, outside its `build`
/// directories, with its line count.
///
/// # Errors
///
/// Returns `Err` when a directory or a file can't be read, because a choice
/// from the others could measure another file, or none.
pub(super) fn source_files(dir: &Path, language: &str) -> Result<Vec<(usize, PathBuf)>> {
    source_files_with(dir, language, |path| std::fs::read_to_string(path))
}

/// [`source_files`], with each file's text from `read`. A file that isn't
/// UTF-8 is left out, as a session opens a document with its text.
pub(super) fn source_files_with(
    dir: &Path,
    language: &str,
    read: impl Fn(&Path) -> std::io::Result<String>,
) -> Result<Vec<(usize, PathBuf)>> {
    let mut files = Vec::new();
    let sources = walkdir::WalkDir::new(dir)
        .into_iter()
        .filter_entry(|entry| entry.depth() == 0 || entry.file_name() != "build");
    for entry in sources {
        let entry = entry.with_context(|| format!("listing the sources of {}", dir.display()))?;
        if !entry.file_type().is_file()
            || entry
                .path()
                .extension()
                .is_none_or(|found| found != language)
        {
            continue;
        }
        match read(entry.path()) {
            Ok(text) => files.push((text.lines().count(), entry.into_path())),
            Err(error) if error.kind() == std::io::ErrorKind::InvalidData => {}
            Err(error) => {
                return Err(error).with_context(|| format!("reading {}", entry.path().display()));
            }
        }
    }
    Ok(files)
}

/// Why figures of a run are missing.
#[derive(Default)]
pub(super) struct Gaps {
    /// What went wrong. Any fails the gate.
    pub(super) failures: Vec<String>,
    /// The projects whose sources were all read and none has the size the
    /// semantic-tokens rows are measured on, so the gate omits those rows.
    pub(super) without_tokens: Vec<String>,
}

impl Gaps {
    /// What a selection of `project`'s source files found. One that failed
    /// tells nothing of what is there, so under the `gate` it counts as a
    /// failure and gives `None`, and otherwise it ends the command.
    pub(super) fn selected<T>(
        &mut self,
        project: &str,
        gate: bool,
        found: Result<T>,
    ) -> Result<Option<T>> {
        match found {
            Ok(found) => Ok(Some(found)),
            Err(error) if gate => {
                self.failures.push(format!("{project}: {error:#}"));
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    /// The file `project`'s semantic-tokens rows are measured on. `sources` is
    /// every source file of the project, so finding none exempts it from the
    /// rows.
    pub(super) fn tokens_file<'a>(
        &mut self,
        project: &str,
        sources: &'a [(usize, PathBuf)],
    ) -> Option<&'a Path> {
        let file = tokens::nearest(sources);
        if file.is_none() {
            self.without_tokens.push(project.to_owned());
        }
        file
    }
}
