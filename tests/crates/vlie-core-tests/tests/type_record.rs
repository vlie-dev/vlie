// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_support as _;

use proptest::prelude::*;
use serde_json::json;

use vlie_core::type_record::{
    SemanticArgument, SemanticShape, SemanticType, TypeCoordinates, TypeNullability, TypePosition,
    TypeRecord, TypeRole, TypeSourceRange, TypeVariance,
};

use TypeNullability::{NotNull, Nullable, Unknown};

fn ty(shape: SemanticShape, nullability: TypeNullability) -> SemanticType {
    SemanticType::new(shape, nullability)
}

fn named(name: &str) -> SemanticType {
    ty(
        SemanticShape::Nominal {
            name: name.into(),
            arguments: Vec::new(),
            outer: None,
        },
        NotNull,
    )
}

/// `B & A & B`, whose normal form is [`sorted`].
fn unsorted() -> SemanticType {
    ty(
        SemanticShape::Intersection {
            types: vec![named("B"), named("A"), named("B")],
        },
        NotNull,
    )
}

fn sorted() -> SemanticType {
    ty(
        SemanticShape::Intersection {
            types: vec![named("A"), named("B")],
        },
        NotNull,
    )
}

/// The order and the repetition of the parts say nothing about a
/// conjunction, a disjunction or an anonymous type.
#[test]
fn the_parts_of_an_unordered_type_are_sorted_and_distinct() {
    let parts = || vec![named("B"), named("A"), named("B")];
    let normal = || vec![named("A"), named("B")];
    for (shape, expected) in [
        (
            SemanticShape::Intersection { types: parts() },
            SemanticShape::Intersection { types: normal() },
        ),
        (
            SemanticShape::Union { types: parts() },
            SemanticShape::Union { types: normal() },
        ),
        (
            SemanticShape::Anonymous { types: parts() },
            SemanticShape::Anonymous { types: normal() },
        ),
        // The type arguments of a call have an order.
        (
            SemanticShape::Tuple { types: parts() },
            SemanticShape::Tuple { types: parts() },
        ),
    ] {
        assert_eq!(ty(shape, Unknown).normalize().shape, expected);
    }
}

/// Two parts that only differ before they are normalized are one.
#[test]
fn parts_that_become_equal_are_merged() {
    let array = |element| {
        ty(
            SemanticShape::Array {
                element: Box::new(element),
            },
            NotNull,
        )
    };
    let union = ty(
        SemanticShape::Union {
            types: vec![array(unsorted()), array(sorted())],
        },
        NotNull,
    );
    assert_eq!(
        union.normalize().shape,
        SemanticShape::Union {
            types: vec![array(sorted())]
        }
    );
}

/// Every place that holds another type passes the normal form on.
#[test]
fn a_type_is_normalized_in_every_component() {
    type ShapeBuilder = fn(fn() -> SemanticType) -> SemanticShape;
    let boxed = |part: fn() -> SemanticType| Box::new(part());
    let build: Vec<ShapeBuilder> = vec![
        |part| SemanticShape::Nominal {
            name: "Map".into(),
            arguments: vec![
                SemanticArgument {
                    variance: TypeVariance::Star,
                    ty: None,
                },
                SemanticArgument {
                    variance: TypeVariance::Out,
                    ty: Some(part()),
                },
            ],
            outer: None,
        },
        |part| SemanticShape::Nominal {
            name: "Inner".into(),
            arguments: Vec::new(),
            outer: Some(Box::new(part())),
        },
        |part| SemanticShape::Function {
            parameters: vec![named("Z"), part()],
            result: Box::new(named("R")),
            receiver: None,
            suspend: false,
        },
        |part| SemanticShape::Function {
            parameters: Vec::new(),
            result: Box::new(part()),
            receiver: None,
            suspend: true,
        },
        |part| SemanticShape::Function {
            parameters: Vec::new(),
            result: Box::new(named("R")),
            receiver: Some(Box::new(part())),
            suspend: false,
        },
        |part| SemanticShape::Tuple {
            types: vec![named("Z"), part()],
        },
        |part| SemanticShape::Union {
            types: vec![part()],
        },
    ];
    for shape in build {
        assert_eq!(
            ty(shape(unsorted), Unknown).normalize(),
            ty(shape(sorted), Unknown)
        );
    }
    for (before, after) in [
        (
            SemanticShape::Array {
                element: boxed(unsorted),
            },
            SemanticShape::Array {
                element: boxed(sorted),
            },
        ),
        (
            SemanticShape::Flexible {
                lower: boxed(unsorted),
                upper: Box::new(named("U")),
            },
            SemanticShape::Flexible {
                lower: boxed(sorted),
                upper: Box::new(named("U")),
            },
        ),
        (
            SemanticShape::Flexible {
                lower: Box::new(named("L")),
                upper: boxed(unsorted),
            },
            SemanticShape::Flexible {
                lower: Box::new(named("L")),
                upper: boxed(sorted),
            },
        ),
        (
            SemanticShape::Captured {
                lower: Some(boxed(unsorted)),
                upper: Box::new(named("U")),
            },
            SemanticShape::Captured {
                lower: Some(boxed(sorted)),
                upper: Box::new(named("U")),
            },
        ),
        (
            SemanticShape::Captured {
                lower: None,
                upper: boxed(unsorted),
            },
            SemanticShape::Captured {
                lower: None,
                upper: boxed(sorted),
            },
        ),
    ] {
        assert_eq!(ty(before, Unknown).normalize(), ty(after, Unknown));
    }
}

/// A shape that can't be null, or whose parts say whether it can, has no
/// nullability of its own for two compilers to differ in.
#[test]
fn a_shape_that_decides_its_nullability_has_one_form() {
    let int = || SemanticShape::Primitive { name: "int".into() };
    let flexible = || SemanticShape::Flexible {
        lower: Box::new(named("A")),
        upper: Box::new(named("A")),
    };
    for given in [Unknown, NotNull, Nullable] {
        for shape in [int(), SemanticShape::Void, SemanticShape::Error] {
            assert_eq!(ty(shape.clone(), given).normalize(), ty(shape, NotNull));
        }
        for shape in [flexible(), SemanticShape::Tuple { types: Vec::new() }] {
            assert_eq!(ty(shape.clone(), given).normalize(), ty(shape, Unknown));
        }
        // `Nothing?` is the null type and `T?` differs from `T`.
        for shape in [
            SemanticShape::Bottom,
            SemanticShape::TypeParameter { name: "T".into() },
            SemanticShape::CaptureRef,
            named("A").shape,
        ] {
            assert_eq!(ty(shape.clone(), given).normalize(), ty(shape, given));
        }
    }
}

/// The form in which the recorded verdicts of the compilers are stored.
#[test]
fn a_record_has_its_recorded_form() {
    let position = |line, column| TypePosition { line, column };
    let record = TypeRecord {
        range: TypeSourceRange {
            file: "A.kt".into(),
            start: position(1, 2),
            end: position(3, 4),
        },
        role: TypeRole::TypeArguments,
        ty: ty(
            SemanticShape::Nominal {
                name: "kotlin.collections.Map".into(),
                arguments: vec![
                    SemanticArgument {
                        variance: TypeVariance::Star,
                        ty: None,
                    },
                    SemanticArgument {
                        variance: TypeVariance::In,
                        ty: Some(ty(
                            SemanticShape::TypeParameter { name: "T".into() },
                            Nullable,
                        )),
                    },
                ],
                outer: None,
            },
            NotNull,
        ),
    };
    let recorded = json!({
        "range": {
            "file": "A.kt",
            "start": {"line": 1, "column": 2},
            "end": {"line": 3, "column": 4},
        },
        "role": "type_arguments",
        "type": {
            "kind": "nominal",
            "name": "kotlin.collections.Map",
            "arguments": [
                {"variance": "star"},
                {
                    "variance": "in",
                    "type": {"kind": "type_parameter", "name": "T", "nullability": "nullable"},
                },
            ],
            "nullability": "not_null",
        },
    });
    assert_eq!(serde_json::to_value(&record).unwrap(), recorded);
    assert_eq!(
        serde_json::from_value::<TypeRecord>(recorded).unwrap(),
        record
    );
}

/// A recorded type may leave out what is empty, absent or unknown.
#[test]
fn a_recorded_type_fills_in_what_it_leaves_out() {
    for (recorded, expected) in [
        (
            json!({"kind": "nominal", "name": "A"}),
            ty(named("A").shape, Unknown),
        ),
        (
            json!({"kind": "function", "result": {"kind": "void"}}),
            ty(
                SemanticShape::Function {
                    parameters: Vec::new(),
                    result: Box::new(ty(SemanticShape::Void, Unknown)),
                    receiver: None,
                    suspend: false,
                },
                Unknown,
            ),
        ),
        (
            json!({"kind": "captured", "upper": {"kind": "capture_ref"}}),
            ty(
                SemanticShape::Captured {
                    lower: None,
                    upper: Box::new(ty(SemanticShape::CaptureRef, Unknown)),
                },
                Unknown,
            ),
        ),
    ] {
        let read: SemanticType = serde_json::from_value(recorded.clone()).unwrap();
        assert_eq!(read, expected, "{recorded}");
    }
    for malformed in [
        json!({"kind": "nominal"}),
        json!({"kind": "array"}),
        json!({"kind": "no_such_kind"}),
        json!({"kind": "void", "nullability": "maybe"}),
    ] {
        assert!(
            serde_json::from_value::<SemanticType>(malformed.clone()).is_err(),
            "{malformed}"
        );
    }
}

fn at(line: u32, column: u32) -> Option<TypePosition> {
    Some(TypePosition { line, column })
}

/// `a`, a letter of two bytes, one of two UTF-16 units, and each of the line
/// breaks: `\n`, `\r\n` and a lone `\r`.
const LINES: &str = "a\u{e9}\u{1F600}b\nc\r\nd\re";

#[test]
fn a_byte_offset_counts_utf16_columns_from_its_line() {
    let coordinates = TypeCoordinates::new(LINES);
    for (byte, expected) in [
        (0, at(1, 1)),
        (1, at(1, 2)),
        // Inside the letter of two bytes.
        (2, None),
        (3, at(1, 3)),
        // Inside the emoji.
        (4, None),
        (6, None),
        (7, at(1, 5)),
        (8, at(1, 6)),
        (9, at(2, 1)),
        (10, at(2, 2)),
        // Between the two characters of one line break.
        (11, at(2, 3)),
        (12, at(3, 1)),
        (13, at(3, 2)),
        (14, at(4, 1)),
        (15, at(4, 2)),
        (16, None),
    ] {
        assert_eq!(coordinates.byte_position(byte), expected, "byte {byte}");
    }
}

#[test]
fn a_utf16_offset_counts_columns_from_its_line() {
    let coordinates = TypeCoordinates::new(LINES);
    for (unit, expected) in [
        (0, at(1, 1)),
        (2, at(1, 3)),
        (4, at(1, 5)),
        (5, at(1, 6)),
        (6, at(2, 1)),
        (9, at(3, 1)),
        (11, at(4, 1)),
        (12, at(4, 2)),
        (13, None),
    ] {
        assert_eq!(coordinates.utf16_position(unit), expected, "unit {unit}");
    }
}

#[test]
fn an_empty_file_has_one_position() {
    let coordinates = TypeCoordinates::new("");
    assert_eq!(coordinates.byte_position(0), at(1, 1));
    assert_eq!(coordinates.utf16_position(0), at(1, 1));
    assert_eq!(coordinates.byte_position(1), None);
    assert_eq!(coordinates.utf16_position(1), None);
}

proptest! {
    #![proptest_config(ProptestConfig {
        failure_persistence: None,
        rng_seed: proptest::test_runner::RngSeed::Fixed(204),
        ..ProptestConfig::with_cases(256)
    })]

    /// The two offsets of one character lead to one position.
    #[test]
    fn prop_byte_and_utf16_offsets_of_a_character_agree(source in "[a\u{e9}\u{1F600}\r\n]{0,24}") {
        let coordinates = TypeCoordinates::new(&source);
        for (byte, _) in source.char_indices() {
            let unit = source[..byte].encode_utf16().count();
            let position = coordinates.byte_position(byte);
            prop_assert!(position.is_some());
            prop_assert_eq!(position, coordinates.utf16_position(unit));
        }
    }
}
