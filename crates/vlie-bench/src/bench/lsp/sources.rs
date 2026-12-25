// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Choosing the source files a run measures, and what a run lacks when a
//! project has none or can't be read.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

/// The largest source file of `language` under `dir` with at most 5,000
/// lines, ties broken by path, so two runs measure the same file. `Ok(None)`
/// when every source was read and none is that short.
pub(crate) fn measured_file(dir: &Path, language: &str) -> Result<Option<PathBuf>> {
    measured_file_up_to(dir, language, 5000)
}

pub(super) fn measured_file_up_to(
    dir: &Path,
    language: &str,
    max_lines: usize,
) -> Result<Option<PathBuf>> {
    Ok(source_files(dir, language)?
        .into_iter()
        .filter(|(lines, _)| *lines <= max_lines)
        .max()
        .map(|(_, path)| path))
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

    /// The file `project`'s semantic-tokens rows are measured on, from its
    /// selection `found`. Only a complete selection that found none exempts
    /// the project from the rows.
    pub(super) fn tokens_file(
        &mut self,
        project: &str,
        gate: bool,
        found: Result<Option<PathBuf>>,
    ) -> Result<Option<PathBuf>> {
        let selected = self.selected(project, gate, found)?;
        if selected == Some(None) {
            self.without_tokens.push(project.to_owned());
        }
        Ok(selected.flatten())
    }
}
