// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a step tells GitHub Actions: its outputs, the environment of the steps
//! after it, and the summary page of the run. Outside a workflow, where the
//! runner names no file for them, they go to standard output.

use std::fs::OpenOptions;
use std::io::Write as _;

use anyhow::{Context, Result, ensure};

/// Sets the output `name` of the step.
pub fn output(name: &str, value: &str) -> Result<()> {
    write_message(&Message::Output { name, value }, append)
}

/// Sets a variable for the steps after this one.
pub fn environment(name: &str, value: &str) -> Result<()> {
    write_message(&Message::Environment { name, value }, append)
}

/// Puts `directory` in front of the `PATH` of the steps after this one.
pub fn path(directory: &str) -> Result<()> {
    write_message(&Message::Path(directory), append)
}

/// Adds Markdown to the summary page.
pub fn summary(markdown: &str) -> Result<()> {
    write_message(&Message::Summary(markdown), append)
}

/// A message for the next workflow step or the current run's summary.
pub enum Message<'a> {
    /// A named step output.
    Output {
        /// The output name.
        name: &'a str,
        /// The output value.
        value: &'a str,
    },
    /// A variable for later steps.
    Environment {
        /// The variable name.
        name: &'a str,
        /// The variable value.
        value: &'a str,
    },
    /// A directory to prepend to PATH.
    Path(&'a str),
    /// Markdown for the current run's summary page.
    Summary(&'a str),
}

/// Validates a message and delivers its text to the selected destination.
/// The sink appends the terminating newline when persisting the message.
///
/// # Errors
///
/// Rejects invalid single-line assignments or paths and propagates the
/// sink's error.
pub fn write_message(
    message: &Message<'_>,
    sink: impl FnOnce(&str, &str) -> Result<()>,
) -> Result<()> {
    let (destination, name, value) = match message {
        Message::Output { name, value } => ("GITHUB_OUTPUT", name, value),
        Message::Environment { name, value } => ("GITHUB_ENV", name, value),
        Message::Path(directory) => {
            ensure!(
                !directory.is_empty() && !directory.contains(['\n', '\r', '\0']),
                "invalid path"
            );
            return sink("GITHUB_PATH", directory);
        }
        Message::Summary(markdown) => return sink("GITHUB_STEP_SUMMARY", markdown),
    };
    ensure!(
        !name.trim().is_empty() && !name.contains(['\n', '\r', '\0', '=']) && !name.contains("<<"),
        "invalid assignment name"
    );
    ensure!(
        !value.contains(['\n', '\r', '\0']),
        "the value of {name} has more than one line"
    );
    sink(destination, &format!("{name}={value}"))
}

/// Appends `text` as lines to the file that the variable `file` names.
fn append(file: &str, text: &str) -> Result<()> {
    let Some(path) = std::env::var_os(file).filter(|path| !path.is_empty()) else {
        let _ = writeln!(std::io::stdout(), "{text}");
        return Ok(());
    };
    OpenOptions::new()
        .append(true)
        .create(true)
        .open(&path)
        .and_then(|mut file| writeln!(file, "{text}"))
        .with_context(|| format!("writing {}", path.display()))
}
