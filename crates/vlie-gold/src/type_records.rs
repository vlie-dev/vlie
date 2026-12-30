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
use vlie_common::inferred_types::{
    TYPE_SIDECAR_SUFFIX, TypeRecord, TypeSnapshot, fixture_type_hash,
};
use vlie_common::{FixtureCompiler, Language, ReferencePins};

/// The types inferred under the fixture's actual compilation configuration.
pub fn collect(writer: &GoldWriter) -> Vec<TypeRecord> {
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
        records.extend(vlie_infer::type_records::collect_file(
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
pub fn compiler_versions(writer: &GoldWriter, pins: &ReferencePins) -> BTreeMap<String, String> {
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
pub fn read_snapshot(
    fixture: &Path,
    whole: &[u8],
    compilers: &BTreeMap<String, String>,
) -> Result<TypeSnapshot, String> {
    let path = sidecar(fixture, TYPE_SIDECAR_SUFFIX);
    let renew = || format!("run `cargo xtask verdict {}`", trial_name(fixture));
    let json = std::fs::read_to_string(&path).map_err(|error| {
        format!(
            "compiler type record {} cannot be read: {error}; {}",
            path.display(),
            renew()
        )
    })?;
    let snapshot: TypeSnapshot = serde_json::from_str(&json).map_err(|error| {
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

/// Check a fixture carrying a compiler type record. The `types: recorded`
/// marker requires a sidecar even when it has been accidentally deleted.
pub fn check_fixture(fixture: &Path, whole: &[u8], writer: &GoldWriter) -> Vec<String> {
    if !writer.header().types_recorded && !sidecar(fixture, TYPE_SIDECAR_SUFFIX).exists() {
        return Vec::new();
    }
    static PINS: OnceLock<ReferencePins> = OnceLock::new();
    let pins = PINS
        .get_or_init(|| ReferencePins::load(workspace_root()).unwrap_or_else(|e| panic!("{e}")));
    let snapshot = match read_snapshot(fixture, whole, &compiler_versions(writer, pins)) {
        Ok(snapshot) => snapshot,
        Err(problem) => return vec![problem],
    };
    snapshot.disagreements(&collect(writer))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn type_records_missing_and_stale_include_renewal_command() {
        let temp = tempfile::tempdir().expect("temporary fixture directory");
        let fixture = temp.path().join("Types.java");
        let compilers = BTreeMap::from([("javac".into(), "27.0.1.1".into())]);
        let source = b"class Types {}";
        let missing = read_snapshot(&fixture, source, &compilers).expect_err("missing snapshot");
        assert!(missing.contains("cargo xtask verdict") && missing.contains("Types.java"));
        let snapshot = TypeSnapshot::new(compilers.clone(), "stale".into(), Vec::new());
        let path = sidecar(&fixture, TYPE_SIDECAR_SUFFIX);
        std::fs::write(
            &path,
            serde_json::to_string(&snapshot).expect("serialize snapshot"),
        )
        .expect("write snapshot");
        let stale = read_snapshot(&fixture, source, &compilers).expect_err("source changed");
        assert!(stale.contains("source hash") && stale.contains("cargo xtask verdict"));
    }

    #[test]
    fn type_records_fail_on_a_type_only_difference() {
        use vlie_common::inferred_types::{SemanticShape, TypeRole};
        let temp = tempfile::tempdir().expect("temporary fixture directory");
        let fixture = temp.path().join("Types.java");
        let source = "//! types: recorded\nclass Types { int one() { return /* literal */ 1; } }\n";
        let writer = GoldWriter::new(source, "Types.java", Language::Java);
        let pins = ReferencePins::load(workspace_root()).expect("reference pins");
        let actual = collect(&writer);
        let literal = actual.iter().find(|record| record.role == TypeRole::Expression
            && matches!(&record.ty.shape, SemanticShape::Primitive { name } if name == "int"))
            .expect("inferred int literal");
        assert_eq!(literal.range.end.column - literal.range.start.column, 1);
        assert_eq!(
            literal.range.start.column as usize,
            source.lines().nth(1).unwrap().find('1').unwrap() + 1
        );
        let mut compiler = actual.clone();
        let altered = compiler
            .iter_mut()
            .find(|record| record.range == literal.range && record.role == literal.role)
            .expect("matching position");
        altered.ty.shape = SemanticShape::Primitive {
            name: "long".into(),
        };
        let snapshot = TypeSnapshot::new(
            compiler_versions(&writer, &pins),
            fixture_type_hash(source.as_bytes()),
            compiler,
        );
        std::fs::write(
            sidecar(&fixture, TYPE_SIDECAR_SUFFIX),
            serde_json::to_string(&snapshot).expect("serialize snapshot"),
        )
        .expect("write snapshot");
        let problems = check_fixture(&fixture, source.as_bytes(), &writer);
        assert_eq!(problems.len(), 1);
        assert!(
            problems[0].contains("Types.java:2")
                && problems[0].contains("long")
                && problems[0].contains("int")
        );
    }

    #[test]
    fn type_records_marker_requires_snapshot() {
        let temp = tempfile::tempdir().expect("temporary fixture directory");
        let fixture = temp.path().join("Types.kt");
        let source = "//! types: recorded\nfun one() = 1\n";
        let writer = GoldWriter::new(source, "Types.kt", Language::Kotlin);
        let problems = check_fixture(&fixture, source.as_bytes(), &writer);
        assert_eq!(problems.len(), 1);
        assert!(problems[0].contains("cargo xtask verdict"));
    }
}
