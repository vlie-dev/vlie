// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The eight platforms of a release, and the names of its assets.

use anyhow::{Context, Result};

/// A platform that a release has a server archive for.
#[derive(Debug, PartialEq, Eq)]
pub struct Platform {
    /// The name in the archive and in the workflows' matrices.
    pub name: &'static str,
    /// The Rust target.
    pub(crate) target: &'static str,
    /// The target of the Visual Studio Code package that holds this archive's
    /// pair, as `archivePlatform` in `release-assets.ts` maps it.
    pub(crate) vsix: &'static str,
}

pub(crate) const PLATFORMS: [Platform; 8] = [
    platform("linux-x64-glibc", "x86_64-unknown-linux-gnu", "linux-x64"),
    platform(
        "linux-arm64-glibc",
        "aarch64-unknown-linux-gnu",
        "linux-arm64",
    ),
    platform("linux-x64-musl", "x86_64-unknown-linux-musl", "alpine-x64"),
    platform(
        "linux-arm64-musl",
        "aarch64-unknown-linux-musl",
        "alpine-arm64",
    ),
    platform("darwin-x64", "x86_64-apple-darwin", "darwin-x64"),
    platform("darwin-arm64", "aarch64-apple-darwin", "darwin-arm64"),
    platform("win32-x64", "x86_64-pc-windows-msvc", "win32-x64"),
    platform("win32-arm64", "aarch64-pc-windows-msvc", "win32-arm64"),
];

/// The architectures of the `.deb` and `.rpm` packages.
pub(crate) const LINUX_PACKAGE_ARCHITECTURES: [&str; 2] = ["x64", "arm64"];

const fn platform(name: &'static str, target: &'static str, vsix: &'static str) -> Platform {
    Platform { name, target, vsix }
}

impl Platform {
    /// Looks up a release platform by its workflow matrix name.
    pub fn find(name: &str) -> Result<&'static Self> {
        PLATFORMS
            .iter()
            .find(|platform| platform.name == name)
            .with_context(|| format!("{name} is not a release platform"))
    }

    pub(crate) fn is_windows(&self) -> bool {
        self.name.starts_with("win32-")
    }

    pub(crate) fn is_macos(&self) -> bool {
        self.name.starts_with("darwin-")
    }

    pub(crate) fn archive(&self, version: &str) -> String {
        let extension = if self.is_windows() { "zip" } else { "tar.gz" };
        format!("vlie-{version}-{}.{extension}", self.name)
    }

    pub(crate) fn inventory(&self, version: &str) -> String {
        format!("vlie-{version}-{}.cdx.json", self.name)
    }

    pub(crate) fn vsix_package(&self, version: &str) -> String {
        format!("vlie-{version}-{}.vsix", self.vsix)
    }

    pub(crate) fn vsix_inventory(&self, version: &str) -> String {
        format!("{}.cdx.json", self.vsix_package(version))
    }

    pub fn signing(&self) -> String {
        format!("{}.signing", self.name)
    }

    /// The client and the engine.
    pub(crate) fn binaries(&self) -> [&'static str; 2] {
        if self.is_windows() {
            ["vlie.exe", "vlied.exe"]
        } else {
            ["vlie", "vlied"]
        }
    }
}

/// The `.deb` and `.rpm` packages of a release.
pub(crate) fn linux_packages(version: &str) -> Vec<String> {
    LINUX_PACKAGE_ARCHITECTURES
        .iter()
        .flat_map(|arch| ["deb", "rpm"].map(|format| linux_package(version, arch, format)))
        .collect()
}

pub(crate) fn linux_package(version: &str, arch: &str, format: &str) -> String {
    format!("vlie-{version}-linux-{arch}.{format}")
}

#[cfg(test)]
mod tests {
    use std::fs;

    use serde_json::Value;

    use super::*;
    use vlie_xtask_core::workspace::workspace_root;

    fn matrix(workflow: &str, job: &str) -> Vec<Value> {
        let root = workspace_root().unwrap();
        let path = root.join(format!(".github/workflows/{workflow}.yml"));
        let parsed: Value = oneyaml::from_str(&fs::read_to_string(path).unwrap()).unwrap();
        parsed["jobs"][job]["strategy"]["matrix"]["include"]
            .as_array()
            .unwrap()
            .clone()
    }

    #[test]
    fn the_workflows_build_and_package_these_platforms() {
        for (workflow, job) in [("release-build", "build"), ("release-prepare", "build")] {
            let rows = matrix(workflow, job);
            assert_eq!(rows.len(), PLATFORMS.len());
            for (row, platform) in rows.iter().zip(&PLATFORMS) {
                assert_eq!(row["platform"], platform.name, "{workflow}");
                assert_eq!(row["target"], platform.target, "{workflow}");
            }
        }
        let packaged = matrix("release-package", "package");
        assert_eq!(packaged.len(), PLATFORMS.len());
        for (row, platform) in packaged.iter().zip(&PLATFORMS) {
            assert_eq!(row["platform"], platform.name);
        }
    }

    #[test]
    fn each_package_is_attested_with_the_archive_it_bundles() {
        let rows = matrix("release", "sbom");
        assert_eq!(rows.len(), PLATFORMS.len());
        for platform in &PLATFORMS {
            let row = rows
                .iter()
                .find(|row| row["target"] == platform.vsix)
                .unwrap();
            assert_eq!(row["archive"], platform.name);
            assert_eq!(
                platform.archive("1.2.3"),
                format!(
                    "vlie-1.2.3-{}.{}",
                    platform.name,
                    row["ext"].as_str().unwrap()
                )
            );
        }
    }
}
