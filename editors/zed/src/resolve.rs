// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Finding the server binary when `lsp.vlie.binary.path` is unset: the
//! exact-version release. The steps reach Zed through [`Host`],
//! so unit tests run them against a fake.

use crate::{release, settings::SourceMode};

/// What the resolver needs from Zed and the file system.
pub(crate) trait Host {
    /// Whether `path` is a non-empty file in the extension's working directory.
    fn is_file(&self, path: &str) -> bool;
    /// Downloads `url` and unpacks it into the directory `dir`. Zed refuses
    /// this unless the user granted `download_file`.
    fn download(&mut self, url: &str, dir: &str, zip: bool) -> Result<(), String>;
    fn make_executable(&mut self, path: &str) -> Result<(), String>;
    fn rename(&mut self, from: &str, to: &str) -> Result<(), String>;
    /// Removes a directory (or stray file) and its contents, if it exists.
    fn remove_dir_all(&mut self, path: &str);
    /// Shows or clears the "downloading" status of the server.
    fn set_downloading(&mut self, downloading: bool);
}

/// The server pair from the cached or downloaded exact-version release.
/// Zed does not expose a workspace trust decision to the extension, so an
/// automatic candidate must come from the extension's own working directory.
pub(crate) fn resolve(
    host: &mut impl Host,
    version: &str,
    platform: Result<&str, String>,
    source: SourceMode,
) -> Result<String, String> {
    if source == SourceMode::System {
        return Err(format!(
            "Vlie's server was not found: `lsp.vlie.settings.vlie.server.source` is set to \
             `system`, which disables downloading the v{version} release. \
             Set `lsp.vlie.binary.path` and `lsp.vlie.binary.arguments` (`[\"lsp\"]`), \
             or install it from https://github.com/{}/releases/tag/v{version}.",
            release::REPOSITORY
        ));
    }
    release_binary(host, version, platform).map_err(|reason| {
        format!(
            "Vlie's server was not found. Searched the v{version} release ({reason}). \
             Install it from https://github.com/{}/releases/tag/v{version}, \
             or set `lsp.vlie.binary.path` and `lsp.vlie.binary.arguments` (`[\"lsp\"]`).",
            release::REPOSITORY
        )
    })
}

/// The `v<version>` release binary, downloaded when it is not there. A
/// download unpacks into a staging directory that moves into place only once
/// complete, so a dropped connection never leaves a binary to reuse.
fn release_binary(
    host: &mut impl Host,
    version: &str,
    platform: Result<&str, String>,
) -> Result<String, String> {
    let platform = platform?;
    let dir = release::install_dir(version, platform);
    let binary = release::binary_path_in(&dir, platform);
    if host.is_file(&binary) && host.is_file(&release::engine_path_in(&dir, platform)) {
        return Ok(binary);
    }

    let staging = format!("{dir}.partial");
    host.remove_dir_all(&staging);
    host.set_downloading(true);
    let installed = host
        .download(
            &release::archive_url(version, platform),
            &staging,
            release::is_zip(platform),
        )
        .and_then(|()| {
            let client = release::binary_path_in(&staging, platform);
            let engine = release::engine_path_in(&staging, platform);
            if !host.is_file(&client) || !host.is_file(&engine) {
                return Err("release archive is missing the client or sibling engine".into());
            }
            host.make_executable(&client)?;
            host.make_executable(&engine)
        })
        .and_then(|()| {
            host.remove_dir_all(&dir);
            host.rename(&staging, &dir)
        });
    host.set_downloading(false);
    if installed.is_err() {
        host.remove_dir_all(&staging);
    }
    installed.map(|()| binary)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BINARY: &str = "vlie-0.0.1-linux-x64-musl/vlie";
    const ENGINE: &str = "vlie-0.0.1-linux-x64-musl/vlied";

    #[derive(Default)]
    struct Fake {
        files: Vec<String>,
        dirs: Vec<String>,
        download_error: Option<String>,
        download_files: Option<Vec<String>>,
        chmod_fail_suffix: Option<String>,
        rename_error: Option<String>,
        calls: Vec<String>,
    }

    impl Host for Fake {
        fn is_file(&self, path: &str) -> bool {
            self.files.iter().any(|file| file == path)
        }
        fn download(&mut self, url: &str, dir: &str, zip: bool) -> Result<(), String> {
            self.calls.push(format!("download {url} {dir} zip={zip}"));
            if let Some(error) = &self.download_error {
                // A dropped connection leaves the first entry behind.
                self.dirs.push(dir.to_string());
                let suffix = if zip { ".exe" } else { "" };
                self.files.push(format!("{dir}/vlie{suffix}"));
                return Err(error.clone());
            }
            self.dirs.push(dir.to_string());
            if let Some(entries) = &self.download_files {
                for entry in entries {
                    self.files.push(format!("{dir}/{entry}"));
                }
            } else {
                let suffix = if zip { ".exe" } else { "" };
                self.files.push(format!("{dir}/vlie{suffix}"));
                self.files.push(format!("{dir}/vlied{suffix}"));
            }
            Ok(())
        }
        fn make_executable(&mut self, path: &str) -> Result<(), String> {
            self.calls.push(format!("chmod {path}"));
            if let Some(suffix) = &self.chmod_fail_suffix
                && path.ends_with(suffix.as_str())
            {
                return Err(format!("chmod failed for {path}"));
            }
            Ok(())
        }
        fn rename(&mut self, from: &str, to: &str) -> Result<(), String> {
            self.calls.push(format!("rename {from} {to}"));
            if let Some(error) = &self.rename_error {
                return Err(error.clone());
            }
            if self.dirs.iter().any(|dir| dir == to) {
                return Err(format!("destination {to} already exists"));
            }
            for dir in &mut self.dirs {
                if dir == from {
                    *dir = to.to_string();
                }
            }
            let prefix = format!("{from}/");
            for file in &mut self.files {
                if let Some(rest) = file.strip_prefix(&prefix) {
                    *file = format!("{to}/{rest}");
                }
            }
            Ok(())
        }
        fn remove_dir_all(&mut self, path: &str) {
            self.calls.push(format!("rm {path}"));
            let prefix = format!("{path}/");
            self.files.retain(|file| !file.starts_with(&prefix));
            self.dirs.retain(|dir| dir != path);
        }
        fn set_downloading(&mut self, downloading: bool) {
            self.calls.push(format!("downloading={downloading}"));
        }
    }

    fn linux() -> Result<&'static str, String> {
        Ok("linux-x64-musl")
    }

    #[test]
    fn system_only_never_downloads_or_uses_cache_and_guides_the_user() {
        for cached in [false, true] {
            let mut host = if cached {
                Fake {
                    files: vec![BINARY.into(), ENGINE.into()],
                    dirs: vec!["vlie-0.0.1-linux-x64-musl".into()],
                    ..Fake::default()
                }
            } else {
                Fake::default()
            };
            let error = resolve(&mut host, "0.0.1", linux(), SourceMode::System).unwrap_err();
            assert!(error.contains("lsp.vlie.binary.path"), "{error}");
            assert!(error.contains("lsp.vlie.binary.arguments"), "{error}");
            assert!(error.contains("releases/tag/v0.0.1"), "{error}");
            assert!(error.contains("vlie.server.source"), "{error}");
            assert!(host.calls.is_empty(), "cached={cached}: {:?}", host.calls);
        }
    }

    #[test]
    fn bundled_selection_uses_the_matching_pair() {
        let mut host = Fake::default();
        assert_eq!(
            resolve(&mut host, "0.0.1", linux(), SourceMode::Bundled),
            Ok(BINARY.into())
        );
        // Cached bundled pair is reused offline without network calls.
        host.calls.clear();
        assert_eq!(
            resolve(&mut host, "0.0.1", linux(), SourceMode::Bundled),
            Ok(BINARY.into())
        );
        assert!(host.calls.is_empty());
    }

    #[test]
    fn a_cached_release_is_used_without_the_network() {
        let mut host = Fake {
            files: vec![BINARY.into(), ENGINE.into()],
            dirs: vec!["vlie-0.0.1-linux-x64-musl".into()],
            ..Fake::default()
        };
        assert_eq!(
            resolve(&mut host, "0.0.1", linux(), SourceMode::Auto),
            Ok(BINARY.into())
        );
        assert!(host.calls.is_empty());

        let mut win_host = Fake {
            files: vec![
                "vlie-0.0.1-win32-x64/vlie.exe".into(),
                "vlie-0.0.1-win32-x64/vlied.exe".into(),
            ],
            dirs: vec!["vlie-0.0.1-win32-x64".into()],
            ..Fake::default()
        };
        assert_eq!(
            resolve(&mut win_host, "0.0.1", Ok("win32-x64"), SourceMode::Auto),
            Ok("vlie-0.0.1-win32-x64/vlie.exe".into())
        );
        assert!(win_host.calls.is_empty());
    }

    #[test]
    fn the_release_downloads_into_staging_and_moves_into_place() {
        let mut host = Fake::default();
        assert_eq!(
            resolve(&mut host, "0.0.1", linux(), SourceMode::Auto),
            Ok(BINARY.into())
        );
        assert_eq!(
            host.calls,
            [
                "rm vlie-0.0.1-linux-x64-musl.partial",
                "downloading=true",
                "download https://github.com/vlie-dev/vlie/releases/download/v0.0.1/vlie-0.0.1-linux-x64-musl.tar.gz vlie-0.0.1-linux-x64-musl.partial zip=false",
                "chmod vlie-0.0.1-linux-x64-musl.partial/vlie",
                "chmod vlie-0.0.1-linux-x64-musl.partial/vlied",
                "rm vlie-0.0.1-linux-x64-musl",
                "rename vlie-0.0.1-linux-x64-musl.partial vlie-0.0.1-linux-x64-musl",
                "downloading=false",
            ]
        );
        assert!(host.is_file(BINARY));
        assert!(host.is_file(ENGINE));
    }

    #[test]
    fn every_supported_platform_downloads_its_matching_archive_and_pair() {
        let cases = [
            (release::Os::Mac, release::Arch::X8664, "darwin-x64", false),
            (
                release::Os::Mac,
                release::Arch::Aarch64,
                "darwin-arm64",
                false,
            ),
            (
                release::Os::Linux,
                release::Arch::X8664,
                "linux-x64-musl",
                false,
            ),
            (
                release::Os::Linux,
                release::Arch::Aarch64,
                "linux-arm64-musl",
                false,
            ),
            (
                release::Os::Windows,
                release::Arch::X8664,
                "win32-x64",
                true,
            ),
            (
                release::Os::Windows,
                release::Arch::Aarch64,
                "win32-arm64",
                true,
            ),
        ];
        for (os, arch, expected_platform, zip) in cases {
            let mut host = Fake::default();
            let platform = release::platform_name(os, arch);
            let exe = if zip { ".exe" } else { "" };
            let ext = if zip { "zip" } else { "tar.gz" };
            let version = "0.0.5-pre-alpha";
            let dir = format!("vlie-{version}-{expected_platform}");
            let expected_binary = format!("{dir}/vlie{exe}");
            assert_eq!(
                resolve(&mut host, version, platform, SourceMode::Auto),
                Ok(expected_binary.clone()),
                "platform {expected_platform}"
            );
            assert!(
                host.calls.contains(&format!(
                    "download https://github.com/vlie-dev/vlie/releases/download/v{version}/vlie-{version}-{expected_platform}.{ext} {dir}.partial zip={zip}"
                )),
                "{expected_platform}: {:?}",
                host.calls
            );
            assert!(
                host.calls
                    .contains(&format!("chmod {dir}.partial/vlie{exe}"))
            );
            assert!(
                host.calls
                    .contains(&format!("chmod {dir}.partial/vlied{exe}"))
            );
            assert!(host.is_file(&expected_binary));
            assert!(host.is_file(&format!("{dir}/vlied{exe}")));
        }
    }

    #[test]
    fn damaged_release_archives_fail_and_clean_staging() {
        for (label, entries) in [
            ("empty archive", vec![]),
            ("missing engine", vec!["vlie".into()]),
            ("missing client", vec!["vlied".into()]),
            (
                "nested subdir",
                vec!["nested/vlie".into(), "nested/vlied".into()],
            ),
        ] {
            let mut host = Fake {
                download_files: Some(entries),
                ..Fake::default()
            };
            let error = resolve(&mut host, "0.0.1", linux(), SourceMode::Auto).unwrap_err();
            assert!(
                error.contains("missing the client or sibling engine"),
                "{label}: {error}"
            );
            assert!(host.files.is_empty(), "{label}: {:?}", host.files);
            assert!(host.dirs.is_empty(), "{label}: {:?}", host.dirs);
            assert!(
                host.calls.contains(&"downloading=false".to_string()),
                "{label}: {:?}",
                host.calls
            );
        }
    }

    #[test]
    fn chmod_and_rename_failures_clean_staging_and_clear_status() {
        for suffix in ["/vlie", "/vlied"] {
            let mut host = Fake {
                chmod_fail_suffix: Some(suffix.into()),
                ..Fake::default()
            };
            let error = resolve(&mut host, "0.0.1", linux(), SourceMode::Auto).unwrap_err();
            assert!(error.contains("chmod failed"), "{suffix}: {error}");
            assert!(host.files.is_empty(), "{suffix}: {:?}", host.files);
            assert!(host.dirs.is_empty(), "{suffix}: {:?}", host.dirs);
            assert!(host.calls.contains(&"downloading=false".to_string()));
        }

        let mut rename_host = Fake {
            rename_error: Some("access denied".into()),
            ..Fake::default()
        };
        let error = resolve(&mut rename_host, "0.0.1", linux(), SourceMode::Auto).unwrap_err();
        assert!(error.contains("access denied"), "{error}");
        assert!(rename_host.files.is_empty());
        assert!(rename_host.dirs.is_empty());
        assert!(rename_host.calls.contains(&"downloading=false".to_string()));
    }

    #[test]
    fn a_refused_download_reports_failure() {
        let mut host = Fake {
            download_error: Some("download_file is not granted".into()),
            ..Fake::default()
        };
        assert!(resolve(&mut host, "0.0.1", linux(), SourceMode::Auto).is_err());
        assert!(host.calls.contains(&"downloading=false".to_string()));
        assert_eq!(
            host.calls.last().map(String::as_str),
            Some("rm vlie-0.0.1-linux-x64-musl.partial")
        );
    }

    #[test]
    fn a_failed_download_leaves_no_binary_to_reuse() {
        let mut host = Fake {
            download_error: Some("connection reset".into()),
            ..Fake::default()
        };
        assert!(resolve(&mut host, "0.0.1", linux(), SourceMode::Auto).is_err());
        assert!(!host.is_file(BINARY));
        assert!(
            host.files.is_empty() && host.dirs.is_empty(),
            "{:?}",
            host.files
        );
        // The next start tries the download again.
        assert!(resolve(&mut host, "0.0.1", linux(), SourceMode::Auto).is_err());
        assert_eq!(
            host.calls
                .iter()
                .filter(|call| call.starts_with("download "))
                .count(),
            2
        );
    }

    #[test]
    fn a_stale_staging_directory_is_cleared_first() {
        let mut host = Fake {
            files: vec!["vlie-0.0.1-linux-x64-musl.partial/vlie".into()],
            dirs: vec!["vlie-0.0.1-linux-x64-musl.partial".into()],
            ..Fake::default()
        };
        resolve(&mut host, "0.0.1", linux(), SourceMode::Auto).unwrap();
        assert_eq!(host.files, [BINARY, ENGINE]);
    }

    #[test]
    fn an_unsupported_host_reports_failure() {
        for os in [release::Os::Mac, release::Os::Linux, release::Os::Windows] {
            let mut host = Fake::default();
            let platform = release::platform_name(os, release::Arch::X86);
            let error = resolve(&mut host, "0.0.1", platform, SourceMode::Auto).unwrap_err();
            assert!(error.contains("v0.0.1 release"), "{error}");
            assert!(error.contains("32-bit x86"), "{error}");
            assert!(error.contains("releases/tag/v0.0.1"), "{error}");
            assert!(error.contains("lsp.vlie.binary.path"), "{error}");
            assert!(error.contains("lsp.vlie.binary.arguments"), "{error}");
            assert!(host.calls.is_empty());
        }
    }

    #[test]
    fn a_partial_cached_pair_is_reinstalled_and_fails_cleanly_offline() {
        for existing in [BINARY, ENGINE] {
            let mut host = Fake {
                files: vec![existing.into()],
                dirs: vec!["vlie-0.0.1-linux-x64-musl".into()],
                ..Fake::default()
            };
            assert_eq!(
                resolve(&mut host, "0.0.1", linux(), SourceMode::Auto),
                Ok(BINARY.into()),
                "existing={existing}"
            );
            assert!(host.is_file(BINARY));
            assert!(host.is_file(ENGINE));
            assert!(host.calls.iter().any(|call| call.starts_with("download ")));

            let mut offline = Fake {
                files: vec![existing.into()],
                dirs: vec!["vlie-0.0.1-linux-x64-musl".into()],
                download_error: Some("offline".into()),
                ..Fake::default()
            };
            assert!(resolve(&mut offline, "0.0.1", linux(), SourceMode::Auto).is_err());
            assert!(!offline.dirs.iter().any(|d| d.ends_with(".partial")));
        }
    }

    #[test]
    fn nothing_found_names_every_place_searched() {
        let mut host = Fake {
            download_error: Some("not granted".into()),
            ..Fake::default()
        };
        let error = resolve(&mut host, "0.0.1", linux(), SourceMode::Auto).unwrap_err();
        assert!(error.contains("v0.0.1 release (not granted)"), "{error}");
        assert!(error.contains("releases/tag/v0.0.1"), "{error}");
        assert!(error.contains("lsp.vlie.binary.path"), "{error}");
        assert!(error.contains("lsp.vlie.binary.arguments"), "{error}");
        assert!(error.contains("[\"lsp\"]"), "{error}");
    }
}
