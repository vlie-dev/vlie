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
    pub target: &'static str,
    /// The target of the Visual Studio Code package that holds this archive's
    /// pair, as `archivePlatform` in `release-assets.ts` maps it.
    pub vsix: &'static str,
}

pub const PLATFORMS: [Platform; 8] = [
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
pub const LINUX_PACKAGE_ARCHITECTURES: [&str; 2] = ["x64", "arm64"];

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

    pub fn is_windows(&self) -> bool {
        self.name.starts_with("win32-")
    }

    pub fn is_macos(&self) -> bool {
        self.name.starts_with("darwin-")
    }

    pub fn archive(&self, version: &str) -> String {
        let extension = if self.is_windows() { "zip" } else { "tar.gz" };
        format!("vlie-{version}-{}.{extension}", self.name)
    }

    pub fn inventory(&self, version: &str) -> String {
        format!("vlie-{version}-{}.cdx.json", self.name)
    }

    pub fn vsix_package(&self, version: &str) -> String {
        format!("vlie-{version}-{}.vsix", self.vsix)
    }

    pub fn vsix_inventory(&self, version: &str) -> String {
        format!("{}.cdx.json", self.vsix_package(version))
    }

    pub fn signing(&self) -> String {
        format!("{}.signing", self.name)
    }

    /// The client and the engine.
    pub fn binaries(&self) -> [&'static str; 2] {
        if self.is_windows() {
            ["vlie.exe", "vlied.exe"]
        } else {
            ["vlie", "vlied"]
        }
    }
}

/// The `.deb` and `.rpm` packages of a release.
pub fn linux_packages(version: &str) -> Vec<String> {
    LINUX_PACKAGE_ARCHITECTURES
        .iter()
        .flat_map(|arch| ["deb", "rpm"].map(|format| linux_package(version, arch, format)))
        .collect()
}

pub fn linux_package(version: &str, arch: &str, format: &str) -> String {
    format!("vlie-{version}-linux-{arch}.{format}")
}

/// The sets of files checked by release packaging stages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssetKind {
    /// All native server archives.
    Archives,
    /// The editor packages alone.
    Vsix,
    /// Editor and Linux packages together.
    Packages,
    /// Server and VSIX software bills of materials.
    Inventories,
    /// One signing record for each native platform.
    Signing,
}

impl AssetKind {
    /// File suffixes identifying this set in the staging directory.
    pub const fn extensions(self) -> &'static [&'static str] {
        match self {
            Self::Archives => &[".tar.gz", ".zip"],
            Self::Vsix => &[".vsix"],
            Self::Packages => &[".vsix", ".deb", ".rpm"],
            Self::Inventories => &[".cdx.json"],
            Self::Signing => &[".signing"],
        }
    }

    /// The exact names this release stage requires, in sorted order.
    pub fn names(self, version: &str) -> Vec<String> {
        let names = |name: fn(&Platform, &str) -> String| {
            PLATFORMS
                .iter()
                .map(|platform| name(platform, version))
                .collect::<Vec<_>>()
        };
        let mut found = match self {
            Self::Archives => names(Platform::archive),
            Self::Vsix => names(Platform::vsix_package),
            Self::Packages => [names(Platform::vsix_package), linux_packages(version)].concat(),
            Self::Inventories => {
                [names(Platform::inventory), names(Platform::vsix_inventory)].concat()
            }
            Self::Signing => names(|platform, _| platform.signing()),
        };
        found.sort();
        found
    }

    /// Verifies the names found by the directory listing, irrespective of
    /// enumeration order. A duplicate cannot stand in for a missing asset.
    ///
    /// # Errors
    ///
    /// The list has missing, extra, or duplicate assets.
    pub fn validate(self, version: &str, found: &[String]) -> Result<()> {
        let expected = self.names(version);
        let mut actual: Vec<&str> = found.iter().map(String::as_str).collect();
        actual.sort_unstable();
        anyhow::ensure!(
            actual
                .iter()
                .copied()
                .eq(expected.iter().map(String::as_str)),
            "expected {} files, {}, and found {}, {}",
            expected.len(),
            expected.join(", "),
            actual.len(),
            actual.join(", ")
        );
        Ok(())
    }
}
