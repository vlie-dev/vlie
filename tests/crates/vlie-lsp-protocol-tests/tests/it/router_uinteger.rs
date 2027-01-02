// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::error::Error as _;

use gen_lsp_types::{
    CodeActionParams, CompletionParams, ExecuteCommandParams, FormattingOptions, InlayHintParams,
    Position, Range, SemanticTokensRangeParams, TextDocumentContentChangePartial,
};
use serde::de::DeserializeOwned;
use serde::ser::{Error as _, Serialize, Serializer};
use serde_json::{Value, json};
use vlie_lsp_protocol::router::uinteger::{OutOfRange, check};
use vlie_lsp_protocol::router::{Undecodable, decode};

/// The largest `uinteger` (LSP 3.18, "base types").
const LAST: u32 = 2_147_483_647;

fn checked<T: DeserializeOwned + Serialize>(params: Value) -> bool {
    check(&serde_json::from_value::<T>(params).unwrap()).is_ok()
}

/// The range holds for a field at any depth, a flattened one included. A
/// field that takes any JSON takes any number.
#[test]
fn only_a_uinteger_field_has_the_range_of_one() {
    for (number, valid) in [
        (0_u32, true),
        (LAST, true),
        (LAST + 1, false),
        (u32::MAX, false),
    ] {
        let position = json!({"line": 0, "character": number});
        let start = json!({"line": 0, "character": 0});
        assert_eq!(
            checked::<CodeActionParams>(json!({
                "textDocument": {"uri": "file:///A.java"},
                "range": {"start": start, "end": position},
                "context": {"diagnostics": []}
            })),
            valid,
            "{number}"
        );
        assert_eq!(
            checked::<CodeActionParams>(json!({
                "textDocument": {"uri": "file:///A.java"},
                "range": {"start": start, "end": start},
                "context": {"diagnostics": [{
                    "range": {"start": start, "end": position}, "message": "m"
                }]}
            })),
            valid,
            "{number}"
        );
        assert_eq!(
            checked::<FormattingOptions>(json!({"tabSize": number, "insertSpaces": true})),
            valid,
            "{number}"
        );
        assert!(checked::<ExecuteCommandParams>(
            json!({"command": "c", "arguments": [{"any": number}]})
        ));
    }
}

/// Serialize as one field of every compound a type may be made of.
#[derive(serde::Serialize)]
enum Compound {
    Newtype(u32),
    Tuple(u8, u32),
    Struct { field: u32 },
}

#[derive(serde::Serialize)]
struct Newtype(u32);

#[derive(serde::Serialize)]
struct Pair(u8, u32);

/// A number in range or past it is found in whatever holds it, and behind the first of several.
#[test]
fn a_number_is_found_in_every_compound() {
    for (number, valid) in [(LAST, true), (LAST + 1, false)] {
        for (name, checked) in [
            ("sequence", check(&vec![0, number])),
            ("tuple", check(&("text", number))),
            (
                "map value",
                check(&BTreeMap::from([("a", 0), ("b", number)])),
            ),
            ("option", check(&Some(number))),
            ("newtype struct", check(&Newtype(number))),
            ("tuple struct", check(&Pair(0, number))),
            ("newtype variant", check(&Compound::Newtype(number))),
            ("tuple variant", check(&Compound::Tuple(0, number))),
            ("struct variant", check(&Compound::Struct { field: number })),
        ] {
            assert_eq!(checked.is_ok(), valid, "{number} in a {name}");
        }
    }
}

/// Only the protocol's `uinteger` is held in a `u32`. A wider or a signed number is another type,
/// and a map's key is text in JSON.
#[test]
fn another_type_of_number_has_no_range() {
    for (name, checked) in [
        ("u64", check(&u64::MAX)),
        ("i64", check(&i64::MIN)),
        ("i32", check(&i32::MIN)),
        ("f64", check(&1e300)),
        ("map key", check(&BTreeMap::from([(u32::MAX, 0)]))),
        ("bytes", check(&[u8::MAX])),
        ("nothing", check(&None::<u32>)),
        ("unit", check(&())),
    ] {
        assert!(checked.is_ok(), "{name}");
    }
}

/// A value that can't be serialized can't be checked either, and is refused with its own reason.
#[test]
fn a_value_that_cannot_be_visited_is_refused() {
    struct Broken;
    impl Serialize for Broken {
        fn serialize<S: Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
            Err(serde::ser::Error::custom("broken on purpose"))
        }
    }
    let error = check(&[Broken]).unwrap_err();
    assert_eq!(error.to_string(), "broken on purpose");
    assert_ne!(check(&u32::MAX).unwrap_err(), error);
}

#[derive(serde::Serialize)]
struct UnitStruct;

#[derive(serde::Serialize)]
struct TripleTupleStruct(u32, u32, u32);

#[derive(serde::Serialize)]
struct TripleNamedStruct {
    first: u32,
    middle: u32,
    last: u32,
}

#[derive(serde::Serialize)]
enum RichEnum {
    Empty,
    Ready,
    TripleTuple(u32, u32, u32),
    TripleStruct { first: u32, middle: u32, last: u32 },
}

#[test]
fn out_of_range_error_supports_custom_messages_clone_equality_and_source() {
    let custom = OutOfRange::custom(format_args!("custom reason {}", 42));
    let cloned = custom.clone();
    assert_eq!(custom, cloned);
    assert_eq!(custom.to_string(), "custom reason 42");
    assert!(format!("{custom:?}").contains("custom reason 42"));
    assert!(custom.source().is_none());

    let range_err = check(&(LAST + 1)).unwrap_err();
    assert_ne!(range_err, custom);
    assert_eq!(
        range_err.to_string(),
        "2147483648 is out of range for a uinteger, which ends at 2147483647"
    );
    assert!(range_err.source().is_none());

    let undecodable_range = decode::<Position>(json!({"line": LAST + 1, "character": 0}))
        .expect_err("line exceeds uinteger");
    assert!(matches!(undecodable_range, Undecodable::Range(ref inner) if *inner == range_err));
    assert_eq!(undecodable_range.to_string(), range_err.to_string());

    let undecodable_shape = decode::<Position>(json!({"line": "zero", "character": 0}))
        .expect_err("line is not an integer");
    assert!(matches!(undecodable_shape, Undecodable::Shape(_)));
}

#[test]
fn uinteger_boundaries_accept_up_to_i32_max_and_reject_above_with_exact_text() {
    for valid in [0_u32, 1, 2, 1024, LAST - 1, LAST] {
        assert_eq!(check(&valid), Ok(()), "valid uinteger {valid}");
    }
    for invalid in [LAST + 1, LAST + 2, 3_000_000_000, u32::MAX - 1, u32::MAX] {
        let err = check(&invalid).expect_err("must reject value above 2^31 - 1");
        assert_eq!(
            err.to_string(),
            format!("{invalid} is out of range for a uinteger, which ends at {LAST}")
        );
    }
}

#[test]
fn non_u32_primitives_unit_structs_and_unit_variants_are_accepted() {
    assert_eq!(check(&true), Ok(()));
    assert_eq!(check(&false), Ok(()));
    assert_eq!(check(&'\0'), Ok(()));
    assert_eq!(check(&'K'), Ok(()));
    assert_eq!(check(&'😀'), Ok(()));
    assert_eq!(check(&i8::MIN), Ok(()));
    assert_eq!(check(&i8::MAX), Ok(()));
    assert_eq!(check(&i16::MIN), Ok(()));
    assert_eq!(check(&i16::MAX), Ok(()));
    assert_eq!(check(&i32::MIN), Ok(()));
    assert_eq!(check(&i32::MAX), Ok(()));
    assert_eq!(check(&i64::MIN), Ok(()));
    assert_eq!(check(&i64::MAX), Ok(()));
    assert_eq!(check(&0_u8), Ok(()));
    assert_eq!(check(&u8::MAX), Ok(()));
    assert_eq!(check(&0_u16), Ok(()));
    assert_eq!(check(&u16::MAX), Ok(()));
    assert_eq!(check(&(u32::MAX as u64)), Ok(()));
    assert_eq!(check(&u64::MAX), Ok(()));
    assert_eq!(check(&f32::MIN), Ok(()));
    assert_eq!(check(&f32::MAX), Ok(()));
    assert_eq!(check(&f32::NAN), Ok(()));
    assert_eq!(check(&f32::INFINITY), Ok(()));
    assert_eq!(check(&f64::NEG_INFINITY), Ok(()));
    assert_eq!(check(&"uinteger text"), Ok(()));
    assert_eq!(check(&UnitStruct), Ok(()));
    assert_eq!(check(&RichEnum::Empty), Ok(()));
    assert_eq!(check(&RichEnum::Ready), Ok(()));
}

#[test]
fn out_of_range_is_caught_in_first_middle_and_last_slots_and_short_circuits() {
    let slots = [
        (LAST + 1, 0, LAST, LAST + 1),
        (0, LAST + 2, LAST, LAST + 2),
        (0, LAST, LAST + 3, LAST + 3),
        (LAST + 10, LAST + 20, LAST + 30, LAST + 10),
    ];

    for (a, b, c, expected_offender) in slots {
        let expected = Err(OutOfRange::custom(format!(
            "{expected_offender} is out of range for a uinteger, which ends at {LAST}"
        )));

        assert_eq!(check(&vec![a, b, c]), expected);
        assert_eq!(check(&[a, b, c]), expected);
        assert_eq!(check(&(a, b, c)), expected);
        assert_eq!(check(&TripleTupleStruct(a, b, c)), expected);
        assert_eq!(
            check(&TripleNamedStruct {
                first: a,
                middle: b,
                last: c,
            }),
            expected
        );
        assert_eq!(check(&RichEnum::TripleTuple(a, b, c)), expected);
        assert_eq!(
            check(&RichEnum::TripleStruct {
                first: a,
                middle: b,
                last: c,
            }),
            expected
        );
        assert_eq!(
            check(&BTreeMap::from([
                ("1_first", a),
                ("2_mid", b),
                ("3_last", c)
            ])),
            expected
        );
        let nested = Some(vec![BTreeMap::from([
            ("1_first", (0_u32, Compound::Newtype(a))),
            ("2_mid", (1_u32, Compound::Tuple(7, b))),
            ("3_last", (LAST, Compound::Struct { field: c })),
        ])]);
        assert_eq!(check(&nested), expected);
    }

    assert_eq!(check(&TripleTupleStruct(0, 1, LAST)), Ok(()));
    assert_eq!(
        check(&TripleNamedStruct {
            first: 0,
            middle: 1,
            last: LAST,
        }),
        Ok(())
    );
    assert_eq!(check(&RichEnum::TripleTuple(0, 1, LAST)), Ok(()));
    assert_eq!(
        check(&RichEnum::TripleStruct {
            first: 0,
            middle: 1,
            last: LAST,
        }),
        Ok(())
    );
}

#[test]
fn lsp_positions_ranges_and_partial_document_changes_validate_every_uinteger() {
    for (num, valid) in [
        (0_u32, true),
        (1, true),
        (LAST, true),
        (LAST + 1, false),
        (u32::MAX, false),
    ] {
        assert_eq!(
            decode::<Position>(json!({"line": num, "character": 0})).is_ok(),
            valid
        );
        assert_eq!(
            decode::<Position>(json!({"line": 0, "character": num})).is_ok(),
            valid
        );

        assert_eq!(
            decode::<Range>(json!({
                "start": {"line": num, "character": 0},
                "end": {"line": 0, "character": 0},
            }))
            .is_ok(),
            valid
        );
        assert_eq!(
            decode::<Range>(json!({
                "start": {"line": 0, "character": 0},
                "end": {"line": 0, "character": num},
            }))
            .is_ok(),
            valid
        );

        assert_eq!(
            decode::<TextDocumentContentChangePartial>(json!({
                "range": {
                    "start": {"line": 0, "character": 0},
                    "end": {"line": 0, "character": 1},
                },
                "rangeLength": num,
                "text": "x",
            }))
            .is_ok(),
            valid
        );
        assert_eq!(
            decode::<TextDocumentContentChangePartial>(json!({
                "range": {
                    "start": {"line": num, "character": 0},
                    "end": {"line": 0, "character": 1},
                },
                "text": "x",
            }))
            .is_ok(),
            valid
        );
    }
}

#[test]
fn lsp_completion_semantic_tokens_and_inlay_hint_params_validate_every_uinteger() {
    for (num, valid) in [
        (0_u32, true),
        (1, true),
        (LAST, true),
        (LAST + 1, false),
        (u32::MAX, false),
    ] {
        assert_eq!(
            decode::<CompletionParams>(json!({
                "textDocument": {"uri": "file:///A.java"},
                "position": {"line": 1, "character": num},
            }))
            .is_ok(),
            valid
        );
        assert_eq!(
            decode::<CompletionParams>(json!({
                "textDocument": {"uri": "file:///A.java"},
                "position": {"line": num, "character": LAST},
            }))
            .is_ok(),
            valid
        );

        assert_eq!(
            decode::<SemanticTokensRangeParams>(json!({
                "textDocument": {"uri": "file:///A.kt"},
                "range": {
                    "start": {"line": num, "character": 0},
                    "end": {"line": LAST, "character": LAST},
                },
            }))
            .is_ok(),
            valid
        );
        assert_eq!(
            decode::<SemanticTokensRangeParams>(json!({
                "textDocument": {"uri": "file:///A.kt"},
                "range": {
                    "start": {"line": 0, "character": 0},
                    "end": {"line": 1, "character": num},
                },
            }))
            .is_ok(),
            valid
        );

        assert_eq!(
            decode::<InlayHintParams>(json!({
                "textDocument": {"uri": "file:///A.kt"},
                "range": {
                    "start": {"line": 0, "character": num},
                    "end": {"line": 10, "character": 0},
                },
            }))
            .is_ok(),
            valid
        );
        assert_eq!(
            decode::<InlayHintParams>(json!({
                "textDocument": {"uri": "file:///A.kt"},
                "range": {
                    "start": {"line": 0, "character": 0},
                    "end": {"line": num, "character": 0},
                },
            }))
            .is_ok(),
            valid
        );
    }
}
