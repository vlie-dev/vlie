// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask release-zip`: write a deflated `.zip` archive from files in a
//! staging directory without invoking Python or an external `zip` binary.

use std::fs::{self, File};
use std::io;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

#[derive(clap::Args)]
pub(crate) struct ZipArgs {
    /// Destination `.zip` file path.
    archive: PathBuf,
    /// Directory containing the files to archive.
    #[arg(long)]
    dir: PathBuf,
    /// Relative file paths inside `--dir` to write at the archive root.
    #[arg(required = true)]
    entries: Vec<PathBuf>,
}

pub(crate) fn run(args: &ZipArgs) -> Result<()> {
    create_zip(&args.archive, &args.dir, &args.entries)
}

fn create_zip(archive: &Path, dir: &Path, entries: &[PathBuf]) -> Result<()> {
    if let Some(parent) = archive.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .with_context(|| format!("creating directory {}", parent.display()))?;
    }
    let file =
        File::create(archive).with_context(|| format!("creating archive {}", archive.display()))?;
    let mut writer = ZipWriter::new(file);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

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

    writer
        .finish()
        .with_context(|| format!("finalizing archive {}", archive.display()))?;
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
}
