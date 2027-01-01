// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Partitions the pinned compiler tests into named, disjoint subject ranges.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use serde::Serialize;

use super::{KotlinSuite, skip_reason, visit_tests};

/// A matrix entry and its exact selection manifest.
#[derive(Debug, Serialize)]
pub struct Subject {
    pub suite: &'static str,
    pub shard: &'static str,
    pub tag: String,
    pub name: String,
    pub only: String,
}

/// Scans the same roots as an oracle run, without invoking either compiler.
/// Each suite is split in file-name order, retaining the existing number of
/// parallel runners where enough matching fixtures exist.
pub fn plan(paths: &[PathBuf], out: &Path) -> Result<Vec<Subject>> {
    let mut kotlin = BTreeSet::new();
    let mut mixed = BTreeSet::new();
    visit_tests(paths, |name, bundle| {
        if skip_reason(&bundle, KotlinSuite::All).is_none() {
            let names = if bundle.is_mixed() {
                &mut mixed
            } else {
                &mut kotlin
            };
            ensure!(names.insert(name), "duplicate compiler test identity");
        }
        Ok(())
    })?;
    fs::create_dir_all(out)?;
    let mut result = Vec::new();
    for (suite, label, maximum, names) in [
        ("kotlin", "Kotlin diagnostics", 8, kotlin),
        ("mixed", "Mixed Kotlin and Java diagnostics", 2, mixed),
    ] {
        let names: Vec<_> = names.into_iter().collect();
        let count = maximum.min(names.len());
        for index in 0..count {
            let group = &names[index * names.len() / count..(index + 1) * names.len() / count];
            let tag = format!("{suite}-{}-of-{count}", index + 1);
            let only = format!("{tag}.json");
            let first = &group[0];
            let last = &group[group.len() - 1];
            let first_folder = subject_folder(first);
            let last_folder = subject_folder(last);
            let name = if first_folder != last_folder {
                format!("{label}: {first_folder} to {last_folder}")
            } else if count == 1 {
                format!("{label}: {first_folder}")
            } else {
                let first_file = first.rsplit('/').next().unwrap_or(first);
                let last_file = last.rsplit('/').next().unwrap_or(last);
                format!("{label}: {first_folder} ({first_file} to {last_file})")
            };
            fs::write(out.join(&only), serde_json::to_vec(group)?)?;
            result.push(Subject {
                suite,
                shard: "1/1",
                tag,
                name,
                only,
            });
        }
    }
    fs::write(out.join("include.json"), serde_json::to_vec(&result)?)?;
    Ok(result)
}

fn subject_folder(name: &str) -> String {
    name.split('/').take(2).collect::<Vec<_>>().join("/")
}

/// Loads a selection manifest. A repeated or empty name would make the plan
/// ambiguous, so reject it before staging any fixture.
pub fn read_selection(path: &Path) -> Result<BTreeSet<String>> {
    let names: Vec<String> = serde_json::from_slice(&fs::read(path)?)
        .with_context(|| format!("reading compiler test selection {}", path.display()))?;
    ensure!(!names.is_empty(), "empty compiler test selection");
    let mut selected = BTreeSet::new();
    for name in names {
        ensure!(
            !name.is_empty() && selected.insert(name),
            "empty or duplicate compiler test identity"
        );
    }
    Ok(selected)
}
