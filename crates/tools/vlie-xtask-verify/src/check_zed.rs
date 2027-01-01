// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask check-zed`: check the Zed extension against the grammar pins
//! and the server version.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::io::Write as _;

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

#[cfg(test)]
mod tests {
    use super::*;

    const FILES: [&str; 5] = [
        "Cargo.toml",
        "grammars/tree-sitter/pins.toml",
        "editors/zed/extension.toml",
        "editors/zed/Cargo.toml",
        "editors/zed/Cargo.lock",
    ];

    fn repository() -> PathBuf {
        workspace_root().unwrap()
    }

    /// The server's version, which the extension files repeat.
    fn version() -> String {
        let workspace = load(&repository().join("Cargo.toml")).unwrap();
        workspace["workspace"]["package"]["version"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    /// A scratch repository holding just the files the check reads.
    fn copy() -> tempfile::TempDir {
        let scratch = tempfile::tempdir().unwrap();
        for name in FILES {
            let to = scratch.path().join(name);
            std::fs::create_dir_all(to.parent().unwrap()).unwrap();
            std::fs::copy(repository().join(name), to).unwrap();
        }
        scratch
    }

    fn edit(scratch: &Path, name: &str, old: &str, new: &str) {
        let path = scratch.join(name);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains(old), "{name}: {old}");
        std::fs::write(path, text.replacen(old, new, 1)).unwrap();
    }

    #[test]
    fn the_repository_agrees() {
        assert_eq!(problems(&repository()).unwrap(), Vec::<String>::new());
    }

    #[test]
    fn a_moved_commit_fails() {
        let scratch = copy();
        edit(
            scratch.path(),
            "grammars/tree-sitter/pins.toml",
            "d6af96d2",
            "00000000",
        );
        let found = problems(scratch.path()).unwrap();
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("[grammars.kotlin] commit"), "{found:?}");
    }

    #[test]
    fn a_moved_repository_fails() {
        let scratch = copy();
        edit(
            scratch.path(),
            "editors/zed/extension.toml",
            "https://github.com/fwcd/tree-sitter-kotlin",
            "https://example.com/tree-sitter-kotlin",
        );
        let found = problems(scratch.path()).unwrap();
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(
            found[0].contains("[grammars.kotlin] repository"),
            "{found:?}"
        );
    }

    #[test]
    fn a_missing_pinned_grammar_fails() {
        let scratch = copy();
        let path = scratch.path().join("editors/zed/extension.toml");
        let text = std::fs::read_to_string(&path).unwrap();
        let without_kotlin = text.split("[grammars.kotlin]").next().unwrap();
        std::fs::write(path, without_kotlin).unwrap();
        let found = problems(scratch.path()).unwrap();
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("no [grammars.kotlin]"), "{found:?}");
    }

    #[test]
    fn an_unpinned_grammar_fails() {
        let scratch = copy();
        let path = scratch.path().join("editors/zed/extension.toml");
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::write(
            path,
            format!("{text}\n[grammars.scala]\nrepository = \"x\"\ncommit = \"y\"\n"),
        )
        .unwrap();
        let found = problems(scratch.path()).unwrap();
        assert!(found[0].contains("no pin"), "{found:?}");
    }

    #[test]
    fn a_version_skew_fails() {
        let scratch = copy();
        let current = format!("version = \"{}\"", version());
        for (name, skewed) in [
            ("editors/zed/extension.toml", "version = \"9.9.8\""),
            ("editors/zed/Cargo.toml", "version = \"9.9.9\""),
        ] {
            edit(scratch.path(), name, &current, skewed);
        }
        assert_eq!(problems(scratch.path()).unwrap().len(), 2);
    }

    #[test]
    fn a_stale_lockfile_fails() {
        let scratch = copy();
        edit(
            scratch.path(),
            "editors/zed/Cargo.lock",
            &format!("name = \"vlie-zed\"\nversion = \"{}\"", version()),
            "name = \"vlie-zed\"\nversion = \"0.0.0\"",
        );
        let found = problems(scratch.path()).unwrap();
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("Cargo.lock"), "{found:?}");
    }

    #[test]
    fn each_language_offers_the_sync_task() {
        for language in ["java", "kotlin"] {
            let path = repository()
                .join("editors/zed/languages")
                .join(language)
                .join("tasks.json");
            let tasks: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
            let tasks = tasks.as_array().unwrap();
            assert_eq!(tasks.len(), 1);
            assert_eq!(tasks[0]["label"], "Vlie: sync project");
            assert_eq!(tasks[0]["command"], "vlie");
            assert_eq!(tasks[0]["args"], serde_json::json!(["sync"]));
            assert_eq!(tasks[0]["cwd"], "$ZED_WORKTREE_ROOT");
        }
    }
}
