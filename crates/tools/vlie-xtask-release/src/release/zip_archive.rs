// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The `.zip` archives of a release, written without an external `zip`.

use std::fs::{self, File};
use std::io::{self, Read, Seek, Write};
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipWriter};

use super::checksums;
use super::platforms::{AssetKind, PLATFORMS, Platform};
use vlie_xtask_core::filesystem::effects::FileSystem;

/// Writes the named files of `dir` to a deflated archive.
pub fn create_zip(archive: &Path, dir: &Path, entries: &[PathBuf]) -> Result<()> {
    if let Some(parent) = archive.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .with_context(|| format!("creating directory {}", parent.display()))?;
    }
    let file =
        File::create(archive).with_context(|| format!("creating archive {}", archive.display()))?;
    let written = write_entries(file, dir, entries)
        .with_context(|| format!("writing archive {}", archive.display()));
    if written.is_err() {
        // A cut-off archive must not pass for a finished one.
        let _ = fs::remove_file(archive);
    }
    written
}

/// Writes `entries` in their order. The same files give the same bytes: no
/// time and no mode of the build machine is recorded.
fn write_entries(file: File, dir: &Path, entries: &[PathBuf]) -> Result<()> {
    let mut writer = ZipWriter::new(file);
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .last_modified_time(DateTime::default())
        .unix_permissions(0o644);

    for entry in entries {
        let name = validate_entry_name(entry)?;
        let source_path = dir.join(entry);
        let mut source = File::open(&source_path)
            .with_context(|| format!("opening archive entry {}", source_path.display()))?;
        writer
            .start_file(&name, options)
            .with_context(|| format!("starting zip entry {name}"))?;
        io::copy(&mut source, &mut writer).with_context(|| format!("writing zip entry {name}"))?;
    }

    writer.finish().context("finalizing the archive")?;
    Ok(())
}

fn validate_entry_name(entry: &Path) -> Result<String> {
    let mut parts = Vec::new();
    for component in entry.components() {
        match component {
            Component::Normal(part) => {
                let text = part
                    .to_str()
                    .with_context(|| format!("non-UTF-8 archive entry {}", entry.display()))?;
                parts.push(text);
            }
            _ => bail!("archive entry must be a relative path: {}", entry.display()),
        }
    }
    ensure!(!parts.is_empty(), "archive entry path must not be empty");
    Ok(parts.join("/"))
}

/// Checks a VSIX archive's bundled server pair and notices against the
/// target platform, using any seekable archive source.
///
/// # Errors
///
/// Invalid or missing ZIP entries, empty required contents, or a missing
/// executable mode for a non-Windows target.
pub fn check_vsix(package: impl Read + Seek, platform: &Platform) -> Result<()> {
    let mut zip = zip::ZipArchive::new(package)?;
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

/// Checks the complete set of native VSIX packages and each bundled server.
///
/// # Errors
///
/// The set is incomplete, a package is unreadable, or its contents are invalid.
pub fn check_packages<R: Read + Seek>(
    files: &dyn FileSystem,
    directory: &Path,
    version: &str,
    mut open: impl FnMut(&dyn FileSystem, &Path) -> Result<R>,
) -> Result<()> {
    let kind = AssetKind::Vsix;
    kind.validate(
        version,
        &checksums::names_with(files, directory, kind.extensions())?,
    )?;
    for platform in &PLATFORMS {
        let name = platform.vsix_package(version);
        let file = open(files, &directory.join(&name)).with_context(|| name.clone())?;
        check_vsix(file, platform).with_context(|| name.clone())?;
        let _ = writeln!(std::io::stdout(), "{name}: OK");
    }
    Ok(())
}
