// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The Markdown result a benchmark leaves for the CI job that runs it.

use std::fs::OpenOptions;
use std::io::Write as _;
use std::path::Path;

use anyhow::{Context, Result};

/// Print `markdown`, and append it to the file `$GITHUB_STEP_SUMMARY` names
/// when a CI job sets it.
pub fn emit(markdown: &str) -> Result<()> {
    let _ = writeln!(std::io::stdout(), "{markdown}");
    match std::env::var_os("GITHUB_STEP_SUMMARY") {
        Some(path) if !path.is_empty() => append(Path::new(&path), markdown),
        _ => Ok(()),
    }
}

/// Append `markdown` to the summary at `path`, which earlier steps of the job
/// may have written to.
fn append(path: &Path, markdown: &str) -> Result<()> {
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .and_then(|mut file| file.write_all(markdown.as_bytes()))
        .with_context(|| format!("writing the job summary {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_summary_keeps_what_earlier_steps_wrote() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("summary.md");
        append(&path, "## First\n").unwrap();
        append(&path, "## Second\n").unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "## First\n## Second\n"
        );
        assert!(append(&dir.path().join("missing/summary.md"), "").is_err());
    }
}
