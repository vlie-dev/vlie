// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The files outside its own directory that a crate reads.
//!
//! Cargo's dependency graph doesn't show them: a crate embeds
//! `../../../extensions/lombok/lombok.star`, or its tests read the class files
//! another crate keeps. Nobody keeps a list. A crate that reads a path spells
//! it in a string literal, so every literal in a crate's Rust sources that has
//! the form of a path counts as read. Most of them name nothing in the
//! repository and match no change, and one that only looks like a path of the
//! repository runs a crate's tests once too often.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::LazyLock;

use anyhow::{Context, Result};
use regex::Regex;

/// The crates whose tests check the repository itself. A name without a `/`,
/// such as `install.sh`, means the file of the repository only in these:
/// elsewhere, `README.md` is a file of the project a test writes.
const REPOSITORY_CHECKS: [&str; 3] = ["vlie-testsuite", "vlie-xtask", "vlie-xtask-tests"];

/// A string literal without spaces or escapes.
static LITERAL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#""([^"\s\\]+)""#).expect("a constant pattern compiles"));

/// Which crates name which paths, from the workspace root with `/`, and
/// whether each is built from what the path names.
#[derive(Default)]
pub(super) struct Inputs(BTreeMap<String, BTreeMap<String, bool>>);

impl Inputs {
    /// Reads the sources of `crates`, given as `(directory, name)`, where the
    /// root package has an empty directory.
    pub(super) fn scan(root: &Path, crates: &[(String, String)]) -> Result<Self> {
        let mut named: BTreeMap<String, BTreeMap<String, bool>> = BTreeMap::new();
        for (dir, krate) in crates {
            let mut sources = Vec::new();
            if dir.is_empty() {
                for start in ["build.rs", "src", "tests/it"] {
                    collect(root, start, &mut sources)?;
                }
            } else {
                collect(root, dir, &mut sources)?;
            }
            let own = format!("{dir}/");
            for source in sources {
                let within = source.strip_prefix(&own).unwrap_or(&source);
                let text = std::fs::read(root.join(&source))
                    .with_context(|| format!("reading {source}"))?;
                let text = String::from_utf8_lossy(&text);
                let parent = source.rsplit_once('/').map_or("", |(parent, _)| parent);
                for literal in LITERAL.captures_iter(&text) {
                    for path in paths(&literal[1], parent, dir).into_iter().flatten() {
                        let means_root =
                            path.contains('/') || REPOSITORY_CHECKS.contains(&krate.as_str());
                        if means_root && !path.starts_with(&own) {
                            // A bare word in the code is seldom a directory
                            // of the repository; in a build script it is.
                            let built = within == "build.rs"
                                || (within.starts_with("src/") && path.contains('/'));
                            let crates = named.entry(path).or_default();
                            *crates.entry(krate.clone()).or_default() |= built;
                        }
                    }
                }
            }
        }
        Ok(Self(named))
    }

    /// The crates that name the file `path` itself.
    pub(super) fn naming(&self, path: &str) -> impl Iterator<Item = &String> {
        let named = path.contains('/').then(|| self.0.get(path));
        named.flatten().into_iter().flat_map(BTreeMap::keys)
    }

    /// The crates that name the file `path` or a directory it is in, each with
    /// whether the file goes into its build, which no test data does. The name
    /// of a top-level directory alone doesn't count for a file that belongs to
    /// a crate, or every change would test what lists `crates/`.
    pub(super) fn reading(&self, path: &str, owned: bool) -> impl Iterator<Item = (&String, bool)> {
        let test_data = path.split('/').any(|part| part == "tests");
        let ends = path.match_indices('/').map(|(at, _)| at);
        ends.chain([path.len()])
            .map(|end| &path[..end])
            .filter(move |name| !owned || name.contains('/'))
            .filter_map(|name| self.0.get(name))
            .flatten()
            .map(move |(krate, built)| (krate, *built && !test_data))
    }
}

/// The paths `literal` can mean in a source file in the directory `parent` of
/// the crate in the directory `dir`: `include_str!` counts from the file, and
/// a test from its crate or from the workspace root.
fn paths(literal: &str, parent: &str, dir: &str) -> [Option<String>; 2] {
    // A formatted path is known up to the directory before its first argument.
    let known = match literal.split_once('{') {
        Some((known, _)) => known.rsplit_once('/').map_or("", |(known, _)| known),
        None => literal,
    };
    let known = known.trim_matches('/');
    if known.starts_with("../") {
        [join(parent, known), join(dir, known)]
    } else {
        [join("", known), None]
    }
}

/// `relative` from the directory `base`, or nothing when it leaves the
/// workspace or names all of it.
fn join(base: &str, relative: &str) -> Option<String> {
    let mut parts: Vec<&str> = base.split('/').filter(|part| !part.is_empty()).collect();
    for part in relative.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            _ => parts.push(part),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// Adds the Rust files at or below `path` to `out`, all from `root`.
fn collect(root: &Path, path: &str, out: &mut Vec<String>) -> Result<()> {
    let full = root.join(path);
    if full.is_file() {
        out.push(path.to_owned());
    }
    if !full.is_dir() {
        return Ok(());
    }
    for entry in std::fs::read_dir(&full).with_context(|| format!("reading {path}"))? {
        let entry = entry.with_context(|| format!("reading {path}"))?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        // Not `is_file` and `is_dir`, which follow a symbolic link.
        let kind = entry.file_type()?;
        if (kind.is_dir() && name != "target") || (kind.is_file() && name.ends_with(".rs")) {
            collect(root, &format!("{path}/{name}"), out)?;
        }
    }
    Ok(())
}
