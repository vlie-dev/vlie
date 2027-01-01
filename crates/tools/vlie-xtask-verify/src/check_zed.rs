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

use vlie_xtask_core::workspace::workspace_root;

/// Arguments for `cargo xtask check-zed`.
#[derive(clap::Args)]
pub struct CheckZedArgs {
    /// The repository to check, by default the current one.
    #[arg(long)]
    root: Option<PathBuf>,
}

/// Checks the Zed extension manifest against grammar pins and server version.
pub fn run(args: CheckZedArgs) -> Result<ExitCode> {
    let root = match args.root {
        Some(root) => root,
        None => workspace_root()?,
    };
    let found = problems(&root)?;
    for message in &found {
        let _ = writeln!(std::io::stderr(), "error: {message}");
    }
    Ok(if found.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn load(path: &Path) -> Result<Table> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))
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
fn problems(root: &Path) -> Result<Vec<String>> {
    let mut found = Vec::new();
    let zed = root.join("editors/zed");
    let extension = load(&zed.join("extension.toml"))?;
    let pins_file = load(&root.join("grammars/tree-sitter/pins.toml"))?;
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

    let lock = load(&zed.join("Cargo.lock"))?;
    let locked = lock
        .get("package")
        .and_then(Value::as_array)
        .context("Cargo.lock has no packages")?
        .iter()
        .find(|package| string(Some(package), "name") == Some("vlie-zed"));

    let workspace = load(&root.join("Cargo.toml"))?;
    let package = workspace.get("workspace").and_then(|w| w.get("package"));
    let server = string(package, "version").context("Cargo.toml has no workspace version")?;
    let manifest = load(&zed.join("Cargo.toml"))?;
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
