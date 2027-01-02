// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::fs;
use std::process::Command;

use serde_json::{Value, json};
use vlie_core::Language;
use vlie_fixtures::inferred_types::{
    SemanticShape, TYPE_SIDECAR_SUFFIX, TypeNullability, TypeRecord, TypeRole, TypeSnapshot,
    fixture_type_hash,
};
use vlie_fixtures::{FixtureCompiler, ReferencePins};
use vlie_gold::GoldWriter;
use vlie_gold::layer::{sidecar, workspace_root};
use vlie_gold::type_records::{check_fixture, corpus};

fn collect_records(writer: &GoldWriter) -> Vec<TypeRecord> {
    let db = writer.test_db().db();
    let mut records = Vec::new();
    for (index, file) in writer.files().iter().enumerate() {
        let name = file.name.clone().unwrap_or_else(|| {
            writer
                .logical_path(index)
                .trim_start_matches("src/")
                .to_string()
        });
        let sf = writer.source_file(index);
        let mut of_file =
            vlie_inference_bodies::type_records::collect_file(db, sf, name, &file.content);
        records.append(&mut of_file);
    }
    records
}

#[test]
fn type_records_missing_stale_and_legacy_sidecars_include_renewal_command() {
    let temp = tempfile::tempdir().expect("temporary fixture directory");
    let fixture = temp.path().join("Types.java");
    let source = "//! types: recorded\nclass Types {}\n";
    let writer = GoldWriter::new(source, "Types.java", Language::Java);
    let pins = ReferencePins::load(workspace_root()).expect("reference pins");
    let compilers = BTreeMap::from([(
        "javac".into(),
        pins.version_for(FixtureCompiler::Javac(None)).to_string(),
    )]);

    // Missing snapshot reports renewal command.
    let missing = check_fixture(&fixture, source.as_bytes(), &writer);
    assert_eq!(missing.len(), 1);
    assert!(
        missing[0].contains("cargo xtask verdict") && missing[0].contains("Types.java"),
        "{missing:?}"
    );

    // Stale source hash reports source hash + renewal command.
    let stale_snapshot = TypeSnapshot::new(compilers.clone(), "stale".into(), Vec::new());
    let path = sidecar(&fixture, TYPE_SIDECAR_SUFFIX);
    fs::write(&path, stale_snapshot.to_compact_json().unwrap()).unwrap();
    let stale = check_fixture(&fixture, source.as_bytes(), &writer);
    assert_eq!(stale.len(), 1);
    assert!(
        stale[0].contains("source hash") && stale[0].contains("cargo xtask verdict"),
        "{stale:?}"
    );

    // Legacy schema=1 snapshot requires migration / renewal.
    let mut legacy = TypeSnapshot::new(compilers, fixture_type_hash(source.as_bytes()), Vec::new());
    legacy.schema = 1;
    fs::write(&path, serde_json::to_vec(&legacy).unwrap()).unwrap();
    let invalid = check_fixture(&fixture, source.as_bytes(), &writer);
    assert_eq!(invalid.len(), 1);
    assert!(
        invalid[0].contains("compiler type record") && invalid[0].contains("cargo xtask verdict"),
        "{invalid:?}"
    );
}

#[test]
fn type_records_fail_on_a_type_only_difference() {
    let temp = tempfile::tempdir().expect("temporary fixture directory");
    let fixture = temp.path().join("Types.java");
    let source = "//! types: recorded\nclass Types { int one() { return /* literal */ 1; } }\n";
    let writer = GoldWriter::new(source, "Types.java", Language::Java);
    let pins = ReferencePins::load(workspace_root()).expect("reference pins");
    let actual = collect_records(&writer);
    let literal = actual
        .iter()
        .find(|record| {
            record.role == TypeRole::Expression
                && matches!(&record.ty.shape, SemanticShape::Primitive { name } if name == "int")
        })
        .cloned()
        .expect("inferred int literal");
    assert_eq!(literal.range.end.column - literal.range.start.column, 1);
    assert_eq!(
        literal.range.start.column as usize,
        source.lines().nth(1).unwrap().find('1').unwrap() + 1
    );
    let mut compiler: Vec<TypeRecord> = actual
        .into_iter()
        .map(|mut rec| {
            if rec.range.file == "src/Types.java" {
                rec.range.file = "Types.java".into();
            }
            rec
        })
        .collect();
    let altered = compiler
        .iter_mut()
        .find(|record| {
            record.range.start == literal.range.start
                && record.range.end == literal.range.end
                && record.role == literal.role
        })
        .expect("matching position");
    altered.ty.shape = SemanticShape::Primitive {
        name: "long".into(),
    };
    let compilers = BTreeMap::from([(
        "javac".into(),
        pins.version_for(FixtureCompiler::Javac(None)).to_string(),
    )]);
    let snapshot = TypeSnapshot::new(compilers, fixture_type_hash(source.as_bytes()), compiler);
    fs::write(
        sidecar(&fixture, TYPE_SIDECAR_SUFFIX),
        snapshot.to_compact_json().unwrap(),
    )
    .unwrap();
    let problems = check_fixture(&fixture, source.as_bytes(), &writer);
    assert_eq!(problems.len(), 1);
    assert!(
        problems[0].contains("Types.java:2")
            && problems[0].contains("long")
            && problems[0].contains("int"),
        "{problems:?}"
    );
}

#[test]
fn type_records_marker_and_verdict_require_snapshot() {
    let temp = tempfile::tempdir().expect("temporary fixture directory");
    let kt_fixture = temp.path().join("Types.kt");
    let kt_source = "//! types: recorded\nfun one() = 1\n";
    let kt_writer = GoldWriter::new(kt_source, "Types.kt", Language::Kotlin);
    let problems = check_fixture(&kt_fixture, kt_source.as_bytes(), &kt_writer);
    assert_eq!(problems.len(), 1);
    assert!(problems[0].contains("cargo xtask verdict"));

    let java_fixture = temp.path().join("Types.java");
    let verdict_source = "//! verdict: javac 27.0.1.1 accept h=test\nclass Types {}\n";
    let verdict_writer = GoldWriter::new(verdict_source, "Types.java", Language::Java);
    assert!(
        check_fixture(&java_fixture, verdict_source.as_bytes(), &verdict_writer)[0]
            .contains("cargo xtask verdict")
    );
}

#[test]
fn type_records_java_null_is_nullable_bottom() {
    let source = "class Types { Object value() { return null; } }\n";
    let writer = GoldWriter::new(source, "Types.java", Language::Java);
    assert!(collect_records(&writer).iter().any(|record| {
        record.role == TypeRole::Expression
            && matches!(record.ty.shape, SemanticShape::Bottom)
            && record.ty.nullability == TypeNullability::Nullable
    }));
}

#[test]
fn type_records_kotlin_raw_fir_string_concatenation() {
    let source =
        "fun folded(n: Int) = \"a\" + \"${n}\" + \"c\"\nfun mixed(n: String) = \"a\" + n + \"c\"\n";
    let writer = GoldWriter::new(source, "Types.kt", Language::Kotlin);
    let records = collect_records(&writer);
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
    let source = "fun folded() = - +1\nfun positive() = +2\nfun floating() = -1.0\nfun variable(x: Int) = -x\n";
    let writer = GoldWriter::new(source, "Types.kt", Language::Kotlin);
    let records = collect_records(&writer);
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
                .any(|record| record.role == TypeRole::Expression && text_at(record) == expression),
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
            records
                .iter()
                .any(|record| record.role == TypeRole::Signature && text_at(record) == signature),
            "missing signature {signature}"
        );
    }
    assert!(!records.iter().any(
        |record| record.role == TypeRole::Signature && matches!(text_at(record), "- +1" | "+2")
    ));
}

#[test]
fn type_records_kotlin_constructor_delegation_has_unit_value() {
    let source = "open class Base\nclass Derived : Base()\nfun make() = Base()\n";
    let writer = GoldWriter::new(source, "Types.kt", Language::Kotlin);
    let records = collect_records(&writer);
    for (line, name) in [(2, "kotlin.Unit"), (3, "Base")] {
        assert!(
            records.iter().any(|record| {
                record.role == TypeRole::Expression
                    && record.range.start.line == line
                    && matches!(&record.ty.shape, SemanticShape::Nominal { name: actual, .. } if actual == name)
            }),
            "missing {name} expression on line {line}"
        );
    }
}

#[test]
fn type_records_kotlin_local_nominal_name() {
    let source = "fun f() {\n    class Local { class Nested }\n    val a = Local()\n    val b = Local.Nested()\n}\n";
    let writer = GoldWriter::new(source, "Types.kt", Language::Kotlin);
    let records = collect_records(&writer);
    for (line, name) in [(3, "<local>.Local"), (4, "<local>.Local.Nested")] {
        assert!(
            records.iter().any(|record| {
                record.role == TypeRole::Declaration
                    && record.range.start.line == line
                    && matches!(&record.ty.shape, SemanticShape::Nominal { name: actual, .. } if actual == name)
            }),
            "missing {name} declaration on line {line}"
        );
    }
}

#[test]
fn type_records_corpus_run_full_comparison_renews_gold_header_and_shifts_inference() {
    if let Ok(report_path) = std::env::var("VLIE_GOLD_TEST_CORPUS_REPORT") {
        let (count, errors, disagreements) =
            corpus::run_full_comparison(std::path::Path::new(&report_path));
        assert_eq!((count, errors, disagreements), (4, 0, 0));
        return;
    }

    let temp = tempfile::tempdir().unwrap();
    let pins = ReferencePins::load(workspace_root()).unwrap();
    let javac = pins.version_for(FixtureCompiler::Javac(None));
    let compilers = BTreeMap::from([("javac".into(), javac.to_string())]);
    let write_snapshot = |fixture: &std::path::Path, text: &str| {
        let snapshot = TypeSnapshot::new(
            compilers.clone(),
            fixture_type_hash(text.as_bytes()),
            Vec::new(),
        );
        fs::write(
            sidecar(fixture, TYPE_SIDECAR_SUFFIX),
            snapshot.to_compact_json().unwrap(),
        )
        .unwrap();
    };

    let old_head = format!("//! verdict: javac {javac} accept h=old\n");
    let new_head = format!("//! verdict: javac {javac} accept h=longer\n");
    let diagnostics = "\n## Diagnostics\n  (count: 1)\nJ00000 Sample 2:1..2:6  \"class\"\n";

    // 1. Verdict-only change renews `.gold` while preserving diagnostics.
    let types_fixture = temp.path().join("Types.java");
    let types_old = format!("{old_head}class Types {{}}\n");
    let types_new = format!("{new_head}class Types {{}}\n");
    let types_gold = sidecar(&types_fixture, ".gold");
    fs::write(&types_fixture, &types_new).unwrap();
    fs::write(&types_gold, format!("## Source\n{types_old}{diagnostics}")).unwrap();
    write_snapshot(&types_fixture, &types_new);

    // 2. Changed source body is rejected (`corpus.rs:53`) and leaves `.gold` untouched.
    let edited_fixture = temp.path().join("Edited.java");
    let edited_new = format!("{new_head}class Edited {{}}\n");
    let edited_gold = sidecar(&edited_fixture, ".gold");
    let edited_gold_before = format!("## Source\n{types_old}{diagnostics}");
    fs::write(&edited_fixture, &edited_new).unwrap();
    fs::write(&edited_gold, &edited_gold_before).unwrap();
    write_snapshot(&edited_fixture, &edited_new);

    // 3. Types-layer fixture with changed verdict byte length shifts inference ranges
    // (`corpus.rs:103`) while keeping `<no range>` rows verbatim.
    let types_dir = temp.path().join("layers/types/java");
    fs::create_dir_all(&types_dir).unwrap();
    let shift_fixture = types_dir.join("Shift.java");
    let shift_old = format!("{old_head}class Shift {{}}\n");
    let shift_new = format!("{new_head}class Shift {{}}\n");
    let shift_gold = sidecar(&shift_fixture, ".types.gold");
    let old_len = old_head.len();
    let delta = new_head.len() - old_len;
    let old_range = format!("{}..{}", old_len, old_len + 5);
    let new_range = format!("{}..{}", old_len + delta, old_len + delta + 5);
    let inference_old = format!(
        "\n## Inference: func\n  {old_range:<10}  \"class\"               Literal             Int\n  <no range>  <?>                   Missing             Error\n"
    );
    let inference_shifted = format!(
        "\n## Inference: func\n  {new_range:<10}  \"class\"               Literal             Int\n  <no range>  <?>                   Missing             Error\n"
    );
    fs::write(&shift_fixture, &shift_new).unwrap();
    fs::write(
        &shift_gold,
        format!("## Source\n{shift_old}{inference_old}"),
    )
    .unwrap();
    write_snapshot(&shift_fixture, &shift_new);

    // 4. Types-layer inference range overlapping the changed header is rejected
    // (`corpus.rs:103` overlap error branch) and leaves `.types.gold` untouched.
    let overlap_fixture = types_dir.join("Overlap.java");
    let overlap_old = format!("{old_head}class Overlap {{}}\n");
    let overlap_new = format!("{new_head}class Overlap {{}}\n");
    let overlap_gold = sidecar(&overlap_fixture, ".types.gold");
    let overlap_range = format!("{}..{}", old_len - 5, old_len - 3);
    let overlap_gold_before = format!(
        "## Source\n{overlap_old}\n## Inference: func\n  {overlap_range:<10}  \" 1\"                  Literal             Int\n"
    );
    fs::write(&overlap_fixture, &overlap_new).unwrap();
    fs::write(&overlap_gold, &overlap_gold_before).unwrap();
    write_snapshot(&overlap_fixture, &overlap_new);

    let manifest = temp.path().join("manifest.txt");
    fs::write(
        &manifest,
        format!(
            "{}\n{}\n{}\n{}\n",
            types_fixture.display(),
            edited_fixture.display(),
            shift_fixture.display(),
            overlap_fixture.display(),
        ),
    )
    .unwrap();
    let report = temp.path().join("report.json");

    let exe = std::env::current_exe().unwrap();
    let output = Command::new(exe)
        .args([
            "--exact",
            "type_records::type_records_corpus_run_full_comparison_renews_gold_header_and_shifts_inference",
        ])
        .env("VLIE_GOLD_TEST_CORPUS_REPORT", &report)
        .env("VLIE_TYPES_MANIFEST", &manifest)
        .env("VLIE_TYPES_UPDATE_GOLD_HEADER", "1")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        stdout.contains("1 passed"),
        "subprocess did not run exact test:\n{stdout}"
    );

    assert_eq!(
        fs::read_to_string(&types_gold).unwrap(),
        format!("## Source\n{types_new}{diagnostics}")
    );
    assert_eq!(
        fs::read_to_string(&edited_gold).unwrap(),
        edited_gold_before
    );
    assert_eq!(
        fs::read_to_string(&shift_gold).unwrap(),
        format!("## Source\n{shift_new}{inference_shifted}")
    );
    assert_eq!(
        fs::read_to_string(&overlap_gold).unwrap(),
        overlap_gold_before
    );

    let rows: BTreeMap<String, Value> = fs::read_to_string(&report)
        .unwrap()
        .lines()
        .map(|line| {
            let row: Value = serde_json::from_str(line).unwrap();
            let fixture = row["fixture"].as_str().unwrap();
            let name = std::path::Path::new(fixture)
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned();
            (name, row)
        })
        .collect();
    assert_eq!(rows.len(), 4);
    assert_eq!(rows["Types.java"]["gold_header_updated"], json!(true));
    assert_eq!(
        rows["Edited.java"]["gold_header_updated"],
        json!({"error": "gold Source body changed"})
    );
    assert_eq!(rows["Shift.java"]["gold_header_updated"], json!(true));
    assert_eq!(
        rows["Overlap.java"]["gold_header_updated"],
        json!({"error": "inference gold range overlaps the changed fixture header"})
    );
}
