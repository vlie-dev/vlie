// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `vlie init`: the commented default `.vlie.toml` it writes (REQ-8862).
//!
//! The template is the checked-in `init_template.toml`. A line that starts
//! `## ` is a note; a line that starts `# ` is a setting or table at its
//! default, commented out. Removing the `# ` from every such line gives a
//! file that sets each default explicitly, which the tests below parse and
//! compare against the defaults the resolvers apply.

use std::fmt::Write as _;
use std::fs::OpenOptions;
use std::io::{self, Write as _};
use std::path::Path;

use vlie_sync_dispatch::BuildSystemOverride;
use vlie_sync_dispatch::config::CONFIG_FILE_NAME;

/// The template: documented workspace tables and keys, commented out at their defaults.
const TEMPLATE: &str = include_str!("init_template.toml");

/// What the flags of `vlie init` select.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InitOptions {
    pub build_system: Option<BuildSystemOverride>,
    pub java_version: Option<u8>,
    /// Sets `[project].kotlin_version` to the latest supported release.
    pub kotlin: bool,
}

/// Renders the file `options` select: the template with each selected value
/// uncommented and set.
pub fn render(options: InitOptions) -> String {
    let mut out = String::with_capacity(TEMPLATE.len() + 128);
    if let Some(build_system) = options.build_system {
        let name = match build_system {
            BuildSystemOverride::Gradle => "gradle",
            BuildSystemOverride::Maven => "maven",
            BuildSystemOverride::Bazel => "bazel",
        };
        let _ = writeln!(
            out,
            "## Build system: {name} (vlie sync --build-system {name})."
        );
    }
    let select = options.java_version.is_some() || options.kotlin;
    for line in TEMPLATE.lines() {
        if line == "# [project]" && select {
            let _ = writeln!(out, "[project]");
        } else if line.starts_with("# java_version = ")
            && let Some(version) = options.java_version
        {
            let _ = writeln!(out, "java_version = {version}");
        } else if line.starts_with("# kotlin_version = ") && options.kotlin {
            let latest = vlie_core::KotlinVersion::LATEST;
            let _ = writeln!(out, "kotlin_version = \"{latest}\"");
        } else {
            let _ = writeln!(out, "{line}");
        }
    }
    out
}

/// Writes `.vlie.toml` in `dir`.
///
/// # Errors
///
/// Fails with [`io::ErrorKind::AlreadyExists`], leaving the file as it was,
/// when `dir` holds a `.vlie.toml`, and with the underlying I/O error when
/// `dir` is missing or unwritable or the write fails.
pub fn write(dir: &Path, options: InitOptions) -> io::Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(dir.join(CONFIG_FILE_NAME))?;
    file.write_all(render(options).as_bytes())
}
