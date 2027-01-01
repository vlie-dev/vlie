// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask release checksums`: `SHA256SUMS` and the `.sha256` files.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::io::Write as _;

use anyhow::{Context, Result, bail, ensure};
use clap::Args;
use sha2::{Digest, Sha256};

use super::platforms::PLATFORMS;

/// The file that lists the checksums of a release.
pub const SUMS: &str = "SHA256SUMS";

#[derive(Args)]
pub(crate) struct ChecksumsArgs {
    /// The folder with the server archives.
    directory: PathBuf,
    /// The version in the names of the eight archives, whose checksums are
    /// written.
    #[arg(long, required_unless_present = "check", conflicts_with = "check")]
    version: Option<String>,
    /// Write nothing, and check each file that `SHA256SUMS` lists.
    #[arg(long)]
    check: bool,
}

pub(super) fn run(args: &ChecksumsArgs) -> Result<()> {
    if let Some(version) = &args.version {
        write(&args.directory, version)
    } else {
        check(&args.directory)?;
        Ok(())
    }
}

/// Writes a `.sha256` file beside each archive, and `SHA256SUMS` for all.
fn write(directory: &Path, version: &str) -> Result<()> {
    let mut expected: Vec<String> = PLATFORMS.iter().map(|p| p.archive(version)).collect();
    expected.sort();
    let found = names(directory, &[".tar.gz", ".zip"])?;
    ensure!(
        found == expected,
        "expected the 8 archives {}, found {}: {}",
        expected.join(", "),
        found.len(),
        found.join(", ")
    );
    let mut sums = String::new();
    for archive in &expected {
        let record = record(directory, archive)?;
        fs::write(directory.join(format!("{archive}.sha256")), &record)?;
        sums.push_str(&record);
    }
    fs::write(directory.join(SUMS), &sums)?;
    let _ = write!(std::io::stdout(), "{sums}");
    Ok(())
}

/// Checks every file that `SHA256SUMS` lists, and returns the list.
pub fn check(directory: &Path) -> Result<BTreeMap<String, String>> {
    let sums = read(directory)?;
    for (name, expected) in &sums {
        let actual = sha256(&directory.join(name))?;
        ensure!(
            actual == *expected,
            "{name} has the SHA-256 {actual}, and {SUMS} lists {expected}"
        );
        let _ = writeln!(std::io::stdout(), "{name}: OK");
    }
    Ok(sums)
}

/// Checks one file against the record that names exactly it.
pub(super) fn check_file(directory: &Path, name: &str) -> Result<()> {
    let sums = read(directory)?;
    let expected = sums
        .get(name)
        .with_context(|| format!("{SUMS} has no checksum for {name}"))?;
    ensure!(
        sha256(&directory.join(name))? == *expected,
        "{name} does not match {SUMS}"
    );
    Ok(())
}

fn read(directory: &Path) -> Result<BTreeMap<String, String>> {
    let path = directory.join(SUMS);
    let text = fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    parse(&text)
}

/// The checksum of each name. Every line must be `<sha256>  <name>`, as
/// `sha256sum` writes it for a file in the current folder.
pub(super) fn parse(text: &str) -> Result<BTreeMap<String, String>> {
    let mut sums = BTreeMap::new();
    for line in text.lines() {
        let record = line.split_once("  ").filter(|(digest, name)| {
            digest.len() == 64
                && digest
                    .bytes()
                    .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
                && !name.is_empty()
                && !name.contains(['/', '\\'])
        });
        let Some((digest, name)) = record else {
            bail!("malformed checksum record: {line}");
        };
        ensure!(
            sums.insert(name.to_owned(), digest.to_owned()).is_none(),
            "two checksums for {name}"
        );
    }
    ensure!(!sums.is_empty(), "no checksum records");
    Ok(sums)
}

/// The line of `SHA256SUMS` for a file.
pub fn record(directory: &Path, name: &str) -> Result<String> {
    Ok(format!("{}  {name}\n", sha256(&directory.join(name))?))
}

pub(super) fn sha256(path: &Path) -> Result<String> {
    let mut file = File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let mut hasher = Sha256::new();
    io::copy(&mut file, &mut hasher).with_context(|| format!("reading {}", path.display()))?;
    let mut text = String::with_capacity(64);
    for byte in hasher.finalize() {
        let _ = write!(text, "{byte:02x}");
    }
    Ok(text)
}

/// The names in `directory` that end with one of `extensions`, sorted.
pub(super) fn names(directory: &Path, extensions: &[&str]) -> Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in
        fs::read_dir(directory).with_context(|| format!("listing {}", directory.display()))?
    {
        let name = entry?.file_name().to_string_lossy().into_owned();
        if extensions.iter().any(|extension| name.ends_with(extension)) {
            names.push(name);
        }
    }
    names.sort();
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn archives(version: &str) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for platform in &PLATFORMS {
            fs::write(dir.path().join(platform.archive(version)), platform.name).unwrap();
        }
        dir
    }

    #[test]
    fn eight_archives_get_a_record_each_and_one_list() {
        let dir = archives("1.2.3");
        write(dir.path(), "1.2.3").unwrap();
        let sums = check(dir.path()).unwrap();
        assert_eq!(sums.len(), 8);
        let one = fs::read_to_string(dir.path().join("vlie-1.2.3-win32-x64.zip.sha256")).unwrap();
        assert_eq!(
            one,
            format!(
                "{}  vlie-1.2.3-win32-x64.zip\n",
                sums["vlie-1.2.3-win32-x64.zip"]
            )
        );
    }

    #[test]
    fn a_missing_extra_or_misnamed_archive_stops_the_checksums() {
        let dir = archives("1.2.3");
        assert!(write(dir.path(), "1.2.4").is_err());
        fs::write(dir.path().join("vlie-1.2.3-linux-s390x.tar.gz"), "").unwrap();
        assert!(write(dir.path(), "1.2.3").is_err());
        let dir = archives("1.2.3");
        fs::remove_file(dir.path().join("vlie-1.2.3-darwin-x64.tar.gz")).unwrap();
        assert!(write(dir.path(), "1.2.3").is_err());
        assert!(!dir.path().join(SUMS).exists());
    }

    #[test]
    fn a_changed_or_missing_file_fails_the_check() {
        let dir = archives("1.2.3");
        write(dir.path(), "1.2.3").unwrap();
        let archive = dir.path().join("vlie-1.2.3-win32-x64.zip");
        fs::write(&archive, "tampered").unwrap();
        assert!(check(dir.path()).is_err());
        assert!(check_file(dir.path(), "vlie-1.2.3-win32-x64.zip").is_err());
        check_file(dir.path(), "vlie-1.2.3-darwin-x64.tar.gz").unwrap();
        fs::remove_file(&archive).unwrap();
        assert!(check(dir.path()).is_err());
    }

    /// A record of another file whose name contains the archive's says nothing
    /// about the archive.
    #[test]
    fn a_record_counts_only_for_its_whole_name() {
        let digest = "a".repeat(64);
        let sums = parse(&format!("{digest}  old-a.zip\n{digest}  a.zip.sha256\n")).unwrap();
        assert!(!sums.contains_key("a.zip"));
        for malformed in [
            format!("{digest} a.zip"),
            format!("{digest}  ./a.zip"),
            format!("{}  a.zip", &digest[1..]),
            format!("Z{}  a.zip", &digest[1..]),
            format!("{digest}  a.zip\n{digest}  a.zip"),
            String::new(),
        ] {
            assert!(parse(&malformed).is_err(), "{malformed}");
        }
    }
}
