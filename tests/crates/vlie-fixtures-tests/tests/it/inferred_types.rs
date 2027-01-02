// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public API unit tests for `decode_type_json`, `fixture_type_hash`,
//! `CompilerTypeRow`, `compare_types`, `TypeDifference`, `TypeComparison`,
//! `KnownTypeDifference`, and `TypeSnapshot` (`inferred_types.rs`).

use std::collections::BTreeMap;

use vlie_fixtures::inferred_types::*;

fn nominal(name: &str, nullability: TypeNullability) -> SemanticType {
    SemanticType::new(
        SemanticShape::Nominal {
            name: name.into(),
            arguments: Vec::new(),
            outer: None,
        },
        nullability,
    )
}

fn record_at(file: &str, line: u32, col: u32, role: TypeRole, name: &str) -> TypeRecord {
    TypeRecord {
        range: TypeSourceRange {
            file: file.into(),
            start: TypePosition { line, column: col },
            end: TypePosition {
                line,
                column: col + 1,
            },
        },
        role,
        ty: nominal(name, TypeNullability::NotNull),
    }
}

fn record(name: &str, column: u32) -> TypeRecord {
    record_at("Example.kt", 2, column, TypeRole::Expression, name)
}

#[test]
fn inferred_type_constants_match_schema_and_wire_markers() {
    let snapshot = TypeSnapshot::new(BTreeMap::new(), "0".into(), Vec::new());
    assert_eq!(snapshot.schema, 2);
    assert_eq!(TYPE_SIDECAR_SUFFIX, ".types.json");
    assert_eq!(TYPE_ROW_PREFIX, "VLIE_TYPE\t");
}

#[test]
fn decode_type_json_decodes_shallow_deep_and_256_dim_arrays_and_rejects_excess_depth() {
    // Shallow path (depth <= 96).
    let simple: SemanticType =
        decode_type_json(br#"{"kind":"primitive","name":"int","nullability":"not_null"}"#).unwrap();
    assert!(matches!(&simple.shape, SemanticShape::Primitive { name } if name == "int"));

    // Deep path (> 96 nesting, spawning 16 MiB stack thread), 256-dimension array.
    let mut json = String::from(r#"{"kind":"primitive","name":"int","nullability":"not_null"}"#);
    for _ in 0..256 {
        json = format!(r#"{{"kind":"array","element":{json},"nullability":"unknown"}}"#);
    }
    let ty: SemanticType = decode_type_json(json.as_bytes()).expect("deep attributed array");
    let mut element = &ty;
    for _ in 0..256 {
        let SemanticShape::Array {
            element: array_element,
        } = &element.shape
        else {
            panic!("expected one array dimension");
        };
        element = array_element;
    }
    assert!(matches!(&element.shape, SemanticShape::Primitive { name } if name == "int"));

    // Exactly 512 nested arrays succeeds; 513 fails with depth guard error.
    let max_ok = "[".repeat(512) + &"]".repeat(512);
    assert!(decode_type_json::<serde_json::Value>(max_ok.as_bytes()).is_ok());

    let too_deep = "[".repeat(513) + &"]".repeat(513);
    let err = decode_type_json::<serde_json::Value>(too_deep.as_bytes()).unwrap_err();
    assert!(err.to_string().contains("512"), "{err}");

    // Brackets inside quoted strings (including escaped quotes and backslashes) do not count as depth.
    let quoted_brackets = format!(
        r#"{{"kind":"nominal","name":"{}\\\"\\\\","arguments":[],"nullability":"not_null"}}"#,
        "[".repeat(600)
    );
    let decoded: SemanticType = decode_type_json(quoted_brackets.as_bytes()).unwrap();
    assert!(matches!(decoded.shape, SemanticShape::Nominal { .. }));

    // Trailing non-whitespace garbage after a deep JSON value is rejected by `decoder.end()`.
    let deep_with_trailing = format!("{max_ok} trailing");
    assert!(decode_type_json::<serde_json::Value>(deep_with_trailing.as_bytes()).is_err());

    // Malformed JSON and extra closing brackets do not underflow depth.
    assert!(decode_type_json::<serde_json::Value>(b"]]]{").is_err());
}

#[test]
fn fixture_type_hash_tracks_header_line_count_and_compiler_inputs_but_not_verdict_value() {
    let source = b"//! verdict: javac 27.0.1.1 accept h=x\nclass A {}\n";
    let shifted = b"//! expect: none\n//! verdict: javac 27.0.1.1 accept h=x\nclass A {}\n";
    let renewed = b"//! verdict: javac 27.0.1.1 accept h=abcdef\nclass A {}\n";
    let input_changed = b"//! release: 17\nclass A {}\n";
    let body_changed = b"//! verdict: javac 27.0.1.1 accept h=x\nclass B {}\n";

    let base_hash = fixture_type_hash(source);
    assert_eq!(base_hash.len(), 16);
    assert!(
        base_hash
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    );
    assert_eq!(
        vlie_fixtures::fixture_source_hash(source),
        vlie_fixtures::fixture_source_hash(shifted)
    );
    assert_ne!(base_hash, fixture_type_hash(shifted));
    assert_eq!(base_hash, fixture_type_hash(renewed));
    assert_ne!(base_hash, fixture_type_hash(input_changed));
    assert_ne!(base_hash, fixture_type_hash(body_changed));
}

#[test]
fn compiler_type_row_into_record_at_converts_utf16_offsets_and_normalizes_type() {
    let source = "a𐀀b\r\nc\rd";
    let coordinates = TypeCoordinates::new(source);

    // Verify UTF-16 coordinates across supplementary characters, CRLF, and CR.
    let b = source.find('b').expect("b");
    assert_eq!(
        coordinates.byte_position(b),
        Some(TypePosition { line: 1, column: 4 })
    );
    assert_eq!(coordinates.utf16_position(3), coordinates.byte_position(b));
    let c = source.find('c').expect("c");
    assert_eq!(
        coordinates.byte_position(c),
        Some(TypePosition { line: 2, column: 1 })
    );
    assert_eq!(coordinates.utf16_position(6), coordinates.byte_position(c));
    let d = source.find('d').expect("d");
    assert_eq!(
        coordinates.byte_position(d),
        Some(TypePosition { line: 3, column: 1 })
    );
    assert_eq!(coordinates.utf16_position(8), coordinates.byte_position(d));

    // Unnormalized intersection is normalized during `into_record_at`.
    let row = CompilerTypeRow {
        path: "/tmp/Example.java".into(),
        start: 3,
        end: 4,
        start_position: None,
        end_position: None,
        role: TypeRole::Expression,
        ty: SemanticType::new(
            SemanticShape::Intersection {
                types: vec![
                    nominal("p.B", TypeNullability::NotNull),
                    nominal("p.A", TypeNullability::NotNull),
                    nominal("p.B", TypeNullability::NotNull),
                ],
            },
            TypeNullability::NotNull,
        ),
    };
    let rec = row
        .into_record_at("Example.java".into(), &coordinates)
        .unwrap();
    assert_eq!(rec.range.file, "Example.java");
    assert_eq!(rec.range.start, TypePosition { line: 1, column: 4 });
    assert_eq!(rec.range.end, TypePosition { line: 1, column: 5 });
    assert_eq!(rec.role, TypeRole::Expression);
    assert_eq!(
        rec.ty,
        SemanticType::new(
            SemanticShape::Intersection {
                types: vec![
                    nominal("p.A", TypeNullability::NotNull),
                    nominal("p.B", TypeNullability::NotNull),
                ],
            },
            TypeNullability::NotNull,
        )
    );
}

#[test]
fn compiler_type_row_uses_explicit_positions_and_rejects_invalid_ranges() {
    let coordinates = TypeCoordinates::new("abc");

    // Explicit `start_position` / `end_position` override offset lookup (e.g., non-UTF-8 files).
    let explicit = CompilerTypeRow {
        path: "/nonutf8.java".into(),
        start: 100,
        end: 105,
        start_position: Some(TypePosition { line: 4, column: 2 }),
        end_position: Some(TypePosition { line: 4, column: 7 }),
        role: TypeRole::Declaration,
        ty: nominal("java.lang.String", TypeNullability::Unknown),
    };
    let rec = explicit
        .into_record_at("NonUtf8.java".into(), &coordinates)
        .unwrap();
    assert_eq!(rec.range.start, TypePosition { line: 4, column: 2 });
    assert_eq!(rec.range.end, TypePosition { line: 4, column: 7 });

    // Empty or reversed UTF-16 offsets.
    for (start, end) in [(2, 2), (3, 1)] {
        let row = CompilerTypeRow {
            path: "A.java".into(),
            start,
            end,
            start_position: None,
            end_position: None,
            role: TypeRole::Expression,
            ty: nominal("A", TypeNullability::Unknown),
        };
        let err = row
            .into_record_at("A.java".into(), &coordinates)
            .unwrap_err();
        assert!(err.contains("empty or reversed"), "{err}");
    }

    // Out-of-bounds UTF-16 start or end offsets.
    let bad_start = CompilerTypeRow {
        path: "A.java".into(),
        start: 99,
        end: 100,
        start_position: None,
        end_position: None,
        role: TypeRole::Expression,
        ty: nominal("A", TypeNullability::Unknown),
    };
    assert!(
        bad_start
            .into_record_at("A.java".into(), &coordinates)
            .unwrap_err()
            .contains("invalid compiler type start")
    );

    let bad_end = CompilerTypeRow {
        path: "A.java".into(),
        start: 0,
        end: 99,
        start_position: None,
        end_position: None,
        role: TypeRole::Expression,
        ty: nominal("A", TypeNullability::Unknown),
    };
    assert!(
        bad_end
            .into_record_at("A.java".into(), &coordinates)
            .unwrap_err()
            .contains("invalid compiler type end")
    );

    // Explicit positions that are reversed, equal, or zero-based.
    for (sp, ep) in [
        (
            TypePosition { line: 2, column: 3 },
            TypePosition { line: 2, column: 3 },
        ),
        (
            TypePosition { line: 3, column: 1 },
            TypePosition { line: 2, column: 5 },
        ),
        (
            TypePosition { line: 0, column: 1 },
            TypePosition { line: 1, column: 2 },
        ),
        (
            TypePosition { line: 1, column: 0 },
            TypePosition { line: 1, column: 2 },
        ),
        (
            TypePosition { line: 1, column: 1 },
            TypePosition { line: 0, column: 2 },
        ),
        (
            TypePosition { line: 1, column: 1 },
            TypePosition { line: 1, column: 0 },
        ),
    ] {
        let row = CompilerTypeRow {
            path: "A.java".into(),
            start: 0,
            end: 1,
            start_position: Some(sp),
            end_position: Some(ep),
            role: TypeRole::Expression,
            ty: nominal("A", TypeNullability::Unknown),
        };
        assert!(
            row.into_record_at("A.java".into(), &coordinates)
                .unwrap_err()
                .contains("invalid compiler type range"),
            "{sp:?}..{ep:?}"
        );
    }
}

#[test]
fn compare_types_reports_equal_mismatched_missing_and_multi_observation_sites() {
    let compiler = [
        record("kotlin.Int", 1),
        record("kotlin.String", 3),
        record("kotlin.Int", 5),
        // Same site with different roles are compared independently.
        record_at("Example.kt", 2, 1, TypeRole::Expected, "kotlin.Any"),
    ];
    let vlie = [
        record("kotlin.Int", 1),
        record("kotlin.Boolean", 3),
        record("kotlin.Int", 7),
        record_at("Example.kt", 2, 1, TypeRole::Expected, "kotlin.Any"),
    ];
    let result = compare_types(&compiler, &vlie);
    assert_eq!(result.compared, 5);
    assert_eq!(result.equal, 2);
    assert_eq!(result.differences.len(), 3);

    let first = result.differences[0].to_string();
    assert!(
        first.contains("Example.kt:2:3-2:4")
            && first.contains("Expression")
            && first.contains("kotlin.String")
            && first.contains("kotlin.Boolean"),
        "{first}"
    );
    assert!(result.differences[1].vlie.is_empty());
    assert!(result.differences[2].compiler.is_empty());

    // Empty inputs compare zero sites with zero differences.
    assert_eq!(compare_types(&[], &[]), TypeComparison::default());

    // Duplicate identical observations collapse into a set; distinct observations at
    // the same site both appear sorted in the difference.
    let multi_compiler = [
        record("kotlin.String", 1),
        record("kotlin.Int", 1),
        record("kotlin.Int", 1),
    ];
    let multi_vlie = [record("kotlin.Int", 1)];
    let cmp = compare_types(&multi_compiler, &multi_vlie);
    assert_eq!(cmp.compared, 1);
    assert_eq!(cmp.equal, 0);
    assert_eq!(cmp.differences[0].compiler.len(), 2);
    assert_eq!(cmp.differences[0].vlie.len(), 1);
}

#[test]
fn semantic_type_normalization_deduplicates_intersections_and_preserves_variance() {
    let a = record("example.A", 1).ty;
    let b = record("example.B", 1).ty;
    let left = SemanticType::new(
        SemanticShape::Intersection {
            types: vec![a.clone(), b.clone(), a],
        },
        TypeNullability::NotNull,
    );
    let right = SemanticType::new(
        SemanticShape::Intersection {
            types: vec![b, record("example.A", 1).ty],
        },
        TypeNullability::NotNull,
    );
    assert_eq!(left.clone().normalize(), right.normalize());

    let projected = |variance| {
        SemanticType::new(
            SemanticShape::Nominal {
                name: "example.Box".into(),
                arguments: vec![SemanticArgument {
                    variance,
                    ty: Some(left.clone()),
                }],
                outer: None,
            },
            TypeNullability::NotNull,
        )
        .normalize()
    };
    assert_ne!(projected(TypeVariance::In), projected(TypeVariance::Out));
    assert_ne!(
        projected(TypeVariance::Out),
        projected(TypeVariance::Invariant)
    );
}

#[test]
fn type_snapshot_new_normalizes_sorts_deduplicates_and_validates_all_fields() {
    let compilers = BTreeMap::from([("kotlinc".into(), "2.5.0".into())]);
    let r2 = record("kotlin.String", 5);
    let r1 = record("kotlin.Int", 1);
    let snapshot = TypeSnapshot::new(
        compilers.clone(),
        "hash123".into(),
        vec![r2.clone(), r1.clone(), r1.clone()],
    );
    assert_eq!(snapshot.schema, 2);
    assert_eq!(snapshot.records, vec![r1, r2]);
    assert!(snapshot.capture_notes.is_empty());
    assert!(snapshot.known_differences.is_empty());

    assert!(snapshot.validate(&compilers, "hash123").is_ok());
    assert!(
        snapshot
            .validate(&compilers, "other")
            .unwrap_err()
            .contains("source hash")
    );
    assert!(
        snapshot
            .validate(&BTreeMap::new(), "hash123")
            .unwrap_err()
            .contains("compilers")
    );

    let mut wrong_schema = snapshot;
    wrong_schema.schema = 3;
    assert!(
        wrong_schema
            .validate(&compilers, "hash123")
            .unwrap_err()
            .contains("schema")
    );
}

#[test]
fn type_snapshot_disagreements_reports_untracked_resolved_duplicate_and_invalid_known() {
    let compilers = BTreeMap::from([("kotlinc".into(), "2.5.0".into())]);
    let compiler = vec![record("kotlin.Int", 2), record("kotlin.Long", 6)];
    let vlie = vec![record("kotlin.String", 2), record("kotlin.Double", 6)];
    let mut snapshot = TypeSnapshot::new(compilers, "hash".into(), compiler.clone());
    let diffs = compare_types(&compiler, &vlie).differences;
    assert_eq!(diffs.len(), 2);

    // Without known differences, both disagreements are reported.
    assert_eq!(snapshot.disagreements(&vlie).len(), 2);

    // Matching a known difference silences only that one.
    snapshot.known_differences.push(KnownTypeDifference {
        difference: diffs[0].clone(),
        reason: "inference defect".into(),
        issue: 3698,
    });
    let remaining = snapshot.disagreements(&vlie);
    assert_eq!(remaining.len(), 1);
    assert!(remaining[0].contains("kotlin.Long"), "{remaining:?}");

    // Matching both produces zero problems.
    snapshot.known_differences.push(KnownTypeDifference {
        difference: diffs[1].clone(),
        reason: "second defect".into(),
        issue: 3699,
    });
    assert!(snapshot.disagreements(&vlie).is_empty());

    // Resolving them reports "no longer exists" naming the tracking issue.
    let resolved = snapshot.disagreements(&compiler);
    assert_eq!(resolved.len(), 2);
    assert!(resolved[0].contains("#3698") && resolved[0].contains("no longer exists"));
    assert!(resolved[1].contains("#3699") && resolved[1].contains("no longer exists"));

    // Duplicate known difference, blank reason, and zero issue are each reported.
    snapshot.known_differences.push(KnownTypeDifference {
        difference: diffs[0].clone(),
        reason: "   ".into(),
        issue: 0,
    });
    let problems = snapshot.disagreements(&vlie);
    assert!(
        problems
            .iter()
            .any(|p| p.contains("needs a reason and issue")),
        "{problems:?}"
    );
    assert!(
        problems
            .iter()
            .any(|p| p.contains("duplicate known type difference")),
        "{problems:?}"
    );
}
