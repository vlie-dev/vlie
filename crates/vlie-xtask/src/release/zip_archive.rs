// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The `.zip` archives of a release, written without an external `zip`.

use std::fs::{self, File};
use std::io;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipWriter};

/// Writes the named files of `dir` to a deflated archive.
pub(super) fn create_zip(archive: &Path, dir: &Path, entries: &[PathBuf]) -> Result<()> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::io::Read;
    use zip::ZipArchive;

    #[test]
    fn writes_deflated_entries_at_archive_root() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let stage = dir.path().join("stage");
        fs::create_dir(&stage)?;
        fs::write(stage.join("vlie.exe"), b"client-bytes")?;
        fs::write(stage.join("LICENSE"), b"Apache-2.0\n")?;
        let out = dir.path().join("out/vlie.zip");

        create_zip(
            &out,
            &stage,
            &[PathBuf::from("vlie.exe"), PathBuf::from("LICENSE")],
        )?;

        let mut archive = ZipArchive::new(File::open(&out)?)?;
        let mut read = BTreeMap::new();
        for idx in 0..archive.len() {
            let mut entry = archive.by_index(idx)?;
            // No clock of the build machine reaches the archive.
            assert_eq!(entry.last_modified(), Some(DateTime::default()));
            assert_eq!(entry.unix_mode().map(|mode| mode & 0o777), Some(0o644));
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes)?;
            read.insert(entry.name()?.into_owned(), bytes);
        }
        assert_eq!(
            read.get("vlie.exe").map(Vec::as_slice),
            Some(b"client-bytes".as_slice())
        );
        assert_eq!(
            read.get("LICENSE").map(Vec::as_slice),
            Some(b"Apache-2.0\n".as_slice())
        );
        Ok(())
    }

    #[test]
    fn rejects_parent_traversal_and_missing_files() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let out = dir.path().join("out.zip");
        assert!(create_zip(&out, dir.path(), &[PathBuf::from("../secret")]).is_err());
        assert!(create_zip(&out, dir.path(), &[PathBuf::from("missing.txt")]).is_err());
        Ok(())
    }

    #[test]
    fn a_failed_run_leaves_no_archive() -> Result<()> {
        let dir = tempfile::tempdir()?;
        fs::write(dir.path().join("LICENSE"), b"Apache-2.0\n")?;
        let out = dir.path().join("out.zip");
        let entries = [PathBuf::from("LICENSE"), PathBuf::from("missing.txt")];
        assert!(create_zip(&out, dir.path(), &entries).is_err());
        assert!(!out.exists());
        Ok(())
    }
}
