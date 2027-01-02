// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Additional boundary tests for `inferred_types.rs` and
//! `inferred_types/compact.rs`.

use std::collections::BTreeMap;

use serde_json::json;
use vlie_fixtures::inferred_types::*;

fn u16le(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

fn nom(name: &str) -> SemanticType {
    SemanticType::new(
        SemanticShape::Nominal {
            name: name.into(),
            arguments: Vec::new(),
            outer: None,
        },
        TypeNullability::NotNull,
    )
}

#[test]
fn decode_type_json_crosses_96_depth_stack_threshold_cleanly() {
    for depth in [1usize, 95, 96, 97, 98, 200] {
        let payload = "[".repeat(depth) + &"]".repeat(depth);
        let decoded: serde_json::Value = decode_type_json(payload.as_bytes())
            .unwrap_or_else(|e| panic!("depth {depth} failed: {e}"));
        let mut cursor = &decoded;
        for _ in 0..depth {
            cursor = cursor
                .as_array()
                .expect("array")
                .first()
                .unwrap_or(&serde_json::Value::Null);
        }
        assert_eq!(cursor, &serde_json::Value::Null, "depth {depth}");
    }
}

#[test]
fn compiler_type_row_serde_round_trips_with_and_without_explicit_positions() {
    let raw_min = json!({
        "path": "/src/A.java",
        "start": 10,
        "end": 15,
        "role": "expression",
        "type": {
            "kind": "primitive",
            "name": "boolean",
            "nullability": "not_null"
        }
    });
    let row: CompilerTypeRow = decode_type_json(&serde_json::to_vec(&raw_min).unwrap()).unwrap();
    assert_eq!(row.path, "/src/A.java");
    assert_eq!((row.start, row.end), (10, 15));
    assert_eq!(row.start_position, None);
    assert_eq!(row.end_position, None);
    assert_eq!(row.role, TypeRole::Expression);

    let full = CompilerTypeRow {
        path: "/src/B.kt".into(),
        start: 0,
        end: 4,
        start_position: Some(TypePosition { line: 1, column: 1 }),
        end_position: Some(TypePosition { line: 1, column: 5 }),
        role: TypeRole::Signature,
        ty: nom("kotlin.String"),
    };
    let round_trip: CompilerTypeRow =
        decode_type_json(&serde_json::to_vec(&full).unwrap()).unwrap();
    assert_eq!(round_trip, full);
}

#[test]
fn type_difference_ordering_and_snapshot_json_skip_empty_capture_notes() {
    let diff = |file: &str, line: u32, role: TypeRole, comp: &str| TypeDifference {
        range: TypeSourceRange {
            file: file.into(),
            start: TypePosition { line, column: 1 },
            end: TypePosition { line, column: 2 },
        },
        role,
        compiler: vec![nom(comp)],
        vlie: vec![],
    };
    let mut diffs = [
        diff("B.java", 1, TypeRole::Expression, "X"),
        diff("A.java", 2, TypeRole::Expression, "X"),
        diff("A.java", 1, TypeRole::Expected, "X"),
        diff("A.java", 1, TypeRole::Expression, "B"),
        diff("A.java", 1, TypeRole::Expression, "A"),
    ];
    diffs.sort();
    assert_eq!(diffs[0].range.file, "A.java");
    assert_eq!(diffs[0].range.start.line, 1);
    assert_eq!(diffs[0].role, TypeRole::Expression);
    assert_eq!(diffs[0].compiler, vec![nom("A")]);
    assert_eq!(diffs[4].range.file, "B.java");

    // `TypeSnapshot` standard JSON skips empty `capture_notes` and keeps non-empty.
    let mut snap = TypeSnapshot::new(BTreeMap::new(), "h".into(), vec![]);
    let without_notes = serde_json::to_string(&snap).unwrap();
    assert!(!without_notes.contains("capture_notes"));
    snap.capture_notes
        .insert("kotlinc".into(), vec!["note".into()]);
    let with_notes = serde_json::to_string(&snap).unwrap();
    assert!(with_notes.contains("capture_notes"));
    let decoded: TypeSnapshot = decode_type_json(with_notes.as_bytes()).unwrap();
    assert_eq!(decoded, snap);
}

#[test]
fn fixture_type_hash_tracks_utf16_header_count_changes() {
    let base = [
        &[0xFF, 0xFE][..],
        &u16le("//! verdict: javac 27 accept h=00\nclass A {}\n"),
    ]
    .concat();
    let renewed = [
        &[0xFF, 0xFE][..],
        &u16le("//! verdict: javac 27 accept h=ff\nclass A {}\n"),
    ]
    .concat();
    let shifted = [
        &[0xFF, 0xFE][..],
        &u16le("//! expect: none\n//! verdict: javac 27 accept h=00\nclass A {}\n"),
    ]
    .concat();
    assert_eq!(fixture_type_hash(&base), fixture_type_hash(&renewed));
    assert_ne!(fixture_type_hash(&base), fixture_type_hash(&shifted));
}

#[test]
fn compact_parser_reports_one_based_row_indices_and_rejects_bad_numeric_positions() {
    let bad_obs_2 = json!({
        "schema": 2,
        "compilers": {},
        "source_hash": "h",
        "files": ["A.java"],
        "records": [
            ["1:1-2", "e", "A"],
            ["1:1-bad", "e", "A"]
        ]
    });
    let err =
        TypeSnapshot::from_compact_json(&serde_json::to_vec(&bad_obs_2).unwrap()).unwrap_err();
    assert!(err.starts_with("observation 2:"), "{err}");

    let bad_line = json!({
        "schema": 2,
        "compilers": {},
        "source_hash": "h",
        "files": ["A.java"],
        "records": [["x:1-2", "e", "A"]]
    });
    assert!(
        TypeSnapshot::from_compact_json(&serde_json::to_vec(&bad_line).unwrap())
            .unwrap_err()
            .contains("invalid line number")
    );

    let bad_col = json!({
        "schema": 2,
        "compilers": {},
        "source_hash": "h",
        "files": ["A.java"],
        "records": [["1:y-2", "e", "A"]]
    });
    assert!(
        TypeSnapshot::from_compact_json(&serde_json::to_vec(&bad_col).unwrap())
            .unwrap_err()
            .contains("invalid column number")
    );

    let bad_known_1 = json!({
        "schema": 2,
        "compilers": {},
        "source_hash": "h",
        "files": ["A.java"],
        "records": [],
        "known_differences": [["1:1-2", "e", ["A"], ["B"], 1, 42]]
    });
    let err =
        TypeSnapshot::from_compact_json(&serde_json::to_vec(&bad_known_1).unwrap()).unwrap_err();
    assert!(err.starts_with("known difference 1:"), "{err}");

    // Multi-line range where start column exceeds end column is valid because end line > start line.
    let multiline = json!({
        "schema": 2,
        "compilers": {},
        "source_hash": "h",
        "files": ["A.java"],
        "records": [["1:10-2:1", "e", "A"]]
    });
    let parsed = TypeSnapshot::from_compact_json(&serde_json::to_vec(&multiline).unwrap()).unwrap();
    assert_eq!(
        parsed.records[0].range.start,
        TypePosition {
            line: 1,
            column: 10
        }
    );
    assert_eq!(
        parsed.records[0].range.end,
        TypePosition { line: 2, column: 1 }
    );
}

#[test]
fn legacy_json_rejects_malformed_json_duplicate_records_and_invalid_known_differences() {
    assert!(TypeSnapshot::from_legacy_json(b"not json").is_err());

    let range = TypeSourceRange {
        file: "A.java".into(),
        start: TypePosition { line: 1, column: 1 },
        end: TypePosition { line: 1, column: 2 },
    };
    let rec = TypeRecord {
        range: range.clone(),
        role: TypeRole::Expression,
        ty: nom("A"),
    };

    let dup_records = TypeSnapshot {
        schema: 1,
        compilers: BTreeMap::new(),
        source_hash: "h".into(),
        records: vec![rec.clone(), rec],
        capture_notes: BTreeMap::new(),
        known_differences: Vec::new(),
    };
    assert!(
        TypeSnapshot::from_legacy_json(&serde_json::to_vec(&dup_records).unwrap())
            .unwrap_err()
            .contains("duplicate or out of order")
    );

    let bad_known = TypeSnapshot {
        schema: 1,
        compilers: BTreeMap::new(),
        source_hash: "h".into(),
        records: Vec::new(),
        capture_notes: BTreeMap::new(),
        known_differences: vec![KnownTypeDifference {
            difference: TypeDifference {
                range,
                role: TypeRole::Expression,
                compiler: vec![nom("A")],
                vlie: vec![nom("B")],
            },
            reason: "".into(),
            issue: 10,
        }],
    };
    assert!(TypeSnapshot::from_legacy_json(&serde_json::to_vec(&bad_known).unwrap()).is_err());
}
