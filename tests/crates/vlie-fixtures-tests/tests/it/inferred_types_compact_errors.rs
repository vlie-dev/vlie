// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public API unit tests for compact JSON validation and error paths
//! (`inferred_types/compact.rs`).

use std::collections::BTreeMap;

use serde_json::json;
use vlie_fixtures::inferred_types::*;

fn snapshot_with_type(text: &str) -> Result<TypeSnapshot, String> {
    let source = json!({
        "schema": 2,
        "compilers": {"javac": "27.0.1.1"},
        "source_hash": "hash",
        "files": ["A.java"],
        "records": [["2:3-10", "e", text]],
    });
    TypeSnapshot::from_compact_json(&serde_json::to_vec(&source).unwrap())
}

fn nominal(name: &str) -> SemanticType {
    SemanticType::new(
        SemanticShape::Nominal {
            name: name.into(),
            arguments: Vec::new(),
            outer: None,
        },
        TypeNullability::Unknown,
    )
}

fn valid_range(file: &str, line: u32, start_col: u32, end_col: u32) -> TypeSourceRange {
    TypeSourceRange {
        file: file.into(),
        start: TypePosition {
            line,
            column: start_col,
        },
        end: TypePosition {
            line,
            column: end_col,
        },
    }
}

#[test]
fn compact_parser_rejects_malformed_type_tokens_escapes_and_noncanonical_forms() {
    for invalid in [
        "",
        "T<>",
        "T<*int>",
        "T<A",
        "f(;T)",
        "f(;;)",
        "s(;A;B",
        ":int!",
        ":void!",
        ":bottom!",
        ":error!",
        ":unknownprim",
        ":",
        "'",
        "T~",
        "T??",
        "`unclosed",
        "``",
        "`bad\\escape`",
        "`trailing\\",
        "T{T",
        "x(,T)",
        "x(A,B",
        "c(A)",
        "i(B,A)",
        "i(A,A)",
        "T<*>?garbage",
        &format!(":int{}", "[]".repeat(513)),
        &format!("{}A{}", "Box<".repeat(514), ">".repeat(514)),
    ] {
        assert!(
            snapshot_with_type(invalid).is_err(),
            "accepted invalid type token: {invalid:?}"
        );
    }
}

#[test]
fn compact_serializer_rejects_invalid_semantic_types_and_snapshot_invariants() {
    let base_range = valid_range("A.java", 1, 1, 5);
    let make_snapshot = |ty: SemanticType| TypeSnapshot {
        schema: 2,
        compilers: BTreeMap::from([("javac".into(), "25".into())]),
        source_hash: "h".into(),
        records: vec![TypeRecord {
            range: base_range.clone(),
            role: TypeRole::Expression,
            ty,
        }],
        capture_notes: BTreeMap::new(),
        known_differences: Vec::new(),
    };

    // Empty nominal name.
    assert!(make_snapshot(nominal("")).to_compact_json().is_err());

    // Invalid primitive name.
    assert!(
        make_snapshot(SemanticType::new(
            SemanticShape::Primitive {
                name: "uint128".into()
            },
            TypeNullability::NotNull,
        ))
        .to_compact_json()
        .is_err()
    );

    // Empty type parameter name.
    assert!(
        make_snapshot(SemanticType::new(
            SemanticShape::TypeParameter { name: "".into() },
            TypeNullability::Unknown,
        ))
        .to_compact_json()
        .is_err()
    );

    // Invalid projections: Star with a type, and non-Star without a type.
    for bad_arg in [
        SemanticArgument {
            variance: TypeVariance::Star,
            ty: Some(nominal("A")),
        },
        SemanticArgument {
            variance: TypeVariance::Invariant,
            ty: None,
        },
        SemanticArgument {
            variance: TypeVariance::Out,
            ty: None,
        },
        SemanticArgument {
            variance: TypeVariance::In,
            ty: None,
        },
    ] {
        let bad = SemanticType::new(
            SemanticShape::Nominal {
                name: "Box".into(),
                arguments: vec![bad_arg],
                outer: None,
            },
            TypeNullability::Unknown,
        );
        assert!(make_snapshot(bad).to_compact_json().is_err());
    }

    // Wrong schema version on serialize.
    let mut wrong_schema = make_snapshot(nominal("A"));
    wrong_schema.schema = 1;
    assert!(
        wrong_schema
            .to_compact_json()
            .unwrap_err()
            .contains("schema 1 is stale")
    );

    // Invalid record range (empty file name, zero line, reversed).
    for bad_range in [
        valid_range("", 1, 1, 2),
        valid_range("A.java", 0, 1, 2),
        valid_range("A.java", 1, 5, 5),
        valid_range("A.java", 1, 5, 3),
    ] {
        let mut s = make_snapshot(nominal("A"));
        s.records[0].range = bad_range;
        assert!(s.to_compact_json().is_err());
    }

    // Duplicate or unsorted records.
    let mut dup = make_snapshot(nominal("A"));
    dup.records.push(dup.records[0].clone());
    assert!(
        dup.to_compact_json()
            .unwrap_err()
            .contains("duplicate or out of order")
    );
}

#[test]
fn compact_parser_rejects_malformed_envelope_files_rows_ranges_and_known_differences() {
    let valid_base = json!({
        "schema": 2,
        "compilers": {"javac": "27.0.1.1"},
        "source_hash": "hash",
        "files": ["A.java"],
        "records": [["2:3-10", "e", "java.lang.String"]],
        "known_differences": [
            ["2:3-10", "e", ["java.lang.String"], ["java.lang.Object"], 99, "reason"]
        ]
    });
    assert!(TypeSnapshot::from_compact_json(&serde_json::to_vec(&valid_base).unwrap()).is_ok());

    let cases: Vec<(&str, serde_json::Value)> = vec![
        (
            "unknown top-level field",
            json!({
                "schema": 2,
                "compilers": {},
                "source_hash": "h",
                "files": [],
                "records": [],
                "extra": true
            }),
        ),
        (
            "stale schema",
            json!({
                "schema": 1,
                "compilers": {},
                "source_hash": "h",
                "files": [],
                "records": []
            }),
        ),
        (
            "empty filename in dictionary",
            json!({
                "schema": 2,
                "compilers": {},
                "source_hash": "h",
                "files": [""],
                "records": []
            }),
        ),
        (
            "unsorted files dictionary",
            json!({
                "schema": 2,
                "compilers": {},
                "source_hash": "h",
                "files": ["B.java", "A.java"],
                "records": [
                    [0, "1:1-2", "e", "A"],
                    [1, "1:1-2", "e", "A"]
                ]
            }),
        ),
        (
            "unused file in dictionary",
            json!({
                "schema": 2,
                "compilers": {},
                "source_hash": "h",
                "files": ["A.java", "B.java"],
                "records": [[0, "1:1-2", "e", "A"]]
            }),
        ),
        (
            "record with no logical file",
            json!({
                "schema": 2,
                "compilers": {},
                "source_hash": "h",
                "files": [],
                "records": [["1:1-2", "e", "A"]]
            }),
        ),
        (
            "multi-file row missing file index",
            json!({
                "schema": 2,
                "compilers": {},
                "source_hash": "h",
                "files": ["A.java", "B.java"],
                "records": [[]]
            }),
        ),
        (
            "multi-file row non-integer file index",
            json!({
                "schema": 2,
                "compilers": {},
                "source_hash": "h",
                "files": ["A.java", "B.java"],
                "records": [["0", "1:1-2", "e", "A"]]
            }),
        ),
        (
            "multi-file row out-of-bounds file index",
            json!({
                "schema": 2,
                "compilers": {},
                "source_hash": "h",
                "files": ["A.java", "B.java"],
                "records": [[2, "1:1-2", "e", "A"]]
            }),
        ),
        (
            "record row missing role",
            json!({
                "schema": 2,
                "compilers": {},
                "source_hash": "h",
                "files": ["A.java"],
                "records": [["1:1-2"]]
            }),
        ),
        (
            "record row extra element",
            json!({
                "schema": 2,
                "compilers": {},
                "source_hash": "h",
                "files": ["A.java"],
                "records": [["1:1-2", "e", "A", "extra"]]
            }),
        ),
        (
            "record row non-string type",
            json!({
                "schema": 2,
                "compilers": {},
                "source_hash": "h",
                "files": ["A.java"],
                "records": [["1:1-2", "e", 123]]
            }),
        ),
        (
            "invalid role code",
            json!({
                "schema": 2,
                "compilers": {},
                "source_hash": "h",
                "files": ["A.java"],
                "records": [["1:1-2", "bad", "A"]]
            }),
        ),
        (
            "noncanonical same-line range",
            json!({
                "schema": 2,
                "compilers": {},
                "source_hash": "h",
                "files": ["A.java"],
                "records": [["2:3-2:10", "e", "A"]]
            }),
        ),
        (
            "range missing hyphen",
            json!({
                "schema": 2,
                "compilers": {},
                "source_hash": "h",
                "files": ["A.java"],
                "records": [["2:3", "e", "A"]]
            }),
        ),
        (
            "range missing colon",
            json!({
                "schema": 2,
                "compilers": {},
                "source_hash": "h",
                "files": ["A.java"],
                "records": [["2-10", "e", "A"]]
            }),
        ),
        (
            "range zero column",
            json!({
                "schema": 2,
                "compilers": {},
                "source_hash": "h",
                "files": ["A.java"],
                "records": [["2:0-10", "e", "A"]]
            }),
        ),
        (
            "range reversed columns",
            json!({
                "schema": 2,
                "compilers": {},
                "source_hash": "h",
                "files": ["A.java"],
                "records": [["2:10-3", "e", "A"]]
            }),
        ),
        (
            "known difference wrong length",
            json!({
                "schema": 2,
                "compilers": {},
                "source_hash": "h",
                "files": ["A.java"],
                "records": [],
                "known_differences": [["1:1-2", "e", ["A"], ["B"], 1]]
            }),
        ),
        (
            "known difference non-array types",
            json!({
                "schema": 2,
                "compilers": {},
                "source_hash": "h",
                "files": ["A.java"],
                "records": [],
                "known_differences": [["1:1-2", "e", "A", ["B"], 1, "r"]]
            }),
        ),
        (
            "known difference invalid issue number",
            json!({
                "schema": 2,
                "compilers": {},
                "source_hash": "h",
                "files": ["A.java"],
                "records": [],
                "known_differences": [["1:1-2", "e", ["A"], ["B"], "not-num", "r"]]
            }),
        ),
        (
            "known difference zero issue",
            json!({
                "schema": 2,
                "compilers": {},
                "source_hash": "h",
                "files": ["A.java"],
                "records": [],
                "known_differences": [["1:1-2", "e", ["A"], ["B"], 0, "r"]]
            }),
        ),
        (
            "known difference blank reason",
            json!({
                "schema": 2,
                "compilers": {},
                "source_hash": "h",
                "files": ["A.java"],
                "records": [],
                "known_differences": [["1:1-2", "e", ["A"], ["B"], 1, "   "]]
            }),
        ),
        (
            "known difference identical compiler and vlie sets",
            json!({
                "schema": 2,
                "compilers": {},
                "source_hash": "h",
                "files": ["A.java"],
                "records": [],
                "known_differences": [["1:1-2", "e", ["A"], ["A"], 1, "r"]]
            }),
        ),
        (
            "known difference unsorted compiler set",
            json!({
                "schema": 2,
                "compilers": {},
                "source_hash": "h",
                "files": ["A.java"],
                "records": [],
                "known_differences": [["1:1-2", "e", ["B", "A"], ["C"], 1, "r"]]
            }),
        ),
        (
            "duplicate known difference at same site and role",
            json!({
                "schema": 2,
                "compilers": {},
                "source_hash": "h",
                "files": ["A.java"],
                "records": [],
                "known_differences": [
                    ["1:1-2", "e", ["A"], ["B"], 1, "r1"],
                    ["1:1-2", "e", ["A"], ["C"], 2, "r2"]
                ]
            }),
        ),
    ];

    for (label, value) in cases {
        let bytes = serde_json::to_vec(&value).unwrap();
        assert!(
            TypeSnapshot::from_compact_json(&bytes).is_err(),
            "accepted invalid compact snapshot ({label}): {value}"
        );
    }
}

#[test]
fn legacy_json_rejects_non_schema_one_and_invalid_data() {
    let mut bad_schema = TypeSnapshot::new(BTreeMap::new(), "h".into(), vec![]);
    bad_schema.schema = 3;
    assert!(
        TypeSnapshot::from_legacy_json(&serde_json::to_vec(&bad_schema).unwrap())
            .unwrap_err()
            .contains("expected legacy type record schema 1")
    );

    // Schema 1 with an invalid record range fails validation.
    let invalid_legacy = TypeSnapshot {
        schema: 1,
        compilers: BTreeMap::new(),
        source_hash: "h".into(),
        records: vec![TypeRecord {
            range: valid_range("A.java", 1, 5, 2),
            role: TypeRole::Expression,
            ty: nominal("A"),
        }],
        capture_notes: BTreeMap::new(),
        known_differences: Vec::new(),
    };
    assert!(TypeSnapshot::from_legacy_json(&serde_json::to_vec(&invalid_legacy).unwrap()).is_err());
}
