// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask release checksums`: `SHA256SUMS` and the `.sha256` files.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs::File;
use std::io;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use clap::Args;
use sha2::{Digest, Sha256};

use super::platforms::AssetKind;
use vlie_xtask_core::filesystem::{
    OsFiles,
    effects::{EntryKind, FileSystem},
};

/// The file that lists the checksums of a release.
pub const SUMS: &str = "SHA256SUMS";

#[derive(Args)]
pub struct ChecksumsArgs {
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

pub fn run(args: &ChecksumsArgs) -> Result<()> {
    if let Some(version) = &args.version {
        write(&args.directory, version)
    } else {
        check(&args.directory)?;
        Ok(())
    }
}

/// Writes a `.sha256` file beside each archive, and `SHA256SUMS` for all.
///
/// # Errors
///
/// The archives are incomplete, unreadable, or the manifests cannot be written.
pub fn write(directory: &Path, version: &str) -> Result<()> {
    write_with(&mut OsFiles, directory, version, |_, path| sha256(path))
}

/// Validates every input before writing sorted archive checksum records.
///
/// # Errors
///
/// Archive names, digests, output entries, or file operations fail validation.
pub fn write_with(
    files: &mut dyn FileSystem,
    directory: &Path,
    version: &str,
    mut digest: impl FnMut(&dyn FileSystem, &Path) -> Result<String>,
) -> Result<()> {
    let kind = AssetKind::Archives;
    let found = names_with(files, directory, kind.extensions())?;
    kind.validate(version, &found)?;
    let mut records = Vec::new();
    let mut sums = String::new();
    for archive in kind.names(version) {
        let record = record_for(&archive, &digest(files, &directory.join(&archive))?)?;
        let sidecar = directory.join(format!("{archive}.sha256"));
        output_entry(files, &sidecar)?;
        sums.push_str(&record);
        records.push((sidecar, record));
    }
    let manifest = directory.join(SUMS);
    output_entry(files, &manifest)?;
    for (path, record) in records {
        files.write(&path, record.as_bytes())?;
    }
    files.write(&manifest, sums.as_bytes())?;
    let _ = write!(std::io::stdout(), "{sums}");
    Ok(())
}

fn output_entry(files: &dyn FileSystem, path: &Path) -> Result<()> {
    match files.entry_kind(path) {
        Ok(EntryKind::File) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Ok(_) => bail!("{} is not a regular checksum record", path.display()),
        Err(error) => Err(error.into()),
    }
}

/// Checks every file that `SHA256SUMS` lists, and returns the list.
///
/// # Errors
///
/// The manifest or an asset is missing or invalid, or a checksum differs.
pub fn check(directory: &Path) -> Result<BTreeMap<String, String>> {
    check_with(&OsFiles, directory, |_, path| sha256(path))
}

/// Validates a directory through the supplied file and checksum operations.
///
/// # Errors
///
/// The manifest or an asset is missing or invalid, or a checksum differs.
pub fn check_with(
    files: &dyn FileSystem,
    directory: &Path,
    mut digest: impl FnMut(&dyn FileSystem, &Path) -> Result<String>,
) -> Result<BTreeMap<String, String>> {
    let text = manifest(files, directory)?;
    verify(&text, |name| {
        let path = directory.join(name);
        regular_asset(files, &path)?;
        digest(files, &path)
    })
}

/// Validates the checksum manifest against the supplied file checksum reader.
///
/// # Errors
/// Returns a malformed record, missing file, or checksum mismatch.
pub fn verify(
    text: &str,
    mut digest: impl FnMut(&str) -> Result<String>,
) -> Result<BTreeMap<String, String>> {
    let sums = parse(text)?;
    for (name, expected) in &sums {
        let actual = digest(name)?;
        ensure!(
            actual == *expected,
            "{name} has the SHA-256 {actual}, and {SUMS} lists {expected}"
        );
        let _ = writeln!(std::io::stdout(), "{name}: OK");
    }
    Ok(sums)
}

/// Checks one file against the record that names exactly it.
///
/// # Errors
///
/// The manifest or asset is missing or invalid, or its checksum differs.
pub fn check_file(directory: &Path, name: &str) -> Result<()> {
    check_file_with(&OsFiles, directory, name, |_, path| sha256(path))
}

/// Checks the one requested record through explicit filesystem and digest ports.
///
/// # Errors
///
/// The manifest or asset is missing or invalid, or its checksum differs.
pub fn check_file_with(
    files: &dyn FileSystem,
    directory: &Path,
    name: &str,
    digest: impl FnOnce(&dyn FileSystem, &Path) -> Result<String>,
) -> Result<()> {
    let sums = parse(&manifest(files, directory)?)?;
    let expected = sums
        .get(name)
        .with_context(|| format!("{SUMS} has no checksum for {name}"))?;
    let path = directory.join(name);
    regular_asset(files, &path)?;
    ensure!(
        digest(files, &path)? == *expected,
        "{name} does not match {SUMS}"
    );
    Ok(())
}

fn manifest(files: &dyn FileSystem, directory: &Path) -> Result<String> {
    let path = directory.join(SUMS);
    regular_asset(files, &path)?;
    files
        .read_text(&path)
        .with_context(|| format!("reading {}", path.display()))
}

fn regular_asset(files: &dyn FileSystem, path: &Path) -> Result<()> {
    ensure!(
        files.entry_kind(path)? == EntryKind::File,
        "{} is not a regular asset",
        path.display()
    );
    Ok(())
}

/// The checksum of each name. Every line must be `<sha256>  <name>`, as
/// `sha256sum` writes it for a file in the current folder.
///
/// # Errors
///
/// A record has an invalid digest or root name, or the manifest is empty or duplicated.
pub fn parse(text: &str) -> Result<BTreeMap<String, String>> {
    let mut sums = BTreeMap::new();
    for line in text.lines() {
        let record = line
            .split_once("  ")
            .filter(|(digest, name)| valid_record(digest, name));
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

fn valid_record(digest: &str, name: &str) -> bool {
    digest.len() == 64
        && digest
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        && super::is_root_name(name)
}

/// Formats a digest and a root-relative asset name as one SHA256SUMS record.
///
/// # Errors
/// Returns an error when the supplied digest or asset name cannot be represented.
pub fn record_for(name: &str, digest: &str) -> Result<String> {
    ensure!(
        valid_record(digest, name),
        "malformed checksum record for {name}"
    );
    Ok(format!("{digest}  {name}\n"))
}

/// Computes the SHA-256 digest of a file without loading it into memory.
///
/// # Errors
///
/// Opening or reading the file fails.
pub fn sha256(path: &Path) -> Result<String> {
    let file = File::open(path).with_context(|| format!("opening {}", path.display()))?;
    sha256_reader(file).with_context(|| format!("reading {}", path.display()))
}

/// Computes the SHA-256 digest of the bytes delivered by a reader.
///
/// # Errors
/// Returns a stream read error.
pub fn sha256_reader(mut reader: impl io::Read) -> Result<String> {
    let mut hasher = Sha256::new();
    io::copy(&mut reader, &mut hasher)?;
    let mut text = String::with_capacity(64);
    for byte in hasher.finalize() {
        let _ = write!(text, "{byte:02x}");
    }
    Ok(text)
}

/// The regular asset names in `directory` that end with one of `extensions`, sorted.
///
/// # Errors
///
/// Listing fails, a name is invalid, or a matching entry is not a regular file.
pub fn names(directory: &Path, extensions: &[&str]) -> Result<Vec<String>> {
    names_with(&OsFiles, directory, extensions)
}

/// Lists sorted asset names through the same file operations as bundle assembly.
///
/// # Errors
///
/// Listing fails, a name is invalid, or a matching entry is not a regular file.
pub fn names_with(
    files: &dyn FileSystem,
    directory: &Path,
    extensions: &[&str],
) -> Result<Vec<String>> {
    let mut names = Vec::new();
    for path in files
        .children(directory)
        .with_context(|| format!("listing {}", directory.display()))?
    {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .context("the name of a release asset")?;
        if extensions.iter().any(|extension| name.ends_with(extension)) {
            ensure!(super::is_root_name(name), "invalid asset name: {name}");
            regular_asset(files, &path)?;
            names.push(name.to_owned());
        }
    }
    names.sort();
    Ok(names)
}
