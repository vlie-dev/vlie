// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The literal values of an annotation's arguments: the text a string stands
//! for, and a number as it is written.

use vlie_item_tree::AnnotationArgument;

use super::property;

/// What the tree keeps of the argument `written`.
fn argument(written: &str) -> AnnotationArgument {
    let p = property(&format!("@A({written}) val p = 1"));
    let [annotation] = &p.annotations[..] else {
        panic!("{written}: {p:?}");
    };
    let value = annotation.arguments[0].clone();
    assert_eq!(annotation.first_string_arg(), value.string_value.as_deref());
    value
}

/// The text of the literal `written`.
fn text(written: &str) -> Option<String> {
    argument(written).string_value.map(|text| text.to_string())
}

#[test]
fn a_quoted_string_reads_its_escapes() {
    for (written, value) in [
        (r#""""#, ""),
        (r#""plain é 中 😀""#, "plain é 中 😀"),
        (r#""a\tb\nc\rd\be""#, "a\tb\nc\rd\u{8}e"),
        (r#""\\ \" \' \$x""#, "\\ \" ' $x"),
        (r#""\\n""#, "\\n"),
        (r#""\u0041\u00e9\u00E9""#, "Aéé"),
        (r#""\u00411""#, "A1"),
        (r#""\uD7FF\uE000""#, "\u{D7FF}\u{E000}"),
        // One character outside the basic plane takes two escapes.
        (r#""\uD83D\uDE00""#, "😀"),
        (r#""a\ud800\udc00b""#, "a\u{10000}b"),
        (r#""\uDBFF\uDFFF""#, "\u{10FFFF}"),
    ] {
        assert_eq!(text(written).as_deref(), Some(value), "{written}");
    }
}

#[test]
fn a_surrogate_without_its_pair_has_no_text() {
    for written in [
        r#""\uD83D""#,
        r#""\uDE00""#,
        r#""\uD83Dx""#,
        r#""\uD83D\n""#,
        r#""\uD83D\u0041""#,
        r#""\uDE00\uD83D""#,
        r#""ok \uD83D""#,
    ] {
        assert_eq!(text(written), None, "{written}");
    }
}

#[test]
fn a_raw_string_stands_for_its_own_characters() {
    for (written, value) in [
        (r#""""a\nb""""#, r"a\nb"),
        ("\"\"\"two\n  lines\"\"\"", "two\n  lines"),
        (r#""""say "hi" now""""#, r#"say "hi" now"#),
        (r#""""\q""""#, r"\q"),
    ] {
        assert_eq!(text(written).as_deref(), Some(value), "{written}");
    }
}

#[test]
fn dollars_before_a_quote_set_how_many_start_a_template() {
    for (written, value) in [
        (r#""$""#, Some("$")),
        (r#""5$ a""#, Some("5$ a")),
        (r#""$name""#, None),
        (r#""a ${1} b""#, None),
        (r#""""$name""""#, None),
        (r#"$$"$name""#, Some("$name")),
        (r#"$$"a\n${x}""#, Some("a\n${x}")),
        (r#"$$"$$name""#, None),
        (r#"$$"""a\n$b""""#, Some(r"a\n$b")),
        (r#"$$"""$${b}""""#, None),
        (r#"$$$"$$name""#, Some("$$name")),
    ] {
        assert_eq!(text(written).as_deref(), value, "{written}");
    }
}

#[test]
fn only_a_lone_literal_has_known_text() {
    for written in [r#""a" + "b""#, r#"("a")"#, "1", "X", "'a'"] {
        assert_eq!(text(written), None, "{written}");
    }
}

#[test]
fn a_number_keeps_its_spelling_and_sign() {
    for written in [
        "0", "1_000", "0x7F", "0b101", "1L", "0xFFuL", "7u", "1.5", "1f", "1e3", ".5", "-1", "+1",
        "-1.5f",
    ] {
        assert_eq!(argument(written).number.as_deref(), Some(written));
    }
    assert_eq!(argument("- /* c */ 1").number.as_deref(), Some("-1"));
    for written in [
        "1 + 2", "- -1", "(1)", "-x", "'1'", "\"1\"", "true", "1.inv()", "-",
    ] {
        assert_eq!(argument(written).number, None, "{written}");
    }
}
