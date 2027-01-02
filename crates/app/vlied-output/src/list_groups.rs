// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `vlie check --list-groups`: renders what `.vlie.toml` makes of each
//! diagnostic group and theme (`SPC-0250`). It reads no source.

use std::io::{self, Write};
use std::path::Path;

use vlie::cli::OutputFormat;
use vlie_workspace::{LintListing, ListedSet};

use crate::project_cli;
use crate::streams::{emit, report};

/// Prints the listing of the workspace at `project_dir`, and returns the exit
/// code: `2` if the configuration or the output fails.
pub fn run(project_dir: &Path, config_path: Option<&Path>, format: OutputFormat) -> i32 {
    if !matches!(
        format,
        OutputFormat::Text | OutputFormat::Compact | OutputFormat::Json
    ) {
        return project_cli::report_failure(format_args!(
            "--list-groups prints only the text, compact and json formats"
        ));
    }
    if !project_dir.is_dir() {
        return project_cli::report_failure(format_args!(
            "project directory {} is not a directory",
            project_dir.display()
        ));
    }
    let config = match config_path {
        Some(path) => vlie_sync_dispatch::load(path),
        None => vlie_sync_dispatch::load_from(project_dir),
    };
    let config = match config {
        Ok(config) => config,
        Err(error) => {
            return project_cli::report_failure(project_cli::format_error_chain(&error));
        }
    };
    for warning in config.lint.unknown_group_warnings() {
        report(format_args!("Warning: {warning}"));
    }
    let listing = vlie_workspace::lint_listing(&config);
    let mut out = Vec::new();
    if let Err(error) = write(&mut out, &listing, format) {
        return project_cli::report_failure(format_args!("cannot write the listing: {error}"));
    }
    let rendered = String::from_utf8_lossy(&out);
    match emit(format_args!("{rendered}")) {
        Ok(()) => 0,
        Err(code) => code,
    }
}

fn write(out: &mut impl Write, listing: &LintListing, format: OutputFormat) -> io::Result<()> {
    if format == OutputFormat::Json {
        serde_json::to_writer(&mut *out, listing)?;
        return writeln!(out);
    }
    write_sets(out, "[lint.groups]", &listing.groups)?;
    writeln!(out)?;
    write_sets(out, "[lint.categories]", &listing.categories)
}

fn write_sets(out: &mut impl Write, table: &str, sets: &[ListedSet]) -> io::Result<()> {
    writeln!(out, "{table}")?;
    for set in sets {
        match set.configured {
            Some(setting) => writeln!(out, "{} = \"{setting}\"", set.name)?,
            None => writeln!(out, "{}", set.name)?,
        }
        for code in &set.members {
            writeln!(out, "  {}  {:<11}  {}", code.code, code.level, code.setting)?;
        }
    }
    Ok(())
}
