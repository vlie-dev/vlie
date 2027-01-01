// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Migrate committed compiler observations without starting a compiler.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use vlie_core::{JavaVersion, KotlinVersion, Language};
use vlie_fixtures::inferred_types::{
    KnownTypeDifference, TYPE_SIDECAR_SUFFIX, TypeSnapshot, decode_type_json, fixture_type_hash,
};
use vlie_fixtures::{
    FixtureCompiler, FixtureHeaderEncoding, FixtureHeaderSplit, ReferencePins,
    split_multi_file_fixture,
};
use walkdir::WalkDir;

use super::{AFTER_EDIT, CompilerInputs};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoteUpdate {
    source_hash: String,
    differences: Vec<KnownTypeDifference>,
}

/// Convert each supplied sidecar atomically once all inputs have passed
/// validation and the compact representation has round-tripped exactly.
pub(super) fn run(
    paths: &[PathBuf],
    pins: &ReferencePins,
    dry_run: bool,
    note_manifest: Option<&Path>,
) -> Result<()> {
    let mut notes: BTreeMap<PathBuf, NoteUpdate> = match note_manifest {
        Some(path) => decode_type_json(&fs::read(path)?)
            .with_context(|| format!("reading exact type differences in {}", path.display()))?,
        None => BTreeMap::new(),
    };
    let mut records = BTreeSet::new();
    for path in paths {
        if path.is_file() {
            let mut record = path.clone();
            if !record.to_string_lossy().ends_with(TYPE_SIDECAR_SUFFIX) {
                let mut name = path.as_os_str().to_os_string();
                name.push(TYPE_SIDECAR_SUFFIX);
                record = name.into();
            }
            records.insert(record);
        } else {
            for entry in WalkDir::new(path) {
                let entry = entry.with_context(|| format!("reading {}", path.display()))?;
                if entry.file_type().is_file()
                    && entry
                        .file_name()
                        .to_string_lossy()
                        .ends_with(TYPE_SIDECAR_SUFFIX)
                {
                    records.insert(entry.into_path());
                }
            }
        }
    }
    if records.is_empty() {
        bail!("no compiler type snapshots under the given paths");
    }
    let mut updates = Vec::new();
    let mut before = 0;
    let mut after = 0;
    let mut largest = 0;
    for record in &records {
        let name = record
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_suffix(TYPE_SIDECAR_SUFFIX))
            .context("a compiler type snapshot must have a fixture file name")?;
        let fixture = record.with_file_name(name);
        let bytes = fs::read(record).with_context(|| format!("reading {}", record.display()))?;
        let mut snapshot = TypeSnapshot::from_compact_json(&bytes)
            .or_else(|_| TypeSnapshot::from_legacy_json(&bytes))
            .map_err(anyhow::Error::msg)
            .with_context(|| format!("reading {}", record.display()))?;
        let raw = fs::read(&fixture).with_context(|| format!("reading {}", fixture.display()))?;
        let compilers = compiler_versions(&fixture, &raw, pins)?;
        snapshot
            .validate(&compilers, &fixture_type_hash(&raw))
            .map_err(anyhow::Error::msg)
            .with_context(|| {
                format!(
                    "{} requires `cargo xtask verdict {}`",
                    record.display(),
                    fixture.display()
                )
            })?;
        if let Some(update) = notes.remove(&fixture) {
            apply_notes(&mut snapshot, update).with_context(|| {
                format!("updating exact type differences in {}", record.display())
            })?;
        }
        let compact = snapshot.to_compact_json().map_err(anyhow::Error::msg)?;
        let decoded = TypeSnapshot::from_compact_json(&compact).map_err(anyhow::Error::msg)?;
        if decoded != snapshot {
            bail!(
                "compact round trip changed observations in {}",
                record.display()
            );
        }
        before += bytes.len();
        after += compact.len();
        largest = largest.max(compact.len());
        if compact != bytes {
            updates.push((record, compact));
        }
    }
    if let Some(path) = notes.keys().next() {
        bail!(
            "the exact type-difference manifest names unselected fixture {}",
            path.display()
        );
    }
    if !dry_run {
        for (path, compact) in &updates {
            vlie_runtime::fs::write_atomic(path, |writer| writer.write_all(compact))
                .with_context(|| format!("writing {}", path.display()))?;
        }
    }
    println!(
        "{} type snapshots, {} {}, {before} bytes -> {after} bytes, largest {largest} bytes",
        records.len(),
        updates.len(),
        if dry_run { "would change" } else { "converted" }
    );
    Ok(())
}

/// A maintainer's explicit manifest changes only the tracked differences.
/// Confirm that each entry's compiler side still names the actual recorded
/// observations. The strict comparison checks the Vlie side independently.
fn apply_notes(snapshot: &mut TypeSnapshot, update: NoteUpdate) -> Result<()> {
    if snapshot.source_hash != update.source_hash {
        bail!("the exact type-difference manifest is stale");
    }
    let mut compiler = BTreeMap::<_, BTreeSet<_>>::new();
    for record in &snapshot.records {
        compiler
            .entry((&record.range, record.role))
            .or_default()
            .insert(record.ty.clone());
    }
    let mut sites = BTreeSet::new();
    for known in &update.differences {
        let difference = &known.difference;
        let key = (&difference.range, difference.role);
        let actual: BTreeSet<_> = difference.compiler.iter().cloned().collect();
        if known.issue == 0
            || known.reason.trim().is_empty()
            || !sites.insert(key)
            || compiler.get(&key).cloned().unwrap_or_default() != actual
            || difference.compiler == difference.vlie
        {
            bail!("invalid exact type difference at {}", difference);
        }
    }
    snapshot.known_differences = update.differences;
    Ok(())
}

/// Resolve the pinned releases from exactly the fixture header and primary
/// source languages used by the verdict capture. Archive helpers and build
/// resources are inputs, but they do not have their own observations.
fn compiler_versions(
    fixture: &Path,
    raw: &[u8],
    pins: &ReferencePins,
) -> Result<BTreeMap<String, String>> {
    let language = fixture
        .extension()
        .and_then(|ext| ext.to_str())
        .map_or(Language::Java, Language::from_extension);
    let split = FixtureHeaderSplit::parse(raw);
    let header = split
        .lines
        .iter()
        .map(|(line, _)| {
            line.as_deref()
                .map(str::to_owned)
                .context("the fixture's header is not valid text")
        })
        .collect::<Result<Vec<_>>>()?;
    let inputs = CompilerInputs::read(&header)?;
    let body = match split.encoding {
        FixtureHeaderEncoding::Ascii => String::from_utf8_lossy(split.body).into_owned(),
        FixtureHeaderEncoding::Utf16 { big_endian, .. } => {
            let units = split.body.as_chunks::<2>().0.iter().map(|&pair| {
                if big_endian {
                    u16::from_be_bytes(pair)
                } else {
                    u16::from_le_bytes(pair)
                }
            });
            char::decode_utf16(units)
                .map(|result| result.unwrap_or('\u{FFFD}'))
                .collect()
        }
    };
    let analyzed = match body
        .match_indices(AFTER_EDIT)
        .find(|(index, _)| *index == 0 || body.as_bytes()[index - 1] == b'\n')
    {
        Some((index, _)) => &body[..index],
        None => body.as_str(),
    };
    let files = split_multi_file_fixture(analyzed, language);
    let languages: Vec<_> = files
        .iter()
        .filter(|file| {
            !file.in_archive()
                && !file.on_source_path()
                && file.class_path_class().is_none()
                && file.prebuilt_jar().is_none()
                && !file.is_project_file()
        })
        .map(|file| file.language)
        .collect();
    let mut compilers = BTreeMap::new();
    if languages.contains(&Language::Java) {
        let version = pins.version_for(FixtureCompiler::Javac(
            inputs.release.or(inputs.source).map(JavaVersion),
        ));
        compilers.insert("javac".to_owned(), version.to_owned());
    }
    if languages.iter().any(|language| language.is_kotlin()) {
        let language: Option<KotlinVersion> = inputs
            .language_version
            .as_deref()
            .map(str::parse)
            .transpose()?;
        let api: Option<KotlinVersion> =
            inputs.api_version.as_deref().map(str::parse).transpose()?;
        let version = pins.version_for(FixtureCompiler::kotlinc(
            inputs.kotlin_compiler.as_deref(),
            language,
            api,
        ));
        compilers.insert("kotlinc".to_owned(), version.to_owned());
    }
    Ok(compilers)
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_fixtures::inferred_types::{
        SemanticShape, SemanticType, TypeNullability, TypePosition, TypeRecord, TypeRole,
        TypeSourceRange,
    };

    #[test]
    fn compact_migration_preserves_compiler_observations_and_rejects_stale_input() {
        let directory = tempfile::tempdir().unwrap();
        let fixture = directory.path().join("Types.java");
        let record = directory.path().join("Types.java.types.json");
        let source = b"class Types { int n = 1; }\n";
        fs::write(&fixture, source).unwrap();
        let pins = crate::jdk::pins(&super::super::workspace_root().unwrap()).unwrap();
        let compilers = compiler_versions(&fixture, source, &pins).unwrap();
        let mut snapshot = TypeSnapshot::new(
            compilers,
            fixture_type_hash(source),
            vec![TypeRecord {
                range: TypeSourceRange {
                    file: "Types.java".into(),
                    start: TypePosition {
                        line: 1,
                        column: 23,
                    },
                    end: TypePosition {
                        line: 1,
                        column: 24,
                    },
                },
                role: TypeRole::Expression,
                ty: SemanticType::new(
                    SemanticShape::Primitive { name: "int".into() },
                    TypeNullability::NotNull,
                ),
            }],
        );
        let original = snapshot.clone();
        snapshot.schema = 1;
        let legacy = serde_json::to_vec_pretty(&snapshot).unwrap();
        fs::write(&record, &legacy).unwrap();
        run(std::slice::from_ref(&fixture), &pins, true, None).unwrap();
        assert_eq!(fs::read(&record).unwrap(), legacy);
        run(std::slice::from_ref(&fixture), &pins, false, None).unwrap();
        let compact = fs::read(&record).unwrap();
        assert!(compact.len() < legacy.len());
        assert_eq!(TypeSnapshot::from_compact_json(&compact).unwrap(), original);

        fs::write(&fixture, b"class Types { int n = 2; }\n").unwrap();
        let error = run(std::slice::from_ref(&fixture), &pins, false, None).unwrap_err();
        assert!(format!("{error:#}").contains("stale"));
        assert_eq!(fs::read(&record).unwrap(), compact);
    }
}
