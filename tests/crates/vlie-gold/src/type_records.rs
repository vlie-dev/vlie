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
            snapshot.to_compact_json().expect("serialize snapshot"),
        )
        .expect("write snapshot");
        let stale = read_snapshot(&fixture, source, &compilers).expect_err("source changed");
        assert!(stale.contains("source hash") && stale.contains("cargo xtask verdict"));
    }

    #[test]
    fn type_records_legacy_sidecar_requires_migration() {
        let temp = tempfile::tempdir().expect("temporary fixture directory");
        let fixture = temp.path().join("Types.java");
        let compilers = BTreeMap::from([("javac".into(), "27.0.1.1".into())]);
        let source = b"class Types {}";
        let mut legacy =
            TypeSnapshot::new(compilers.clone(), fixture_type_hash(source), Vec::new());
        legacy.schema = 1;
        std::fs::write(
            sidecar(&fixture, TYPE_SIDECAR_SUFFIX),
            serde_json::to_vec(&legacy).expect("serialize legacy snapshot"),
        )
        .expect("write legacy snapshot");
        let invalid = read_snapshot(&fixture, source, &compilers).expect_err("legacy snapshot");
        assert!(
            invalid.contains("compiler type record") && invalid.contains("cargo xtask verdict")
        );
    }

    #[test]
    fn type_records_fail_on_a_type_only_difference() {
        use vlie_fixtures::inferred_types::{SemanticShape, TypeRole};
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
            snapshot.to_compact_json().expect("serialize snapshot"),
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

    #[test]
    fn type_records_required_without_marker() {
        let temp = tempfile::tempdir().expect("temporary fixture directory");
        let fixture = temp.path().join("Types.java");
        let source = "class Types {}\n";
        let writer = GoldWriter::new(source, "Types.java", Language::Java);
        assert!(
            check_required_fixture(&fixture, source.as_bytes(), &writer)[0]
                .contains("cargo xtask verdict")
        );
        let source = "//! verdict: javac 27.0.1.1 accept h=test\nclass Types {}\n";
        let writer = GoldWriter::new(source, "Types.java", Language::Java);
        assert!(
            check_fixture(&fixture, source.as_bytes(), &writer)[0].contains("cargo xtask verdict")
        );
    }

    #[test]
    fn type_records_java_null_is_nullable_bottom() {
        use vlie_fixtures::inferred_types::{SemanticShape, TypeNullability, TypeRole};
        let source = "class Types { Object value() { return null; } }\n";
        let writer = GoldWriter::new(source, "Types.java", Language::Java);
        assert!(collect(&writer).iter().any(|record| {
            record.role == TypeRole::Expression
                && matches!(record.ty.shape, SemanticShape::Bottom)
                && record.ty.nullability == TypeNullability::Nullable
        }));
    }

    #[test]
    fn type_records_kotlin_raw_fir_string_concatenation() {
        use vlie_fixtures::inferred_types::TypeRole;
        let source = "fun folded(n: Int) = \"a\" + \"${n}\" + \"c\"\nfun mixed(n: String) = \"a\" + n + \"c\"\n";
        let writer = GoldWriter::new(source, "Types.kt", Language::Kotlin);
        let records = collect(&writer);
        let texts = source.lines().collect::<Vec<_>>();
        let text_at = |record: &TypeRecord| {
            let range = &record.range;
            &texts[range.start.line as usize - 1]
                [(range.start.column as usize - 1)..(range.end.column as usize - 1)]
        };
        assert!(
            records
                .iter()
                .any(|record| record.role == TypeRole::Expression
                    && text_at(record) == "\"a\" + \"${n}\" + \"c\"")
        );
        assert!(
            records
                .iter()
                .any(|record| record.role == TypeRole::Expression && text_at(record) == "\"${n}\"")
        );
        assert!(
            !records
                .iter()
                .any(|record| text_at(record) == "\"a\" + \"${n}\"")
        );
        assert!(
            !records
                .iter()
                .any(|record| record.role == TypeRole::Signature
                    && text_at(record) == "\"a\" + \"${n}\" + \"c\"")
        );
        assert!(
            records
                .iter()
                .any(|record| record.role == TypeRole::Signature && text_at(record) == "\"a\" + n")
        );
    }

    #[test]
    fn type_records_kotlin_raw_fir_signed_integer() {
        use vlie_fixtures::inferred_types::TypeRole;
        let source = "fun folded() = - +1\nfun positive() = +2\nfun floating() = -1.0\nfun variable(x: Int) = -x\n";
        let writer = GoldWriter::new(source, "Types.kt", Language::Kotlin);
        let records = collect(&writer);
        let texts = source.lines().collect::<Vec<_>>();
        let text_at = |record: &TypeRecord| {
            let range = &record.range;
            &texts[range.start.line as usize - 1]
                [(range.start.column as usize - 1)..(range.end.column as usize - 1)]
        };
        for expression in ["- +1", "+2", "1.0", "-1.0", "x", "-x"] {
            assert!(
                records
                    .iter()
                    .any(|record| record.role == TypeRole::Expression
                        && text_at(record) == expression),
                "missing expression {expression}"
            );
        }
        for expression in ["+1", "1", "2"] {
            assert!(
                !records.iter().any(|record| text_at(record) == expression),
                "unexpected folded operand {expression}"
            );
        }
        for signature in ["-1.0", "-x"] {
            assert!(
                records.iter().any(
                    |record| record.role == TypeRole::Signature && text_at(record) == signature
                ),
                "missing signature {signature}"
            );
        }
        assert!(
            !records
                .iter()
                .any(|record| record.role == TypeRole::Signature
                    && matches!(text_at(record), "- +1" | "+2"))
        );
    }

    #[test]
    fn type_records_kotlin_constructor_delegation_has_unit_value() {
        use vlie_fixtures::inferred_types::{SemanticShape, TypeRole};
        let source = "open class Base\nclass Derived : Base()\nfun make() = Base()\n";
        let writer = GoldWriter::new(source, "Types.kt", Language::Kotlin);
        let records = collect(&writer);
        for (line, name) in [(2, "kotlin.Unit"), (3, "Base")] {
            assert!(records.iter().any(|record| {
                record.role == TypeRole::Expression
                    && record.range.start.line == line
                    && matches!(&record.ty.shape, SemanticShape::Nominal { name: actual, .. } if actual == name)
            }), "missing {name} expression on line {line}");
        }
    }

    #[test]
    fn type_records_kotlin_local_nominal_name() {
        use vlie_fixtures::inferred_types::{SemanticShape, TypeRole};
        let source = "fun f() {\n    class Local { class Nested }\n    val a = Local()\n    val b = Local.Nested()\n}\n";
        let writer = GoldWriter::new(source, "Types.kt", Language::Kotlin);
        let records = collect(&writer);
        for (line, name) in [(3, "<local>.Local"), (4, "<local>.Local.Nested")] {
            assert!(records.iter().any(|record| {
                record.role == TypeRole::Declaration
                    && record.range.start.line == line
                    && matches!(&record.ty.shape, SemanticShape::Nominal { name: actual, .. } if actual == name)
            }), "missing {name} declaration on line {line}");
        }
    }
}
