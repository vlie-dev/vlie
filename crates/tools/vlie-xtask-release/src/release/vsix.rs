// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask release check-vsix`: the packages of the Visual Studio Code
//! extension.

use std::fs::File;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use clap::Args;

use super::checksums;
use super::platforms::{PLATFORMS, Platform};

#[derive(Args)]
pub(crate) struct CheckVsixArgs {
    /// The folder with the packages.
    directory: PathBuf,
    version: String,
}

/// Requires a package for each platform, with the notices and a pair that can
/// be started where a file has a mode.
pub(super) fn run(args: &CheckVsixArgs) -> Result<()> {
    let mut expected: Vec<String> = PLATFORMS
        .iter()
        .map(|platform| platform.vsix_package(&args.version))
        .collect();
    expected.sort();
    let found = checksums::names(&args.directory, &[".vsix"])?;
    ensure!(
        found == expected,
        "expected the 8 packages {}, found {}",
        expected.join(", "),
        found.join(", ")
    );
    for platform in &PLATFORMS {
        let name = platform.vsix_package(&args.version);
        check(&args.directory.join(&name), platform).with_context(|| name.clone())?;
        let _ = writeln!(std::io::stdout(), "{name}: OK");
    }
    Ok(())
}

fn check(package: &Path, platform: &Platform) -> Result<()> {
    let mut zip = zip::ZipArchive::new(File::open(package)?)?;
    let mut notices = String::new();
    zip.by_name("extension/server/THIRD-PARTY-NOTICES.txt")
        .context("no server notices")?
        .read_to_string(&mut notices)?;
    ensure!(!notices.trim().is_empty(), "empty server notices");
    for binary in platform.binaries() {
        let entry = zip
            .by_name(&format!("extension/server/{binary}"))
            .with_context(|| format!("no {binary}"))?;
        ensure!(entry.is_file() && entry.size() > 0, "{binary} is empty");
        let mode = entry.unix_mode().unwrap_or(0);
        ensure!(
            platform.is_windows() || mode & 0o700 == 0o700,
            "{binary} is not executable"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use zip::ZipWriter;
    use zip::write::SimpleFileOptions;

    use super::*;

    fn write(path: &Path, files: &[(&str, u32)]) {
        let mut zip = ZipWriter::new(File::create(path).unwrap());
        for (name, mode) in files {
            let options = SimpleFileOptions::default().unix_permissions(*mode);
            zip.start_file(format!("extension/server/{name}"), options)
                .unwrap();
            zip.write_all(name.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
    }

    fn packages() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for platform in &PLATFORMS {
            let [client, engine] = platform.binaries();
            write(
                &dir.path().join(platform.vsix_package("1.2.3")),
                &[
                    (client, 0o755),
                    (engine, 0o755),
                    ("THIRD-PARTY-NOTICES.txt", 0o644),
                ],
            );
        }
        dir
    }

    fn checked(dir: &tempfile::TempDir) -> Result<()> {
        run(&CheckVsixArgs {
            directory: dir.path().to_owned(),
            version: "1.2.3".to_owned(),
        })
    }

    #[test]
    fn each_package_has_its_pair_and_the_notices() {
        let dir = packages();
        checked(&dir).unwrap();
        let notices = ("THIRD-PARTY-NOTICES.txt", 0o644);
        let linux = dir.path().join("vlie-1.2.3-linux-x64.vsix");
        for files in [
            &[("vlie", 0o755), ("vlied", 0o644), notices][..],
            &[("vlie", 0o755), notices],
            &[("vlie", 0o755), ("vlied", 0o755)],
        ] {
            write(&linux, files);
            assert!(checked(&dir).is_err(), "{files:?}");
        }
        // Windows takes no mode from a package.
        let dir = packages();
        write(
            &dir.path().join("vlie-1.2.3-win32-x64.vsix"),
            &[("vlie.exe", 0o644), ("vlied.exe", 0o644), notices],
        );
        checked(&dir).unwrap();
    }

    #[test]
    fn a_missing_or_an_extra_package_is_refused() {
        let dir = packages();
        write(&dir.path().join("vlie-1.2.3-linux-riscv64.vsix"), &[]);
        assert!(checked(&dir).is_err());
        let dir = packages();
        std::fs::remove_file(dir.path().join("vlie-1.2.3-alpine-x64.vsix")).unwrap();
        assert!(checked(&dir).is_err());
    }
}
