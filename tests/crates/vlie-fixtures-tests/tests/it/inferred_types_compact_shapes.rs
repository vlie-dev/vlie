// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Focused unit tests pinning the exact compact textual encoding of every
//! `SemanticShape`, nullability default, escaping rule, multi-file dictionary
//! index, and validation failure (`inferred_types/compact.rs`).

use std::collections::BTreeMap;

use serde_json::json;
use vlie_fixtures::inferred_types::*;

fn encode_single_type(ty: SemanticType) -> String {
    let snapshot = TypeSnapshot::new(
        BTreeMap::from([("javac".into(), "27.0.1.1".into())]),
        "h".into(),
        vec![TypeRecord {
            range: TypeSourceRange {
                file: "A.java".into(),
                start: TypePosition { line: 1, column: 1 },
                end: TypePosition { line: 1, column: 2 },
            },
            role: TypeRole::Expression,
            ty,
        }],
    );
    let bytes = snapshot.to_compact_json().expect("encode");
    let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    value["records"][0][2].as_str().unwrap().to_owned()
}

fn decode_single_type(text: &str) -> Result<SemanticType, String> {
    let value = json!({
        "schema": 2,
        "compilers": {"javac": "27.0.1.1"},
        "source_hash": "h",
        "files": ["A.java"],
        "records": [["1:1-2", "e", text]],
    });
    let mut snapshot = TypeSnapshot::from_compact_json(&serde_json::to_vec(&value).unwrap())?;
    Ok(snapshot.records.remove(0).ty)
}

fn nom(name: &str, nullability: TypeNullability) -> SemanticType {
    SemanticType::new(
        SemanticShape::Nominal {
            name: name.into(),
            arguments: Vec::new(),
            outer: None,
        },
        nullability,
    )
}

fn param(name: &str, nullability: TypeNullability) -> SemanticType {
    SemanticType::new(
        SemanticShape::TypeParameter { name: name.into() },
        nullability,
    )
}

#[test]
fn compact_default_nullabilities_omit_suffix_while_non_defaults_emit_exact_markers() {
    // Primitives, Void, Error, and Bottom default to `NotNull` (no `!` suffix).
    // Normalization pins Primitive, Void, and Error to `NotNull`; Bottom may be
    // `NotNull`, `Nullable` (Kotlin `Nothing?`), or `Unknown`.
    let cases = [
        (
            SemanticType::new(
                SemanticShape::Primitive { name: "int".into() },
                TypeNullability::NotNull,
            ),
            ":int",
        ),
        (
            SemanticType::new(SemanticShape::Void, TypeNullability::NotNull),
            ":void",
        ),
        (
            SemanticType::new(SemanticShape::Bottom, TypeNullability::NotNull),
            ":bottom",
        ),
        (
            SemanticType::new(SemanticShape::Bottom, TypeNullability::Nullable),
            ":bottom?",
        ),
        (
            SemanticType::new(SemanticShape::Bottom, TypeNullability::Unknown),
            ":bottom~",
        ),
        (
            SemanticType::new(SemanticShape::Error, TypeNullability::NotNull),
            ":error",
        ),
        // CaptureRef, Nominal, TypeParameter, Array, Function, Intersection, Union,
        // Flexible, Captured, Anonymous, Tuple all default to `Unknown` (no `~` suffix).
        (
            SemanticType::new(SemanticShape::CaptureRef, TypeNullability::Unknown),
            ":ref",
        ),
        (
            SemanticType::new(SemanticShape::CaptureRef, TypeNullability::NotNull),
            ":ref!",
        ),
        (
            SemanticType::new(SemanticShape::CaptureRef, TypeNullability::Nullable),
            ":ref?",
        ),
        (
            nom("java.lang.String", TypeNullability::Unknown),
            "java.lang.String",
        ),
        (
            nom("java.lang.String", TypeNullability::NotNull),
            "java.lang.String!",
        ),
        (
            nom("java.lang.String", TypeNullability::Nullable),
            "java.lang.String?",
        ),
        (param("T", TypeNullability::Unknown), "'T"),
        (param("T", TypeNullability::NotNull), "'T!"),
        (param("T", TypeNullability::Nullable), "'T?"),
    ];
    for (ty, expected) in cases {
        let actual = encode_single_type(ty.clone());
        assert_eq!(actual, expected, "encoding of {ty:?}");
        assert_eq!(
            decode_single_type(&actual).unwrap(),
            ty,
            "decoding {actual:?}"
        );
    }

    // Non-canonical nullabilities on Primitive, Void, and Error are rejected.
    for noncanonical in [":int?", ":int~", ":void?", ":void~", ":error?", ":error~"] {
        assert!(
            decode_single_type(noncanonical).is_err(),
            "accepted noncanonical {noncanonical:?}"
        );
    }
}

#[test]
fn compact_composite_shapes_emit_exact_prefixes_and_delimiters() {
    let a = nom("A", TypeNullability::NotNull);
    let b = nom("B", TypeNullability::NotNull);
    let c = nom("C", TypeNullability::Unknown);

    let cases = [
        (
            SemanticType::new(
                SemanticShape::Function {
                    receiver: None,
                    parameters: vec![],
                    result: Box::new(a.clone()),
                    suspend: false,
                },
                TypeNullability::NotNull,
            ),
            "f(;;A!)!",
        ),
        (
            SemanticType::new(
                SemanticShape::Function {
                    receiver: Some(Box::new(a.clone())),
                    parameters: vec![b.clone(), c.clone()],
                    result: Box::new(a.clone()),
                    suspend: true,
                },
                TypeNullability::Nullable,
            ),
            "s(A!;B!,C;A!)?",
        ),
        (
            SemanticType::new(
                SemanticShape::Intersection {
                    types: vec![a.clone(), b.clone()],
                },
                TypeNullability::NotNull,
            ),
            "i(A!,B!)!",
        ),
        (
            SemanticType::new(
                SemanticShape::Union {
                    types: vec![a.clone(), b.clone()],
                },
                TypeNullability::Unknown,
            ),
            "u(A!,B!)",
        ),
        (
            SemanticType::new(
                SemanticShape::Anonymous {
                    types: vec![a.clone(), b.clone()],
                },
                TypeNullability::NotNull,
            ),
            "a(A!,B!)!",
        ),
        (
            SemanticType::new(
                SemanticShape::Tuple {
                    types: vec![b.clone(), a.clone()],
                },
                TypeNullability::Unknown,
            ),
            "t(B!,A!)",
        ),
        (
            SemanticType::new(
                SemanticShape::Flexible {
                    lower: Box::new(a.clone()),
                    upper: Box::new(nom("A", TypeNullability::Nullable)),
                },
                TypeNullability::Unknown,
            ),
            "x(A!,A?)",
        ),
        (
            SemanticType::new(
                SemanticShape::Captured {
                    lower: None,
                    upper: Box::new(c),
                },
                TypeNullability::Unknown,
            ),
            "c(,C)",
        ),
        (
            SemanticType::new(
                SemanticShape::Captured {
                    lower: Some(Box::new(a.clone())),
                    upper: Box::new(b),
                },
                TypeNullability::NotNull,
            ),
            "c(A!,B!)!",
        ),
        (
            SemanticType::new(
                SemanticShape::Array {
                    element: Box::new(SemanticType::new(
                        SemanticShape::Array {
                            element: Box::new(a),
                        },
                        TypeNullability::Nullable,
                    )),
                },
                TypeNullability::NotNull,
            ),
            "A![]?[]!",
        ),
    ];

    for (ty, expected) in cases {
        let encoded = encode_single_type(ty.clone());
        assert_eq!(encoded, expected, "shape: {ty:?}");
        assert_eq!(
            decode_single_type(&encoded).unwrap(),
            ty,
            "decode: {encoded:?}"
        );
    }
}

#[test]
fn compact_backtick_escaping_handles_spaces_backticks_backslashes_and_unicode() {
    for (raw_name, expected_token) in [
        ("pkg.Simple$Inner_1", "pkg.Simple$Inner_1"),
        ("a b", "`a b`"),
        ("a`b", "`a\\`b`"),
        ("a\\b", "`a\\\\b`"),
        ("`\\`\\", "`\\`\\\\\\`\\\\`"),
        ("pkg.日本語", "`pkg.日本語`"),
        ("<anonymous>", "`<anonymous>`"),
    ] {
        let ty = nom(raw_name, TypeNullability::Unknown);
        let encoded = encode_single_type(ty.clone());
        assert_eq!(encoded, expected_token, "raw_name: {raw_name:?}");
        assert_eq!(
            decode_single_type(&encoded).unwrap(),
            ty,
            "round-trip: {raw_name:?}"
        );
    }

    // Escaping a plain identifier in backticks is noncanonical and rejected on decode.
    assert!(decode_single_type("`java.lang.String`").is_err());
}

#[test]
fn compact_outer_type_chain_round_trips_nested_member_classes() {
    let outermost = nom("p.A", TypeNullability::NotNull);
    let middle = SemanticType::new(
        SemanticShape::Nominal {
            name: "p.A.B".into(),
            arguments: vec![SemanticArgument {
                variance: TypeVariance::Out,
                ty: Some(param("X", TypeNullability::NotNull)),
            }],
            outer: Some(Box::new(outermost)),
        },
        TypeNullability::NotNull,
    );
    let innermost = SemanticType::new(
        SemanticShape::Nominal {
            name: "p.A.B.C".into(),
            arguments: vec![SemanticArgument {
                variance: TypeVariance::Star,
                ty: None,
            }],
            outer: Some(Box::new(middle)),
        },
        TypeNullability::Nullable,
    );
    let encoded = encode_single_type(innermost.clone());
    assert_eq!(encoded, "p.A.B.C<*>{p.A.B<+'X!>{p.A!}!}?");
    assert_eq!(decode_single_type(&encoded).unwrap(), innermost);
}

#[test]
fn compact_multi_file_dictionary_indexes_five_files_across_records_and_known_differences() {
    let files = ["A.java", "B.java", "C.kt", "D.kt", "E.java"];
    let records: Vec<TypeRecord> = files
        .iter()
        .enumerate()
        .map(|(i, file)| TypeRecord {
            range: TypeSourceRange {
                file: (*file).into(),
                start: TypePosition {
                    line: (i as u32) + 1,
                    column: 1,
                },
                end: TypePosition {
                    line: (i as u32) + 1,
                    column: 5,
                },
            },
            role: TypeRole::Expression,
            ty: nom(&format!("T{i}"), TypeNullability::NotNull),
        })
        .collect();
    let mut snapshot = TypeSnapshot::new(
        BTreeMap::from([
            ("javac".into(), "27.0.1.1".into()),
            ("kotlinc".into(), "2.5.0".into()),
        ]),
        "abcdef0123456789".into(),
        records,
    );
    snapshot.known_differences.push(KnownTypeDifference {
        difference: TypeDifference {
            range: TypeSourceRange {
                file: "D.kt".into(),
                start: TypePosition { line: 4, column: 1 },
                end: TypePosition { line: 4, column: 5 },
            },
            role: TypeRole::Expression,
            compiler: vec![nom("T3", TypeNullability::NotNull)],
            vlie: vec![
                nom("Alt1", TypeNullability::NotNull),
                nom("Alt2", TypeNullability::NotNull),
            ],
        },
        reason: "multi-type mismatch".into(),
        issue: 1234,
    });

    let bytes = snapshot.to_compact_json().unwrap();
    let text = std::str::from_utf8(&bytes).unwrap();
    assert!(text.contains(r#""files":["A.java","B.java","C.kt","D.kt","E.java"]"#));
    assert!(
        text.contains(r#"[3,"4:1-5","e",["T3!"],["Alt1!","Alt2!"],1234,"multi-type mismatch"]"#)
    );
    assert_eq!(TypeSnapshot::from_compact_json(&bytes).unwrap(), snapshot);
}

#[test]
fn compact_serializer_rejects_invalid_known_differences_and_unsorted_vlie_types() {
    let range = TypeSourceRange {
        file: "A.java".into(),
        start: TypePosition { line: 1, column: 1 },
        end: TypePosition { line: 1, column: 3 },
    };
    let make = |known: KnownTypeDifference| TypeSnapshot {
        schema: 2,
        compilers: BTreeMap::from([("javac".into(), "25".into())]),
        source_hash: "h".into(),
        records: Vec::new(),
        capture_notes: BTreeMap::new(),
        known_differences: vec![known],
    };

    // Unsorted `vlie` type set.
    let unsorted_vlie = make(KnownTypeDifference {
        difference: TypeDifference {
            range: range.clone(),
            role: TypeRole::Expression,
            compiler: vec![nom("A", TypeNullability::NotNull)],
            vlie: vec![
                nom("Z", TypeNullability::NotNull),
                nom("B", TypeNullability::NotNull),
            ],
        },
        reason: "r".into(),
        issue: 1,
    });
    assert!(unsorted_vlie.to_compact_json().is_err());

    // Invalid empty nominal type inside `known_differences.compiler`.
    let bad_compiler_type = make(KnownTypeDifference {
        difference: TypeDifference {
            range: range.clone(),
            role: TypeRole::Expression,
            compiler: vec![nom("", TypeNullability::NotNull)],
            vlie: vec![nom("B", TypeNullability::NotNull)],
        },
        reason: "r".into(),
        issue: 1,
    });
    assert!(bad_compiler_type.to_compact_json().is_err());

    // Invalid primitive inside `known_differences.vlie`.
    let bad_vlie_type = make(KnownTypeDifference {
        difference: TypeDifference {
            range,
            role: TypeRole::Expression,
            compiler: vec![nom("A", TypeNullability::NotNull)],
            vlie: vec![SemanticType::new(
                SemanticShape::Primitive { name: "bad".into() },
                TypeNullability::NotNull,
            )],
        },
        reason: "r".into(),
        issue: 1,
    });
    assert!(bad_vlie_type.to_compact_json().is_err());
}

#[test]
fn legacy_json_migrates_deep_256_dimension_array_snapshot() {
    let mut ty = SemanticType::new(
        SemanticShape::Primitive { name: "int".into() },
        TypeNullability::NotNull,
    );
    for _ in 0..256 {
        ty = SemanticType::new(
            SemanticShape::Array {
                element: Box::new(ty),
            },
            TypeNullability::Unknown,
        );
    }
    let legacy = TypeSnapshot {
        schema: 1,
        compilers: BTreeMap::from([("javac".into(), "27.0.1.1".into())]),
        source_hash: "deephash".into(),
        records: vec![TypeRecord {
            range: TypeSourceRange {
                file: "Deep.java".into(),
                start: TypePosition { line: 1, column: 1 },
                end: TypePosition { line: 1, column: 4 },
            },
            role: TypeRole::Expression,
            ty,
        }],
        capture_notes: BTreeMap::new(),
        known_differences: Vec::new(),
    };
    let legacy_bytes = serde_json::to_vec(&legacy).unwrap();
    let migrated = TypeSnapshot::from_legacy_json(&legacy_bytes).unwrap();
    assert_eq!(migrated.schema, 2);
    let compact = migrated.to_compact_json().unwrap();
    assert_eq!(TypeSnapshot::from_compact_json(&compact).unwrap(), migrated);
}
