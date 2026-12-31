// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a step tells GitHub Actions: its outputs, the environment of the steps
//! after it, and the summary page of the run. Outside a workflow, where the
//! runner names no file for them, they go to standard output.

use std::fs::OpenOptions;
use std::io::Write as _;

use anyhow::{Context, Result, ensure};

/// Sets the output `name` of the step.
pub(crate) fn output(name: &str, value: &str) -> Result<()> {
    assignment("GITHUB_OUTPUT", name, value)
}

/// Sets a variable for the steps after this one.
pub(crate) fn environment(name: &str, value: &str) -> Result<()> {
    assignment("GITHUB_ENV", name, value)
}

/// Puts `directory` in front of the `PATH` of the steps after this one.
pub(crate) fn path(directory: &str) -> Result<()> {
    append("GITHUB_PATH", directory)
}

/// Adds Markdown to the summary page.
pub(crate) fn summary(markdown: &str) -> Result<()> {
    append("GITHUB_STEP_SUMMARY", markdown)
}

fn assignment(file: &str, name: &str, value: &str) -> Result<()> {
    ensure!(
        !value.contains(['\n', '\r']),
        "the value of {name} has more than one line"
    );
    append(file, &format!("{name}={value}"))
}

/// Appends `text` as lines to the file that the variable `file` names.
fn append(file: &str, text: &str) -> Result<()> {
    let Some(path) = std::env::var_os(file).filter(|path| !path.is_empty()) else {
        println!("{text}");
        return Ok(());
    };
    OpenOptions::new()
        .append(true)
        .create(true)
        .open(&path)
        .and_then(|mut file| writeln!(file, "{text}"))
        .with_context(|| format!("writing {}", path.display()))
}
