// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Finding the server binary when `lsp.vlie.binary.path` is unset: the
//! exact-version release, then `PATH`. The steps reach Zed through [`Host`],
//! so unit tests run them against a fake.

use crate::release;

/// What the resolver needs from Zed and the file system.
pub trait Host {
    /// Whether `path` is a file in the extension's working directory.
    fn is_file(&self, path: &str) -> bool;
    /// Downloads `url` and unpacks it into the directory `dir`. Zed refuses
    /// this unless the user granted `download_file`.
    fn download(&mut self, url: &str, dir: &str, zip: bool) -> Result<(), String>;
    fn make_executable(&mut self, path: &str) -> Result<(), String>;
    fn rename(&mut self, from: &str, to: &str) -> Result<(), String>;
    /// Removes a directory and its contents, if it exists.
    fn remove_dir_all(&mut self, path: &str);
    /// The path of `name` on `PATH`.
    fn which(&self, name: &str) -> Option<String>;
    /// Shows or clears the "downloading" status of the server.
    fn set_downloading(&mut self, downloading: bool);
}

/// The server binary: the cached or downloaded `v<version>` release, else
/// `vlie` on `PATH`. `platform` is the host's release platform or why it has
/// none.
pub fn resolve(
    host: &mut impl Host,
    version: &str,
    platform: Result<&str, String>,
) -> Result<String, String> {
    let skipped = match release_binary(host, version, platform) {
        Ok(binary) => return Ok(binary),
        Err(reason) => reason,
    };
    host.which("vlie").ok_or_else(|| {
        format!(
            "Vlie's server was not found. Searched the v{version} release ({skipped}) and \
             `vlie` on PATH. Install it from https://github.com/{}/releases/tag/v{version}, \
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
    let binary = release::binary_path(version, platform);
    if host.is_file(&binary) {
        return Ok(binary);
    }

    let dir = release::install_dir(version, platform);
    let staging = format!("{dir}.partial");
    host.remove_dir_all(&staging);
    host.set_downloading(true);
    let installed = host
        .download(
            &release::archive_url(version, platform),
            &staging,
            release::is_zip(platform),
        )
        .and_then(|()| host.make_executable(&release::binary_path_in(&staging, platform)))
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

    #[derive(Default)]
    struct Fake {
        files: Vec<String>,
        dirs: Vec<String>,
        path: Option<String>,
        download_error: Option<String>,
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
                self.files.push(format!("{dir}/vlie"));
                return Err(error.clone());
            }
            self.dirs.push(dir.to_string());
            self.files.push(format!("{dir}/vlie"));
            Ok(())
        }
        fn make_executable(&mut self, path: &str) -> Result<(), String> {
            self.calls.push(format!("chmod {path}"));
            Ok(())
        }
        fn rename(&mut self, from: &str, to: &str) -> Result<(), String> {
            self.calls.push(format!("rename {from} {to}"));
            let prefix = format!("{from}/");
            for file in &mut self.files {
                if let Some(rest) = file.strip_prefix(&prefix) {
                    *file = format!("{to}/{rest}");
                }
            }
            Ok(())
        }
        fn remove_dir_all(&mut self, path: &str) {
            let prefix = format!("{path}/");
            self.files.retain(|file| !file.starts_with(&prefix));
            self.dirs.retain(|dir| dir != path);
        }
        fn which(&self, name: &str) -> Option<String> {
            assert_eq!(name, "vlie");
            self.path.clone()
        }
        fn set_downloading(&mut self, downloading: bool) {
            self.calls.push(format!("downloading={downloading}"));
        }
    }

    fn linux() -> Result<&'static str, String> {
        Ok("linux-x64-musl")
    }

    #[test]
    fn a_cached_release_is_used_without_the_network() {
        let mut host = Fake {
            files: vec![BINARY.into()],
            path: Some("/bin/vlie".into()),
            ..Fake::default()
        };
        assert_eq!(resolve(&mut host, "0.0.1", linux()), Ok(BINARY.into()));
        assert!(host.calls.is_empty());
    }

    #[test]
    fn the_release_downloads_into_staging_and_moves_into_place() {
        let mut host = Fake::default();
        assert_eq!(resolve(&mut host, "0.0.1", linux()), Ok(BINARY.into()));
        assert_eq!(
            host.calls,
            [
                "downloading=true",
                "download https://github.com/vlie-dev/vlie/releases/download/v0.0.1/vlie-0.0.1-linux-x64-musl.tar.gz vlie-0.0.1-linux-x64-musl.partial zip=false",
                "chmod vlie-0.0.1-linux-x64-musl.partial/vlie",
                "rename vlie-0.0.1-linux-x64-musl.partial vlie-0.0.1-linux-x64-musl",
                "downloading=false",
            ]
        );
        assert!(host.is_file(BINARY));
    }

    #[test]
    fn windows_downloads_a_zip() {
        let mut host = Fake::default();
        resolve(&mut host, "0.0.1", Ok("win32-x64")).unwrap();
        assert!(host.calls[1].ends_with("zip=true"), "{:?}", host.calls);
    }

    #[test]
    fn a_refused_download_falls_back_to_path() {
        let mut host = Fake {
            download_error: Some("download_file is not granted".into()),
            path: Some("/usr/bin/vlie".into()),
            ..Fake::default()
        };
        assert_eq!(
            resolve(&mut host, "0.0.1", linux()),
            Ok("/usr/bin/vlie".into())
        );
        assert_eq!(
            host.calls.last().map(String::as_str),
            Some("downloading=false")
        );
    }

    #[test]
    fn a_failed_download_leaves_no_binary_to_reuse() {
        let mut host = Fake {
            download_error: Some("connection reset".into()),
            path: Some("/usr/bin/vlie".into()),
            ..Fake::default()
        };
        assert_eq!(
            resolve(&mut host, "0.0.1", linux()),
            Ok("/usr/bin/vlie".into())
        );
        assert!(!host.is_file(BINARY));
        assert!(
            host.files.is_empty() && host.dirs.is_empty(),
            "{:?}",
            host.files
        );
        // The next start tries the download again and reaches PATH again.
        assert_eq!(
            resolve(&mut host, "0.0.1", linux()),
            Ok("/usr/bin/vlie".into())
        );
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
        resolve(&mut host, "0.0.1", linux()).unwrap();
        assert_eq!(host.files, [BINARY]);
    }

    #[test]
    fn an_unsupported_host_uses_path() {
        let mut host = Fake {
            path: Some("/opt/vlie".into()),
            ..Fake::default()
        };
        let platform = release::platform_name(release::Os::Linux, release::Arch::X86);
        assert_eq!(
            resolve(&mut host, "0.0.1", platform),
            Ok("/opt/vlie".into())
        );
        assert!(host.calls.is_empty());
    }

    #[test]
    fn nothing_found_names_every_place_searched() {
        let mut host = Fake {
            download_error: Some("not granted".into()),
            ..Fake::default()
        };
        let error = resolve(&mut host, "0.0.1", linux()).unwrap_err();
        assert!(error.contains("v0.0.1 release (not granted)"), "{error}");
        assert!(error.contains("PATH"), "{error}");
        assert!(error.contains("releases/tag/v0.0.1"), "{error}");
        assert!(error.contains("binary.arguments"), "{error}");
    }
}
