// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public API unit and property tests for compact JSON serialization,
//! canonical type grammar round-trips, multi-file dictionaries, and legacy
//! migration (`inferred_types/compact.rs`).

use std::collections::BTreeMap;

use proptest::prelude::*;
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

fn parse_type(text: &str) -> Result<SemanticType, String> {
    Ok(snapshot_with_type(text)?.records.remove(0).ty)
}

fn type_text(ty: &SemanticType) -> String {
    let mut snapshot = snapshot_with_type("java.lang.String").unwrap();
    snapshot.records[0].ty = ty.clone();
    let data = snapshot.to_compact_json().unwrap();
    let value: serde_json::Value = serde_json::from_slice(&data).unwrap();
    value["records"][0][2].as_str().unwrap().to_owned()
}

fn sample_snapshot() -> TypeSnapshot {
    let range = TypeSourceRange {
        file: "A.java".into(),
        start: TypePosition { line: 2, column: 3 },
        end: TypePosition {
            line: 2,
            column: 10,
        },
    };
    let mut snapshot = TypeSnapshot::new(
        BTreeMap::from([("javac".into(), "27.0.1.1".into())]),
        "hash".into(),
        vec![TypeRecord {
            range: range.clone(),
            role: TypeRole::Expression,
            ty: parse_type("java.lang.String").unwrap(),
        }],
    );
    snapshot.capture_notes =
        BTreeMap::from([("javac".into(), vec!["attribution note\ncontinued".into()])]);
    snapshot.known_differences.push(KnownTypeDifference {
        difference: TypeDifference {
            range,
            role: TypeRole::Expression,
            compiler: vec![parse_type("java.lang.String").unwrap()],
            vlie: vec![parse_type("java.lang.Object").unwrap()],
        },
        reason: "different contextual result".into(),
        issue: 99,
    });
    snapshot
}

#[test]
fn compact_grammar_round_trips_every_semantic_shape_primitive_and_nullability() {
    let t = SemanticType::new(
        SemanticShape::TypeParameter { name: "T".into() },
        TypeNullability::Unknown,
    );
    let nominal = SemanticType::new(
        SemanticShape::Nominal {
            name: "pkg.Outer.Inner".into(),
            arguments: vec![
                SemanticArgument {
                    variance: TypeVariance::Invariant,
                    ty: Some(t.clone()),
                },
                SemanticArgument {
                    variance: TypeVariance::Out,
                    ty: Some(t.clone()),
                },
                SemanticArgument {
                    variance: TypeVariance::In,
                    ty: Some(t.clone()),
                },
                SemanticArgument {
                    variance: TypeVariance::Star,
                    ty: None,
                },
            ],
            outer: Some(Box::new(SemanticType::new(
                SemanticShape::Nominal {
                    name: "pkg.Outer".into(),
                    arguments: Vec::new(),
                    outer: None,
                },
                TypeNullability::NotNull,
            ))),
        },
        TypeNullability::Nullable,
    );
    assert_eq!(
        parse_type("pkg.Outer.Inner<'T,+'T,-'T,*>{pkg.Outer!}?").unwrap(),
        nominal
    );

    let mut shapes = vec![
        nominal,
        SemanticType::new(SemanticShape::Void, TypeNullability::NotNull),
        SemanticType::new(SemanticShape::Bottom, TypeNullability::NotNull),
        SemanticType::new(SemanticShape::Bottom, TypeNullability::Nullable),
        SemanticType::new(SemanticShape::Bottom, TypeNullability::Unknown),
        SemanticType::new(SemanticShape::Error, TypeNullability::NotNull),
        SemanticType::new(SemanticShape::CaptureRef, TypeNullability::Unknown),
        SemanticType::new(SemanticShape::CaptureRef, TypeNullability::NotNull),
        SemanticType::new(
            SemanticShape::Array {
                element: Box::new(t.clone()),
            },
            TypeNullability::Nullable,
        ),
        SemanticType::new(
            SemanticShape::Array {
                element: Box::new(SemanticType::new(
                    SemanticShape::Array {
                        element: Box::new(t.clone()),
                    },
                    TypeNullability::NotNull,
                )),
            },
            TypeNullability::Unknown,
        ),
        SemanticType::new(
            SemanticShape::Function {
                parameters: vec![t.clone()],
                result: Box::new(t.clone()),
                receiver: Some(Box::new(t.clone())),
                suspend: true,
            },
            TypeNullability::NotNull,
        ),
        SemanticType::new(
            SemanticShape::Function {
                parameters: Vec::new(),
                result: Box::new(t.clone()),
                receiver: None,
                suspend: false,
            },
            TypeNullability::Unknown,
        ),
        SemanticType::new(
            SemanticShape::Intersection {
                types: vec![t.clone()],
            },
            TypeNullability::NotNull,
        ),
        SemanticType::new(
            SemanticShape::Union {
                types: vec![t.clone()],
            },
            TypeNullability::Unknown,
        ),
        SemanticType::new(
            SemanticShape::Flexible {
                lower: Box::new(t.clone()),
                upper: Box::new(SemanticType {
                    nullability: TypeNullability::Nullable,
                    ..t.clone()
                }),
            },
            TypeNullability::Unknown,
        ),
        SemanticType::new(
            SemanticShape::Captured {
                lower: None,
                upper: Box::new(t.clone()),
            },
            TypeNullability::Unknown,
        ),
        SemanticType::new(
            SemanticShape::Captured {
                lower: Some(Box::new(t.clone())),
                upper: Box::new(t.clone()),
            },
            TypeNullability::Nullable,
        ),
        SemanticType::new(
            SemanticShape::Anonymous {
                types: vec![t.clone()],
            },
            TypeNullability::NotNull,
        ),
        SemanticType::new(
            SemanticShape::Tuple {
                types: vec![t.clone(), t.clone()],
            },
            TypeNullability::Unknown,
        ),
        SemanticType::new(
            SemanticShape::Nominal {
                name: "<local>.`类\\Name".into(),
                arguments: Vec::new(),
                outer: None,
            },
            TypeNullability::NotNull,
        ),
        SemanticType::new(
            SemanticShape::TypeParameter {
                name: "T with space".into(),
            },
            TypeNullability::NotNull,
        ),
        t,
    ];
    for prim in [
        "boolean", "byte", "short", "int", "long", "char", "float", "double",
    ] {
        shapes.push(SemanticType::new(
            SemanticShape::Primitive { name: prim.into() },
            TypeNullability::NotNull,
        ));
    }

    for ty in shapes {
        let text = type_text(&ty);
        assert_eq!(parse_type(&text).unwrap(), ty, "text: {text}");
    }
}

#[test]
fn compact_grammar_handles_deep_nested_arrays_and_deep_generic_types_on_large_stack() {
    let deep_array = format!(":int{}", "[]".repeat(256));
    assert_eq!(type_text(&parse_type(&deep_array).unwrap()), deep_array);

    // >96 generic nesting exercises the 16 MiB stack branch in `parse_type`.
    let depth = 110;
    let mut deep_generic = String::from(":int");
    for _ in 0..depth {
        deep_generic = format!("Box<{deep_generic}>");
    }
    let parsed = parse_type(&deep_generic).unwrap();
    assert_eq!(type_text(&parsed), deep_generic);
}

#[test]
fn compact_snapshot_encodes_all_five_roles_single_and_multi_file_and_legacy_migration() {
    let mut snapshot = sample_snapshot();
    let compact = snapshot.to_compact_json().unwrap();
    let text = std::str::from_utf8(&compact).unwrap();
    assert_eq!(text.matches("A.java").count(), 1);
    assert!(
        text.lines()
            .any(|line| line == r#"["2:3-10","e","java.lang.String"]"#)
    );
    assert_eq!(TypeSnapshot::from_compact_json(&compact).unwrap(), snapshot);

    // Add records covering all remaining roles (`d`, `t`, `s`, `x`) and a second file.
    for (line, role, code) in [
        (3, TypeRole::Declaration, "d"),
        (4, TypeRole::TypeArguments, "t"),
        (5, TypeRole::Signature, "s"),
        (6, TypeRole::Expected, "x"),
    ] {
        snapshot.records.push(TypeRecord {
            range: TypeSourceRange {
                file: "B.kt".into(),
                start: TypePosition { line, column: 1 },
                end: TypePosition {
                    line: line + 1,
                    column: 2,
                },
            },
            role,
            ty: parse_type("kotlin.Int!").unwrap(),
        });
        let multi = snapshot.to_compact_json().unwrap();
        let multi_text = std::str::from_utf8(&multi).unwrap();
        let expected_row = format!(r#"[1,"{line}:1-{}:2","{code}","kotlin.Int!"]"#, line + 1);
        assert!(
            multi_text.lines().any(|l| l == expected_row),
            "missing row {expected_row} in:\n{multi_text}"
        );
    }
    let multi = snapshot.to_compact_json().unwrap();
    assert_eq!(TypeSnapshot::from_compact_json(&multi).unwrap(), snapshot);
    assert_eq!(
        TypeSnapshot::from_compact_json(&multi)
            .unwrap()
            .to_compact_json()
            .unwrap(),
        multi
    );

    // Legacy schema-1 JSON migrates cleanly to schema 2 and rejects schema 2 input.
    let mut legacy = snapshot.clone();
    legacy.schema = 1;
    let legacy_bytes = serde_json::to_vec(&legacy).unwrap();
    assert!(TypeSnapshot::from_compact_json(&legacy_bytes).is_err());
    assert!(TypeSnapshot::from_legacy_json(&multi).is_err());
    assert_eq!(
        TypeSnapshot::from_legacy_json(&legacy_bytes).unwrap(),
        snapshot
    );

    // Empty optional fields are omitted from compact JSON output.
    snapshot.known_differences.clear();
    snapshot.capture_notes.clear();
    let trimmed = snapshot.to_compact_json().unwrap();
    let trimmed_text = std::str::from_utf8(&trimmed).unwrap();
    assert!(!trimmed_text.contains("known_differences") && !trimmed_text.contains("capture_notes"));
    assert_eq!(TypeSnapshot::from_compact_json(&trimmed).unwrap(), snapshot);
}

#[test]
fn compact_snapshot_handles_empty_records_and_known_difference_only_files() {
    // Completely empty snapshot (zero records, zero known differences, zero files).
    let empty = TypeSnapshot::new(
        BTreeMap::from([("javac".into(), "25".into())]),
        "h".into(),
        vec![],
    );
    let bytes = empty.to_compact_json().unwrap();
    assert_eq!(TypeSnapshot::from_compact_json(&bytes).unwrap(), empty);

    // A file referenced only in `known_differences` (not in `records`) is included in `files`.
    let mut known_only = empty;
    known_only.known_differences.push(KnownTypeDifference {
        difference: TypeDifference {
            range: TypeSourceRange {
                file: "OnlyKnown.kt".into(),
                start: TypePosition { line: 1, column: 1 },
                end: TypePosition { line: 1, column: 4 },
            },
            role: TypeRole::Expected,
            compiler: vec![],
            vlie: vec![parse_type("kotlin.Unit!").unwrap()],
        },
        reason: "vlie-only observation".into(),
        issue: 42,
    });
    let bytes = known_only.to_compact_json().unwrap();
    assert_eq!(TypeSnapshot::from_compact_json(&bytes).unwrap(), known_only);
}

fn arb_nullability() -> impl Strategy<Value = TypeNullability> {
    prop_oneof![
        Just(TypeNullability::Unknown),
        Just(TypeNullability::NotNull),
        Just(TypeNullability::Nullable),
    ]
}

fn arb_semantic_type() -> impl Strategy<Value = SemanticType> {
    let leaf = prop_oneof![
        prop_oneof![
            Just("boolean"),
            Just("byte"),
            Just("short"),
            Just("int"),
            Just("long"),
            Just("char"),
            Just("float"),
            Just("double"),
        ]
        .prop_flat_map(|name| arb_nullability().prop_map(move |n| {
            SemanticType::new(SemanticShape::Primitive { name: name.into() }, n)
        })),
        arb_nullability().prop_map(|n| SemanticType::new(SemanticShape::Void, n)),
        arb_nullability().prop_map(|n| SemanticType::new(SemanticShape::Bottom, n)),
        arb_nullability().prop_map(|n| SemanticType::new(SemanticShape::Error, n)),
        arb_nullability().prop_map(|n| SemanticType::new(SemanticShape::CaptureRef, n)),
        ("[A-Za-z][A-Za-z0-9_.$]{0,12}", arb_nullability())
            .prop_map(|(name, n)| { SemanticType::new(SemanticShape::TypeParameter { name }, n) }),
        ("[a-z]{1,4}(\\.[A-Z][a-z]{1,4}){1,2}", arb_nullability()).prop_map(|(name, n)| {
            SemanticType::new(
                SemanticShape::Nominal {
                    name,
                    arguments: Vec::new(),
                    outer: None,
                },
                n,
            )
        }),
    ];

    leaf.prop_recursive(3, 16, 3, |inner| {
        prop_oneof![
            (inner.clone(), arb_nullability()).prop_map(|(el, n)| {
                SemanticType::new(
                    SemanticShape::Array {
                        element: Box::new(el),
                    },
                    n,
                )
            }),
            (
                "[A-Z][a-z]{1,5}",
                prop::collection::vec(
                    prop_oneof![
                        Just(SemanticArgument {
                            variance: TypeVariance::Star,
                            ty: None,
                        }),
                        (
                            prop_oneof![
                                Just(TypeVariance::Invariant),
                                Just(TypeVariance::Out),
                                Just(TypeVariance::In),
                            ],
                            inner.clone(),
                        )
                            .prop_map(|(variance, ty)| SemanticArgument {
                                variance,
                                ty: Some(ty),
                            }),
                    ],
                    0..=2,
                ),
                arb_nullability(),
            )
                .prop_map(|(name, arguments, n)| SemanticType::new(
                    SemanticShape::Nominal {
                        name,
                        arguments,
                        outer: None,
                    },
                    n,
                )),
            (
                prop::option::of(inner.clone()),
                prop::collection::vec(inner.clone(), 0..=2),
                inner.clone(),
                any::<bool>(),
                arb_nullability(),
            )
                .prop_map(|(receiver, parameters, result, suspend, n)| {
                    SemanticType::new(
                        SemanticShape::Function {
                            parameters,
                            result: Box::new(result),
                            receiver: receiver.map(Box::new),
                            suspend,
                        },
                        n,
                    )
                }),
            (
                prop::option::of(inner.clone()),
                inner.clone(),
                arb_nullability(),
            )
                .prop_map(|(lower, upper, n)| SemanticType::new(
                    SemanticShape::Captured {
                        lower: lower.map(Box::new),
                        upper: Box::new(upper),
                    },
                    n,
                )),
            (inner.clone(), inner.clone(), arb_nullability()).prop_map(|(lower, upper, n)| {
                SemanticType::new(
                    SemanticShape::Flexible {
                        lower: Box::new(lower),
                        upper: Box::new(upper),
                    },
                    n,
                )
            }),
            (prop::collection::vec(inner, 1..=3), arb_nullability()).prop_map(|(types, n)| {
                SemanticType::new(SemanticShape::Intersection { types }, n).normalize()
            }),
        ]
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn compact_json_round_trips_arbitrary_normalized_semantic_types(ty in arb_semantic_type()) {
        let normalized = ty.normalize();
        let snapshot = TypeSnapshot::new(
            BTreeMap::from([("javac".into(), "27.0.1.1".into())]),
            "hash".into(),
            vec![TypeRecord {
                range: TypeSourceRange {
                    file: "Prop.java".into(),
                    start: TypePosition { line: 1, column: 1 },
                    end: TypePosition { line: 1, column: 2 },
                },
                role: TypeRole::Expression,
                ty: normalized,
            }],
        );
        let bytes = snapshot.to_compact_json().expect("serialize");
        let parsed = TypeSnapshot::from_compact_json(&bytes).expect("deserialize");
        prop_assert_eq!(parsed, snapshot);
    }
}
