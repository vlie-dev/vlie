// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The installed JDK a tree compiles on.

use std::path::{Path, PathBuf};

/// An installed JDK: its home and the modules its image holds.
#[derive(Debug)]
pub struct InstalledJdk {
    pub home: PathBuf,
    pub modules: Vec<String>,
}

/// The JDK of feature version `feature` installed under `installs`, the
/// first by name among the distinct homes there, which mise links under
/// several version aliases. Its `release` file gives its version, as
/// `JAVA_VERSION="25.0.5.1"` or JDK 8's `"1.8.0_472"`, and the modules its
/// image holds.
pub fn installed_jdk(installs: &Path, feature: u8) -> Option<InstalledJdk> {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(installs)
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .collect();
    entries.sort();
    let mut seen = std::collections::BTreeSet::new();
    entries.into_iter().find_map(|entry| {
        let home = entry.canonicalize().ok()?;
        if !seen.insert(home.clone()) || !home.join("bin/java").is_file() {
            return None;
        }
        let release = std::fs::read_to_string(home.join("release")).ok()?;
        let value = |key: &str| {
            release.lines().find_map(|line| {
                line.strip_prefix(key)?
                    .strip_prefix("=")
                    .map(|v| v.trim().trim_matches('"').to_string())
            })
        };
        let version = value("JAVA_VERSION")?;
        let version = version.strip_prefix("1.").unwrap_or(&version);
        let found: u8 = version.split(['.', '_']).next()?.parse().ok()?;
        (found == feature).then(|| InstalledJdk {
            home,
            modules: value("MODULES")
                .map(|m| m.split_whitespace().map(str::to_string).collect())
                .unwrap_or_default(),
        })
    })
}
