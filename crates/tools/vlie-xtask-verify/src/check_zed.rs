// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask check-zed`: check the Zed extension against the grammar pins
//! and the server version.

use std::collections::BTreeSet;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result};
use toml::{Table, Value};

use vlie_xtask_core::filesystem::{OsFiles, ReadFileSystem};
use vlie_xtask_core::workspace::workspace_root;

/// Arguments for `cargo xtask check-zed`.
#[derive(clap::Args)]
pub struct CheckZedArgs {
    /// The repository to check, by default the current one.
    #[arg(long)]
    root: Option<PathBuf>,
}

/// Checks the Zed extension manifest against grammar pins and server version.
///
/// # Errors
/// Reports an unavailable workspace or unreadable or malformed source
/// document.
pub fn run(args: CheckZedArgs) -> Result<ExitCode> {
    let root = match args.root {
        Some(root) => root,
        None => workspace_root()?,
    };
    let found = inspect(&root, &OsFiles)?;
    for message in &found {
        let _ = writeln!(std::io::stderr(), "error: {message}");
    }
    Ok(if found.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn quoted(value: Option<&str>) -> String {
    match value {
        None => "None".to_owned(),
        Some(text) if text.contains('\'') => format!("\"{text}\""),
        Some(text) => format!("'{text}'"),
    }
}

fn string<'a>(value: Option<&'a Value>, key: &str) -> Option<&'a str> {
    value?.get(key)?.as_str()
}

/// Every way the extension disagrees with the pins and the server version.
/// The reader supplies the text of each repository-relative document.
///
/// # Errors
/// Returns an error when a required document cannot be read or parsed, or
/// when the authoritative pin or workspace version is missing.
pub fn inspect(root: &Path, fs: &impl ReadFileSystem) -> Result<Vec<String>> {
    let load = |path: &str| -> Result<Table> {
        let path = root.join(path);
        let text = fs
            .read_text(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))
    };
    let mut found = Vec::new();
    let extension = load("editors/zed/extension.toml")?;
    let pins_file = load("grammars/tree-sitter/pins.toml")?;
    let pins = pins_file
        .get("grammars")
        .and_then(Value::as_table)
        .context("pins.toml has no [grammars]")?;
    let empty_grammars = Table::new();
    let grammars = extension
        .get("grammars")
        .and_then(Value::as_table)
        .unwrap_or(&empty_grammars);

    let names: BTreeSet<&String> = pins.keys().chain(grammars.keys()).collect();
    for name in names {
        match (pins.get(name), grammars.get(name)) {
            (_, None) => found.push(format!(
                "extension.toml has no [grammars.{name}] for a pinned grammar"
            )),
            (None, _) => found.push(format!(
                "extension.toml's [grammars.{name}] has no pin in pins.toml"
            )),
            (Some(pin), Some(grammar)) => {
                for key in ["repository", "commit"] {
                    let pinned = string(Some(pin), key)
                        .with_context(|| format!("pins.toml's [grammars.{name}] has no {key}"))?;
                    let named = string(Some(grammar), key);
                    if named != Some(pinned) {
                        found.push(format!(
                            "[grammars.{name}] {key} is {} in extension.toml but {} in pins.toml",
                            quoted(named),
                            quoted(Some(pinned))
                        ));
                    }
                }
            }
        }
    }

    let lock = load("editors/zed/Cargo.lock")?;
    let locked = lock
        .get("package")
        .and_then(Value::as_array)
        .context("Cargo.lock has no packages")?
        .iter()
        .find(|package| string(Some(package), "name") == Some("vlie-zed"));

    let workspace = load("Cargo.toml")?;
    let package = workspace.get("workspace").and_then(|w| w.get("package"));
    let server = string(package, "version").context("Cargo.toml has no workspace version")?;
    let manifest = load("editors/zed/Cargo.toml")?;
    let versions = [
        (
            "editors/zed/extension.toml",
            extension.get("version").and_then(Value::as_str),
        ),
        (
            "editors/zed/Cargo.toml",
            string(manifest.get("package"), "version"),
        ),
        ("editors/zed/Cargo.lock", string(locked, "version")),
    ];
    for (path, version) in versions {
        if version != Some(server) {
            found.push(format!(
                "{path} version is {}, the server's is {}",
                quoted(version),
                quoted(Some(server))
            ));
        }
    }
    Ok(found)
}
