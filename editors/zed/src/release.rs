// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The release asset the extension downloads: which archive fits a host and
//! where it unpacks. Nothing here touches the Zed API, so unit tests cover it.

/// The repository whose releases hold the server archives.
pub(crate) const REPOSITORY: &str = "vlie-dev/vlie";

/// An operating system a release archive exists for.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Os {
    Mac,
    Linux,
    Windows,
}

/// A CPU architecture a release archive exists for.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Arch {
    Aarch64,
    X8664,
    X86,
}

/// The release platform name of a host, or why no archive fits it.
///
/// Linux hosts get the `musl` build: it is statically linked, so it runs on
/// any libc, which the extension's sandbox cannot detect.
pub(crate) fn platform_name(os: Os, arch: Arch) -> Result<&'static str, String> {
    match (os, arch) {
        (Os::Mac, Arch::X8664) => Ok("darwin-x64"),
        (Os::Mac, Arch::Aarch64) => Ok("darwin-arm64"),
        (Os::Linux, Arch::X8664) => Ok("linux-x64-musl"),
        (Os::Linux, Arch::Aarch64) => Ok("linux-arm64-musl"),
        (Os::Windows, Arch::X8664) => Ok("win32-x64"),
        (Os::Windows, Arch::Aarch64) => Ok("win32-arm64"),
        (_, Arch::X86) => Err("Vlie publishes no server archive for 32-bit x86 hosts".to_string()),
    }
}

/// Whether a platform's archive is a zip rather than a gzipped tarball.
pub(crate) fn is_zip(platform: &str) -> bool {
    platform.starts_with("win32-")
}

/// The archive's file extension: `zip` on Windows, `tar.gz` elsewhere.
fn archive_extension(platform: &str) -> &'static str {
    if is_zip(platform) { "zip" } else { "tar.gz" }
}

/// The URL of an archive in the release tagged `v<version>`, never the latest.
pub(crate) fn archive_url(version: &str, platform: &str) -> String {
    let extension = archive_extension(platform);
    format!(
        "https://github.com/{REPOSITORY}/releases/download/v{version}/vlie-{version}-{platform}.{extension}"
    )
}

/// The directory, inside the extension's working directory, the archive
/// unpacks into. It is keyed by version and platform, so a version bump never
/// reuses another version's binary.
pub(crate) fn install_dir(version: &str, platform: &str) -> String {
    format!("vlie-{version}-{platform}")
}

/// The server binary's path inside an unpacked archive directory.
pub(crate) fn binary_path_in(dir: &str, platform: &str) -> String {
    let name = if is_zip(platform) { "vlie.exe" } else { "vlie" };
    format!("{dir}/{name}")
}

/// The sibling engine binary's path inside an unpacked archive directory.
pub(crate) fn engine_path_in(dir: &str, platform: &str) -> String {
    let name = if is_zip(platform) {
        "vlied.exe"
    } else {
        "vlied"
    };
    format!("{dir}/{name}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_host_maps_to_a_published_platform() {
        let cases = [
            (Os::Mac, Arch::X8664, "darwin-x64"),
            (Os::Mac, Arch::Aarch64, "darwin-arm64"),
            (Os::Linux, Arch::X8664, "linux-x64-musl"),
            (Os::Linux, Arch::Aarch64, "linux-arm64-musl"),
            (Os::Windows, Arch::X8664, "win32-x64"),
            (Os::Windows, Arch::Aarch64, "win32-arm64"),
        ];
        for (os, arch, platform) in cases {
            assert_eq!(platform_name(os, arch), Ok(platform));
        }
    }

    #[test]
    fn a_32_bit_host_has_no_archive() {
        for os in [Os::Mac, Os::Linux, Os::Windows] {
            assert!(platform_name(os, Arch::X86).is_err(), "os: {os:?}");
        }
    }

    #[test]
    fn archive_urls_match_the_release_packaging() {
        assert_eq!(
            archive_url("0.0.1", "linux-x64-musl"),
            "https://github.com/vlie-dev/vlie/releases/download/v0.0.1/vlie-0.0.1-linux-x64-musl.tar.gz"
        );
        assert_eq!(
            archive_url("0.0.1", "win32-arm64"),
            "https://github.com/vlie-dev/vlie/releases/download/v0.0.1/vlie-0.0.1-win32-arm64.zip"
        );
        assert_eq!(
            archive_url("0.0.5-pre-alpha", "darwin-arm64"),
            "https://github.com/vlie-dev/vlie/releases/download/v0.0.5-pre-alpha/vlie-0.0.5-pre-alpha-darwin-arm64.tar.gz"
        );
    }

    #[test]
    fn the_url_names_the_exact_version_tag() {
        let url = archive_url("0.0.1", "darwin-arm64");
        assert_eq!(
            url,
            "https://github.com/vlie-dev/vlie/releases/download/v0.0.1/vlie-0.0.1-darwin-arm64.tar.gz"
        );
        assert!(!url.contains("latest"));
    }

    #[test]
    fn the_binary_is_keyed_by_version_and_platform() {
        let mac_dir = install_dir("0.0.1", "darwin-x64");
        assert_eq!(
            binary_path_in(&mac_dir, "darwin-x64"),
            "vlie-0.0.1-darwin-x64/vlie"
        );
        assert_eq!(
            engine_path_in(&mac_dir, "darwin-x64"),
            "vlie-0.0.1-darwin-x64/vlied"
        );
        let win_dir = install_dir("0.0.2", "win32-x64");
        assert_eq!(
            binary_path_in(&win_dir, "win32-x64"),
            "vlie-0.0.2-win32-x64/vlie.exe"
        );
        assert_eq!(
            engine_path_in(&win_dir, "win32-x64"),
            "vlie-0.0.2-win32-x64/vlied.exe"
        );
    }
}
