// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Collect semantic source-range records from the reference compilers and
//! from a local `vlie check` of the same workspace.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result};
use vlie_fixtures::inferred_types::{
    CompilerTypeRow, TypeCoordinates, TypeRecord, decode_type_json,
};

/// The private output path that an oracle-owned local check writes after
/// analyzing its selected files with its actual project model.
const VLIE_TYPES: &str = "VLIE_ORACLE_TYPE_RECORDS";

/// Add type output to a Vlie process without changing its diagnostic format.
pub(super) fn configure_vlie(command: &mut Command, path: &Path) -> Result<()> {
    // A previous comparison may have used this scratch path. Until the
    // new check writes valid JSON, no type capture exists for this run.
    fs::File::create(path)
        .with_context(|| format!("preparing Vlie type records {}", path.display()))?;
    command.env(VLIE_TYPES, path);
    Ok(())
}

/// Read the types of a completed local check. A missing file is a failed
/// capture, rather than a successful compilation with no inferred types.
pub(super) fn read_vlie(path: &Path) -> Result<Vec<TypeRecord>> {
    let input =
        fs::read(path).with_context(|| format!("reading Vlie type records {}", path.display()))?;
    decode_type_json(&input).context("decoding Vlie's type records")
}

/// Convert compiler UTF-16 offsets to source ranges and assign file names
/// from the same staged input map used for diagnostic comparison.
pub(super) fn compiler_records(
    rows: Vec<CompilerTypeRow>,
    files: &[(PathBuf, String)],
) -> Result<Vec<TypeRecord>> {
    let mut sources = std::collections::BTreeMap::new();
    for (path, name) in files {
        let bytes =
            fs::read(path).with_context(|| format!("reading type source {}", path.display()))?;
        let source = String::from_utf8_lossy(&bytes).into_owned();
        sources.insert(fs::canonicalize(path)?, (name, source));
    }
    let positions: std::collections::BTreeMap<_, _> = sources
        .iter()
        .map(|(path, (name, source))| (path.clone(), (*name, TypeCoordinates::new(source))))
        .collect();
    let mut records = Vec::new();
    for row in rows {
        let path = Path::new(&row.path);
        let Ok(path) = fs::canonicalize(path) else {
            continue;
        };
        if let Some((name, coordinates)) = positions.get(&path) {
            records.push(
                row.into_record_at((*name).clone(), coordinates)
                    .map_err(anyhow::Error::msg)?,
            );
        }
    }
    Ok(records)
}

/// Attribute Java sources using their pinned compiler and compilation options.
pub(super) fn java(
    javac: &Path,
    options: &[OsString],
    files: &[(PathBuf, String)],
) -> Result<Vec<TypeRecord>> {
    let root = super::workspace_root()?;
    let java = javac.with_file_name(format!("java{}", std::env::consts::EXE_SUFFIX));
    let sources: Vec<_> = files.iter().map(|(path, _)| path.clone()).collect();
    let rows = crate::verdict::capture_javac_types(
        &java,
        &root.join(crate::verdict::HELPER),
        options,
        &sources,
    )?;
    compiler_records(rows, files)
}

/// Build the compiler plugin once per pinned Kotlin installation, before
/// parallel compilation units use it.
pub(super) fn kotlin_plugin(home: &Path, scratch: &Path) -> Result<PathBuf> {
    let root = super::workspace_root()?;
    let java = std::env::var_os("JAVA_HOME")
        .map(PathBuf::from)
        .map(|home| {
            home.join("bin")
                .join(format!("java{}", std::env::consts::EXE_SUFFIX))
        })
        .unwrap_or_else(|| PathBuf::from("java"));
    crate::verdict::kotlin::type_plugin(
        &java,
        home,
        &root.join("tools/kotlinc-verdict/KotlinVerdict.java"),
        scratch,
    )
}

/// Add resolved FIR capture to a kotlinc invocation.
pub(super) fn configure_kotlin(command: &mut Command, plugin: &Path, output: &Path) -> Result<()> {
    fs::File::create(output)?;
    command.args(crate::verdict::kotlin::type_args(plugin, output));
    Ok(())
}

/// Read the FIR records attributed during the compilation.
pub(super) fn read_kotlin(path: &Path, files: &[(PathBuf, String)]) -> Result<Vec<TypeRecord>> {
    compiler_records(crate::verdict::kotlin::read_type_rows(path)?, files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reused_capture_requires_new_output() {
        let scratch = tempfile::tempdir().expect("capture directory");
        let path = scratch.path().join("vlie-type-model.json");
        fs::write(&path, "[]").expect("previous capture");
        assert!(read_vlie(&path).unwrap().is_empty());

        configure_vlie(&mut Command::new("vlie"), &path).expect("new capture path");
        assert!(read_vlie(&path).is_err());
    }
}
