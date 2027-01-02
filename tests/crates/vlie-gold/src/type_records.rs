// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Compare semantic observations with compiler sidecars without invoking a compiler.

use crate::{
    GoldWriter,
    layer::{sidecar, trial_name, workspace_root},
};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::OnceLock;
use vlie_core::Language;
use vlie_fixtures::inferred_types::{
    TYPE_SIDECAR_SUFFIX, TypeRecord, TypeSnapshot, fixture_type_hash,
};
use vlie_fixtures::{FixtureCompiler, ReferencePins};

/// Explicit corpus comparison report runner.
pub mod corpus;

/// The types inferred under the fixture's actual compilation configuration.
pub(crate) fn collect(writer: &GoldWriter) -> Vec<TypeRecord> {
    let db = writer.test_db().db();
    let mut records = Vec::new();
    for (index, file) in writer.files().iter().enumerate() {
        let source = writer.source_file(index);
        let name = file.name.clone().unwrap_or_else(|| {
            writer
                .logical_path(index)
                .trim_start_matches("src/")
                .to_string()
        });
        records.extend(vlie_inference_bodies::type_records::collect_file(
            db,
            source,
            name,
            &file.content,
        ));
    }
    records.sort();
    records.dedup();
    records
}

/// Versions selected by the fixture's actual compiler options.
pub(crate) fn compiler_versions(
    writer: &GoldWriter,
    pins: &ReferencePins,
) -> BTreeMap<String, String> {
    let mut compilers = BTreeMap::new();
    let header = writer.header();
    if writer
        .files()
        .iter()
        .any(|file| file.language == Language::Java)
    {
        let version = pins.version_for(FixtureCompiler::Javac(header.release.or(header.source)));
        compilers.insert("javac".to_string(), version.to_string());
    }
    if writer.files().iter().any(|file| file.language.is_kotlin()) {
        let compiler = FixtureCompiler::kotlinc(
            header.kotlin_compiler.as_deref(),
            header.language_version,
            header.api_version,
        );
        compilers.insert(
            "kotlinc".to_string(),
            pins.version_for(compiler).to_string(),
        );
    }
    compilers
}

/// Read and validate a required sidecar. Missing, malformed and stale
/// records all name the command that captures them again.
pub(crate) fn read_snapshot(
    fixture: &Path,
    whole: &[u8],
    compilers: &BTreeMap<String, String>,
) -> Result<TypeSnapshot, String> {
    let path = sidecar(fixture, TYPE_SIDECAR_SUFFIX);
    let renew = || format!("run `cargo xtask verdict {}`", trial_name(fixture));
    let json = std::fs::read(&path).map_err(|error| {
        format!(
            "compiler type record {} cannot be read: {error}; {}",
            path.display(),
            renew()
        )
    })?;
    let snapshot = TypeSnapshot::from_compact_json(&json).map_err(|error| {
        format!(
            "invalid compiler type record {}: {error}; {}",
            path.display(),
            renew()
        )
    })?;
    snapshot
        .validate(compilers, &fixture_type_hash(whole))
        .map_err(|stale| format!("{stale}; {}", renew()))?;
    Ok(snapshot)
}

/// Check a diagnostic fixture with a reference verdict or an explicit type
/// record. A required sidecar cannot turn optional by being deleted.
pub fn check_fixture(fixture: &Path, whole: &[u8], writer: &GoldWriter) -> Vec<String> {
    if writer.header().verdict.is_none()
        && !writer.header().types_recorded
        && !sidecar(fixture, TYPE_SIDECAR_SUFFIX).exists()
    {
        return Vec::new();
    }
    check_required_fixture(fixture, whole, writer)
}

/// Check the compiler observations required for every types-layer fixture.
pub(crate) fn check_required_fixture(
    fixture: &Path,
    whole: &[u8],
    writer: &GoldWriter,
) -> Vec<String> {
    let pins = reference_pins();
    let snapshot = match read_snapshot(fixture, whole, &compiler_versions(writer, pins)) {
        Ok(snapshot) => snapshot,
        Err(problem) => return vec![problem],
    };
    snapshot.disagreements(&collect(writer))
}

fn reference_pins() -> &'static ReferencePins {
    static PINS: OnceLock<ReferencePins> = OnceLock::new();
    PINS.get_or_init(|| ReferencePins::load(workspace_root()).unwrap_or_else(|e| panic!("{e}")))
}
