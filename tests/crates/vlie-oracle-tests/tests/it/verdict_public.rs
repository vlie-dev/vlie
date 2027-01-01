// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use vlie_fixtures::inferred_types::{
    SemanticShape, SemanticType, TYPE_SIDECAR_SUFFIX, TypeNullability, TypePosition, TypeRecord,
    TypeRole, TypeSnapshot, TypeSourceRange, fixture_type_hash,
};
use vlie_fixtures::{FixtureCompiler, ReferencePins, Verdict};

fn workspace_root() -> PathBuf {
    let manifest = std::env::var_os("CARGO_MANIFEST_DIR")
        .map_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")), PathBuf::from);
    manifest.join("../../..").canonicalize().unwrap()
}

fn verdict_command() -> Command {
    let mut command = Command::new(vlie_test_support::workspace_bin(
        "vlie-oracle",
        "vlie-oracle",
    ));
    command.arg("verdict");
    command
}

fn java_launcher() -> PathBuf {
    std::env::var_os("JAVA_HOME")
        .map(|home| {
            Path::new(&home)
                .join("bin")
                .join(format!("java{}", std::env::consts::EXE_SUFFIX))
        })
        .filter(|java| java.is_file())
        .unwrap_or_else(|| PathBuf::from("java"))
}

fn pinned_java() -> Option<(PathBuf, String)> {
    let pins = ReferencePins::load(&workspace_root()).unwrap();
    let java = java_launcher();
    let version_output = Command::new(&java).arg("-version").output().ok();
    let version_text = version_output
        .as_ref()
        .map(|output| String::from_utf8_lossy(&output.stderr))
        .unwrap_or_default();
    let version = version_text
        .split_once("version \"")
        .and_then(|(_, rest)| rest.split('"').next())
        .unwrap_or_default();
    if !pins.javac.pins(version) {
        assert!(std::env::var_os("CI").is_none(), "CI requires pinned javac");
        return None;
    }
    Some((java, version.to_owned()))
}

#[test]
fn compact_migration_preserves_compiler_observations_and_rejects_stale_input() {
    let directory = tempfile::tempdir().unwrap();
    let fixture = directory.path().join("Types.java");
    let record = directory.path().join("Types.java.types.json");
    let source = b"class Types { int n = 1; }\n";
    fs::write(&fixture, source).unwrap();
    let pins = ReferencePins::load(&workspace_root()).unwrap();
    let compilers = BTreeMap::from([(
        "javac".to_owned(),
        pins.version_for(FixtureCompiler::Javac(None)).to_owned(),
    )]);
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
    let result = verdict_command()
        .args(["--compact-types", "--dry-run"])
        .arg(&fixture)
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    assert_eq!(fs::read(&record).unwrap(), legacy);
    let result = verdict_command()
        .arg("--compact-types")
        .arg(&fixture)
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    let compact = fs::read(&record).unwrap();
    assert!(compact.len() < legacy.len());
    assert_eq!(TypeSnapshot::from_compact_json(&compact).unwrap(), original);

    fs::write(&fixture, b"class Types { int n = 2; }\n").unwrap();
    let error = verdict_command()
        .arg("--compact-types")
        .arg(&fixture)
        .output()
        .unwrap();
    assert!(!error.status.success(), "{error:?}");
    assert!(
        String::from_utf8_lossy(&error.stderr).contains("stale"),
        "{error:?}"
    );
    assert_eq!(fs::read(&record).unwrap(), compact);
}

#[test]
fn rejected_kotlin_module_retains_java_and_kotlin_attribution() {
    let Some((java, version)) = pinned_java() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("Types.kt");
    fs::write(
        &input,
        "// ===== file: lib/Support.java =====\n\
         // MODULE: lib ->\n\
         package shared;\n\
         public class Support { public static int value() { return 1; } }\n\
         // ===== file: app/Rejected.kt =====\n\
         // MODULE: app -> lib\n\
         fun broken(): String = shared.Support.value()\n",
    )
    .unwrap();
    let result = verdict_command()
        .arg("--java")
        .arg(java)
        .arg(&input)
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");

    let source = fs::read_to_string(input).unwrap();
    let verdict = Verdict::parse(
        source
            .lines()
            .find_map(|line| line.strip_prefix("//! verdict: "))
            .unwrap(),
    )
    .unwrap();
    assert_eq!(verdict.compiler, "kotlinc");
    assert!(!verdict.accepts);
    assert!(verdict.diagnostics.iter().any(|diagnostic| {
        diagnostic.key == "RETURN_TYPE_MISMATCH"
            && source
                .lines()
                .nth(diagnostic.line - 1)
                .is_some_and(|line| line.contains("fun broken"))
    }));
    let sidecar = dir.path().join(format!("Types.kt{TYPE_SIDECAR_SUFFIX}"));
    let snapshot = TypeSnapshot::from_compact_json(&fs::read(sidecar).unwrap()).unwrap();
    assert!(snapshot.capture_notes.is_empty());
    assert_eq!(snapshot.compilers["javac"], version);
    assert_eq!(snapshot.compilers["kotlinc"], verdict.version);
    for file in ["lib/Support.java", "app/Rejected.kt"] {
        assert!(
            snapshot
                .records
                .iter()
                .any(|record| record.range.file == file)
        );
    }
}

#[test]
fn concurrent_verdicts_keep_separate_compiler_inputs() {
    let Some((java, _version)) = pinned_java() else {
        return;
    };
    let dirs = [tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap()];
    let inputs = dirs.each_ref().map(|dir| dir.path().join("Types.kt"));
    fs::write(&inputs[0], "fun answer() = 42\n").unwrap();
    fs::write(&inputs[1], "fun answer() = \"different\"\n").unwrap();
    std::thread::scope(|scope| {
        let workers = inputs.each_ref().map(|input| {
            let java = java.clone();
            scope.spawn(move || {
                let result = verdict_command()
                    .arg("--java")
                    .arg(java)
                    .arg(input)
                    .output()
                    .unwrap();
                assert!(result.status.success(), "{result:?}");
            })
        });
        for worker in workers {
            worker.join().unwrap();
        }
    });
    let snapshots = dirs.each_ref().map(|dir| {
        let sidecar = dir.path().join(format!("Types.kt{TYPE_SIDECAR_SUFFIX}"));
        TypeSnapshot::from_compact_json(&fs::read(sidecar).unwrap()).unwrap()
    });
    assert!(
        snapshots
            .iter()
            .all(|snapshot| !snapshot.records.is_empty())
    );
    assert_ne!(snapshots[0].source_hash, snapshots[1].source_hash);
    assert_ne!(snapshots[0].records, snapshots[1].records);
    for (input, snapshot) in inputs.iter().zip(&snapshots) {
        let source = fs::read_to_string(input).unwrap();
        let verdict = Verdict::parse(
            source
                .lines()
                .find_map(|line| line.strip_prefix("//! verdict: "))
                .unwrap(),
        )
        .unwrap();
        assert!(verdict.accepts);
        assert!(verdict.diagnostics.is_empty());
        assert!(snapshot.capture_notes.is_empty());
    }
}
