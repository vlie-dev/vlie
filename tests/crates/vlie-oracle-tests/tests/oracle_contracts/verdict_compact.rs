// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::collections::BTreeMap;
    use std::fs;
    use std::path::Path;

    use clap::Parser;
    use vlie_core::{JavaVersion, KotlinVersion};
    use vlie_fixtures::inferred_types::{
        KnownTypeDifference, SemanticShape, SemanticType, TYPE_SIDECAR_SUFFIX, TypeDifference,
        TypeNullability, TypePosition, TypeRecord, TypeRole, TypeSnapshot, TypeSourceRange,
        fixture_type_hash,
    };
    use vlie_fixtures::{FixtureCompiler, ReferencePins};
    use vlie_oracle::oracle::workspace_root;
    use vlie_oracle::verdict::{VerdictArgs, run};

    #[derive(Parser)]
    struct VerdictCli {
        #[command(flatten)]
        args: VerdictArgs,
    }

    fn run_compact(args: &[&str]) -> anyhow::Result<()> {
        let cli = VerdictCli::try_parse_from(
            ["verdict", "--compact-types"]
                .into_iter()
                .chain(args.iter().copied()),
        )
        .unwrap();
        run(&cli.args)
    }

    fn pins() -> ReferencePins {
        vlie_oracle::jdk::pins(&workspace_root().unwrap()).unwrap()
    }

    fn int_type() -> SemanticType {
        SemanticType::new(
            SemanticShape::Primitive { name: "int".into() },
            TypeNullability::NotNull,
        )
    }

    fn string_type() -> SemanticType {
        SemanticType::new(
            SemanticShape::Nominal {
                name: "java.lang.String".into(),
                outer: None,
                arguments: vec![],
            },
            TypeNullability::NotNull,
        )
    }

    fn sample_record(file: &str) -> TypeRecord {
        TypeRecord {
            range: TypeSourceRange {
                file: file.into(),
                start: TypePosition { line: 1, column: 1 },
                end: TypePosition { line: 1, column: 2 },
            },
            role: TypeRole::Expression,
            ty: int_type(),
        }
    }

    fn write_legacy_snapshot(
        fixture: &Path,
        source: &[u8],
        compilers: BTreeMap<String, String>,
        records: Vec<TypeRecord>,
    ) -> (std::path::PathBuf, TypeSnapshot) {
        fs::write(fixture, source).unwrap();
        let snapshot = TypeSnapshot::new(compilers, fixture_type_hash(source), records);
        let mut legacy = snapshot.clone();
        legacy.schema = 1;
        let sidecar = fixture.with_file_name(format!(
            "{}{TYPE_SIDECAR_SUFFIX}",
            fixture.file_name().unwrap().to_str().unwrap()
        ));
        fs::write(&sidecar, serde_json::to_vec_pretty(&legacy).unwrap()).unwrap();
        (sidecar, snapshot)
    }

    #[test]
    fn compact_types_rejects_empty_directory() {
        let dir = tempfile::tempdir().unwrap();
        let err = run_compact(&[dir.path().to_str().unwrap()]).unwrap_err();
        assert!(
            format!("{err:#}").contains("no compiler type snapshots"),
            "{err:#}"
        );
    }

    #[test]
    fn compact_types_walks_directory_handles_direct_sidecar_and_is_idempotent() {
        let pins = pins();
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("nested");
        fs::create_dir(&sub).unwrap();
        let fixture = sub.join("DirWalk.java");
        let source = b"class DirWalk { int x = 1; }\n";
        let compilers = BTreeMap::from([(
            "javac".to_string(),
            pins.version_for(FixtureCompiler::Javac(None)).to_string(),
        )]);
        let (sidecar, expected) = write_legacy_snapshot(
            &fixture,
            source,
            compilers,
            vec![sample_record("DirWalk.java")],
        );
        let legacy_bytes = fs::read(&sidecar).unwrap();

        // Dry run over directory leaves bytes untouched.
        run_compact(&["--dry-run", dir.path().to_str().unwrap()]).unwrap();
        assert_eq!(fs::read(&sidecar).unwrap(), legacy_bytes);

        // Real run over directory converts to compact format.
        run_compact(&[dir.path().to_str().unwrap()]).unwrap();
        let compact_bytes = fs::read(&sidecar).unwrap();
        assert_ne!(compact_bytes, legacy_bytes);
        assert_eq!(
            TypeSnapshot::from_compact_json(&compact_bytes).unwrap(),
            expected
        );

        // Direct sidecar path re-run is idempotent.
        run_compact(&[sidecar.to_str().unwrap()]).unwrap();
        assert_eq!(fs::read(&sidecar).unwrap(), compact_bytes);
    }

    #[test]
    fn compact_types_resolves_utf16_after_edit_multi_file_and_kotlin_compilers() {
        let pins = pins();
        let dir = tempfile::tempdir().unwrap();

        // UTF-16LE Java fixture with release header and after-edit section.
        let utf16_fixture = dir.path().join("Wide.java");
        let text = "//! release: 17\nclass Wide {}\n// ===== after edit\n// ===== file: Ignored.kt =====\nclass Ignored\n";
        let mut raw = vec![0xFFu8, 0xFEu8];
        for u in text.encode_utf16() {
            raw.extend_from_slice(&u.to_le_bytes());
        }
        let compilers = BTreeMap::from([(
            "javac".to_string(),
            pins.version_for(FixtureCompiler::Javac(Some(JavaVersion(17))))
                .to_string(),
        )]);
        let (sidecar, expected) = write_legacy_snapshot(&utf16_fixture, &raw, compilers, vec![]);
        run_compact(&[utf16_fixture.to_str().unwrap()]).unwrap();
        assert_eq!(
            TypeSnapshot::from_compact_json(&fs::read(&sidecar).unwrap()).unwrap(),
            expected
        );

        // Mixed fixture with archive/sourcepath/project helpers excluded from compiler map.
        let mixed = dir.path().join("Mixed.kt");
        let mixed_raw = b"//! language-version: 2.1\n//! api-version: 2.0\n\
            // ===== file: classpath/dep/Helper.java =====\nclass Helper {}\n\
            // ===== file: sourcepath/Sp.java =====\nclass Sp {}\n\
            // ===== file: lombok.config =====\nconfig.stopBubbling = true\n\
            // ===== file: App.kt =====\nclass App\n";
        let kotlinc_version = pins
            .version_for(FixtureCompiler::kotlinc(
                None,
                Some(KotlinVersion::V2_1),
                Some(KotlinVersion::V2_0),
            ))
            .to_string();
        let compilers = BTreeMap::from([("kotlinc".to_string(), kotlinc_version)]);
        let (sidecar, expected) = write_legacy_snapshot(&mixed, mixed_raw, compilers, vec![]);
        run_compact(&[mixed.to_str().unwrap()]).unwrap();
        assert_eq!(
            TypeSnapshot::from_compact_json(&fs::read(&sidecar).unwrap()).unwrap(),
            expected
        );
    }

    #[test]
    fn compact_types_applies_valid_type_notes_and_rejects_invalid_manifests() {
        let pins = pins();
        let dir = tempfile::tempdir().unwrap();
        let fixture = dir.path().join("Noted.java");
        let source = b"class Noted { int x = 1; }\n";
        let compilers = BTreeMap::from([(
            "javac".to_string(),
            pins.version_for(FixtureCompiler::Javac(None)).to_string(),
        )]);
        let rec = sample_record("Noted.java");
        let (sidecar, snapshot) =
            write_legacy_snapshot(&fixture, source, compilers, vec![rec.clone()]);
        let hash = snapshot.source_hash;

        let write_manifest = |name: &str, entries: serde_json::Value| {
            let path = dir.path().join(name);
            fs::write(&path, serde_json::to_vec(&entries).unwrap()).unwrap();
            path
        };

        let valid_diff = KnownTypeDifference {
            issue: 4068,
            reason: "documented difference".into(),
            difference: TypeDifference {
                range: rec.range.clone(),
                role: rec.role,
                compiler: vec![int_type()],
                vlie: vec![string_type()],
            },
        };

        // Valid manifest updates known_differences.
        let good_manifest = write_manifest(
            "good.json",
            serde_json::json!({
                fixture.to_str().unwrap(): {
                    "source_hash": hash,
                    "differences": [valid_diff],
                }
            }),
        );
        run_compact(&[
            "--type-notes",
            good_manifest.to_str().unwrap(),
            fixture.to_str().unwrap(),
        ])
        .unwrap();
        let loaded = TypeSnapshot::from_compact_json(&fs::read(&sidecar).unwrap()).unwrap();
        assert_eq!(loaded.known_differences.len(), 1);
        assert_eq!(loaded.known_differences[0].issue, 4068);

        // Unselected fixture in manifest fails.
        let unselected = write_manifest(
            "unselected.json",
            serde_json::json!({
                dir.path().join("Other.java").to_str().unwrap(): {
                    "source_hash": hash,
                    "differences": [],
                }
            }),
        );
        let err = run_compact(&[
            "--type-notes",
            unselected.to_str().unwrap(),
            fixture.to_str().unwrap(),
        ])
        .unwrap_err();
        assert!(format!("{err:#}").contains("unselected fixture"), "{err:#}");

        // Stale source_hash in manifest fails.
        let stale = write_manifest(
            "stale.json",
            serde_json::json!({
                fixture.to_str().unwrap(): {
                    "source_hash": "wrong-hash",
                    "differences": [],
                }
            }),
        );
        let err = run_compact(&[
            "--type-notes",
            stale.to_str().unwrap(),
            fixture.to_str().unwrap(),
        ])
        .unwrap_err();
        assert!(format!("{err:#}").contains("manifest is stale"), "{err:#}");

        // Invalid difference entries: issue=0, blank reason, duplicate site, wrong compiler type, compiler==vlie.
        let bad_cases: Vec<(&str, Vec<KnownTypeDifference>)> = vec![
            (
                "issue_zero.json",
                vec![KnownTypeDifference {
                    issue: 0,
                    reason: "missing issue".into(),
                    difference: valid_diff.difference.clone(),
                }],
            ),
            (
                "blank_reason.json",
                vec![KnownTypeDifference {
                    issue: 12,
                    reason: "   ".into(),
                    difference: valid_diff.difference.clone(),
                }],
            ),
            (
                "duplicate_site.json",
                vec![valid_diff.clone(), valid_diff.clone()],
            ),
            (
                "wrong_compiler.json",
                vec![KnownTypeDifference {
                    issue: 12,
                    reason: "mismatch".into(),
                    difference: TypeDifference {
                        compiler: vec![string_type()],
                        vlie: vec![int_type()],
                        ..valid_diff.difference.clone()
                    },
                }],
            ),
            (
                "equal_sides.json",
                vec![KnownTypeDifference {
                    issue: 12,
                    reason: "same".into(),
                    difference: TypeDifference {
                        compiler: vec![int_type()],
                        vlie: vec![int_type()],
                        ..valid_diff.difference
                    },
                }],
            ),
        ];
        for (name, diffs) in bad_cases {
            let manifest = write_manifest(
                name,
                serde_json::json!({
                    fixture.to_str().unwrap(): {
                        "source_hash": hash,
                        "differences": diffs,
                    }
                }),
            );
            let err = run_compact(&[
                "--type-notes",
                manifest.to_str().unwrap(),
                fixture.to_str().unwrap(),
            ])
            .unwrap_err();
            assert!(
                format!("{err:#}").contains("invalid exact type difference"),
                "{name}: {err:#}"
            );
        }
    }
}
