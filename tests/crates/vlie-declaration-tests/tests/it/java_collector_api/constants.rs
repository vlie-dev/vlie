// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Numbers written as annotation element values.

use super::class;

fn number(written: &str) -> Option<String> {
    let c = class(&format!("@A({written}) class C {{}}"));
    let number = c.annotations[0].arguments[0].number.as_ref();
    number.map(ToString::to_string)
}

#[test]
fn a_numeric_literal_keeps_its_spelling_and_sign() {
    for written in [
        "0",
        "1_000",
        "0x7F",
        "0b101",
        "017",
        "1L",
        "0xFFl",
        "1.5",
        "1f",
        "1e3",
        ".5d",
        "0x1p3",
        "-1",
        "+1",
        "-2147483648",
        "-1.5f",
    ] {
        assert_eq!(number(written).as_deref(), Some(written));
    }
    assert_eq!(number("- /* c */ 1").as_deref(), Some("-1"), "no trivia");
}

#[test]
fn another_expression_is_no_number() {
    for written in [
        "1 + 2", "-1 + 2", "- -1", "~1", "(1)", "-x", "x", "'1'", "\"1\"", "true", "-",
    ] {
        assert_eq!(number(written), None, "{written}");
    }
}
