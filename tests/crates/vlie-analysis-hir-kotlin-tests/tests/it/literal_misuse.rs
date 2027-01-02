// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The warnings on a call whose arguments are literals: a division by zero,
//! a range with no element and a blank `trimMargin` prefix.

use vlie_diagnostics::DiagnosticKind::{KDivisionByZero, KEmptyRange, KTrimMarginBlankPrefix};

use crate::support::{Project, SCOPE_FUNCTIONS};

/// The flag kotlinc reports an empty range under.
const EXPERIMENTAL: &[&str] = &["-Xuse-fir-experimental-checkers"];

/// Stand-ins for the standard library's text functions.
const TEXT: &str = "\
package kotlin.text
fun String.trimMargin(marginPrefix: String = \"|\"): String = this
fun String.trimIndent(): String = this
";

/// The unsigned classes, which no builtin declares without the library.
const UNSIGNED: &str = "\
package kotlin
class UInt { operator fun div(other: UInt): UInt = this }
class ULong { operator fun div(other: ULong): ULong = this }
class UByte { operator fun div(other: UInt): UInt = other }
class UShort { operator fun div(other: UInt): UInt = other }
class Fraction { operator fun div(other: Int): Int = other }
";

/// kotlinc reads the divisor as a literal of any numeric type, with a sign
/// before an integer one counted in.
#[test]
fn a_zero_literal_of_any_numeric_type_is_a_zero_divisor() {
    for divisor in [
        "0", "0L", "0x0", "0b0", "+0", "-0", "-0L", "0.0", "0.0f", "0e5", "0u", "0uL",
    ] {
        let source = format!("fun f(x: Int) = «x / {divisor}»");
        Project::new(&[], &source).expect(KDivisionByZero);
    }
}

#[test]
fn a_divisor_that_is_no_zero_literal_reports_nothing() {
    for divisor in [
        "1",
        "-1",
        "1L",
        "0.5",
        "0.5f",
        "zero",
        "ZERO",
        "(1 - 1)",
        "0.toInt()",
        "'0'",
        "'\\u0000'",
        "\"0\"",
        "-zero",
        "-0.0",
        "+0.0f",
        "!true",
        // Past the range of its type, which saturates and never reads as 0.
        "99999999999999999999",
        "x",
    ] {
        let source = format!("const val ZERO = 0\nval zero = 0\nfun f(x: Int) {{ x / {divisor} }}");
        Project::new(&[], &source).expect(KDivisionByZero);
    }
}

#[test]
fn every_number_type_of_kotlin_can_be_the_dividend() {
    for (ty, divisor) in [
        ("Byte", "0"),
        ("Short", "0"),
        ("Int", "0"),
        ("Long", "0"),
        ("Float", "0"),
        ("Double", "0"),
        ("UByte", "0u"),
        ("UShort", "0u"),
        ("UInt", "0u"),
        ("ULong", "0uL"),
        ("kotlin.Int", "0"),
    ] {
        let source = format!("fun f(x: {ty}) = «x / {divisor}»");
        Project::new(&[UNSIGNED], &source).expect(KDivisionByZero);
    }
}

/// A `div` another class declares may do anything with a zero, and so may a
/// class that only shares a number type's name.
#[test]
fn a_dividend_of_another_type_reports_nothing() {
    for source in [
        "class Money { operator fun div(n: Int) = n }\nfun f(x: Money) = x / 0",
        "class Int { operator fun div(n: kotlin.Int) = n }\nfun f(x: Int) = x / 0",
        "fun f(x: kotlin.Fraction) = x / 0",
        "class Box { class Int { operator fun div(n: kotlin.Int) = n } }\n\
         fun f(x: Box.Int) = x / 0",
        "operator fun String.div(n: Int) = n\nfun f(x: String) = x / 0",
        "operator fun Boolean.div(n: Int) = n\nfun f(x: Boolean) = x / 0",
        "operator fun Char.div(n: Int) = n\nfun f(x: Char) = x / 0",
        "operator fun <T> T.div(n: Int) = n\nfun <T> f(x: T) = x / 0",
        // Nothing is known about what `missing` is.
        "fun f() = missing / 0",
        "fun f(x: Missing) = x / 0",
    ] {
        Project::new(&[UNSIGNED], source).expect(KDivisionByZero);
    }
}

#[test]
fn only_division_reports_a_zero_operand() {
    for source in [
        "fun f(x: Int) = x % 0",
        "fun f(x: Int) = x.rem(0)",
        "fun f(x: Int) = x * 0",
        "fun f(x: Int) = 0 / x",
        "fun f(x: Int) = x.mod(0)",
        "fun f(x: Int) { var n = x; n %= 0 }",
        "fun f(x: Int) { var n = x; n -= 0 }",
        // No call of one argument.
        "fun f(x: Int) = x.div()",
        "fun f(x: Int) = x.div(0, 0)",
    ] {
        Project::new(&[], source).expect(KDivisionByZero);
    }
}

/// The report covers the whole expression: an assignment, a call, or a safe
/// call from its receiver on, and not the parentheses around it.
#[test]
fn a_division_is_reported_over_its_whole_expression() {
    for source in [
        "fun f(x: Int) { var n = x; «n /= 0» }",
        "fun f(x: Int) = «x.div(0)»",
        "fun f(x: Int) = «x . div ( -0 )»",
        "fun f(x: Int?) = «x?.div(0)»",
        "fun f(x: Int) = 2 * («x / 0»)",
        "fun f(x: Int) = «(x / 2) / 0»",
        "fun f(x: Int) = ««x / 0» / 0»",
        "class C { var n = 1; fun f() { «this.n /= 0» } }",
    ] {
        Project::new(&[], source).expect(KDivisionByZero);
    }
}

/// `div` written with no receiver counts when it is a number's own.
#[test]
fn an_implicit_receiver_counts_by_the_function_called() {
    for source in [
        "fun f() = with(1) { «div(0)» }",
        "fun f() = with(1) { div(2) }",
        "fun div(n: Int) = n\nfun f() = div(0)",
        "class Money { fun div(n: Int) = n; fun f() = div(0) }",
        "fun f() = div(0)",
        "class Money(val div: (Int) -> Int) { fun f() = div(0) }",
    ] {
        let int = "package kotlin\nclass Int { operator fun div(other: Int): Int = this }";
        Project::new(&[int, SCOPE_FUNCTIONS], source).expect(KDivisionByZero);
    }
}

#[test]
fn every_body_of_a_file_is_checked() {
    Project::new(
        &[],
        "\
val top = «1 / 0»
class C(val p: Int = «1 / 0») {
    val member = «1 / 0»
    val read: Int get() = «1 / 0»
    init { «2 / 0» }
    constructor() : this(«3 / 0»)
    companion object { fun f() = «1 / 0» }
}
fun f(x: Int = «1 / 0») {
    val run = { «4 / 0» }
    class Local { fun g() = «5 / 0» }
    val literal = object { fun h() = «6 / 0» }
}
",
    )
    .expect(KDivisionByZero);
}

/// The result follows the text, and nothing else of the file changes it.
#[test]
fn editing_a_literal_divisor_updates_the_report() {
    let mut project = Project::new(&[], "fun f() = «1 / 0»\nfun g() = 1");
    project.expect(KDivisionByZero);
    for marked in [
        "fun f() = 1 / 1\nfun g() = 1",
        "fun f() = «1 / 0»\nfun g() = 1",
        "fun f() = 1 / 1\nfun g() = «1 / 0»",
    ] {
        project.edit(marked);
        project.expect(KDivisionByZero);
    }
}

/// A table of ranges, each with whether it has no element, compared as the
/// operand's own type compares.
fn assert_ranges(cases: &[(&str, bool)]) {
    for &(range, empty) in cases {
        let source = if empty {
            format!("fun f(n: Int) {{ «{range}» }}")
        } else {
            format!("fun f(n: Int) {{ {range} }}")
        };
        Project::new(&[], &source)
            .options(EXPERIMENTAL)
            .expect(KEmptyRange);
    }
}

#[test]
fn a_closed_range_is_empty_when_its_start_exceeds_its_end() {
    assert_ranges(&[
        ("2..1", true),
        ("1..1", false),
        ("1..2", false),
        ("1.rangeTo(0)", true),
        ("0.rangeTo(0)", false),
        ("5L..-1", true),
        ("-1..5L", false),
        ("-1..-2", true),
        ("-2..-1", false),
        ("0..-0", false),
        ("10..+1", true),
        ("'b'..'a'", true),
        ("'a'..'a'", false),
        ("0.02..0.01", true),
        ("0.01..0.02", false),
        ("0.02f..0.01f", true),
        ("0.01f..0.02f", false),
        ("2u..1u", true),
        ("1u..2u", false),
        // The unsigned literal is past the range of `Long`.
        ("18446744073709551615uL..1uL", true),
        ("1uL..18446744073709551615uL", false),
    ]);
}

#[test]
fn an_open_range_is_empty_when_its_start_reaches_its_end() {
    assert_ranges(&[
        ("2..<1", true),
        ("1..<1", true),
        ("1..<2", false),
        ("1.rangeUntil(1)", true),
        ("1 until 1", true),
        ("2 until 1", true),
        ("1 until 2", false),
        ("'a' until 'a'", true),
        ("'a' until 'b'", false),
        ("0.0..<0.0", true),
        ("0.0..<0.1", false),
    ]);
}

#[test]
fn a_descending_range_is_empty_when_its_start_is_below_its_end() {
    assert_ranges(&[
        ("1 downTo 2", true),
        ("-3 downTo 4", true),
        ("2 downTo 2", false),
        ("2 downTo 1", false),
        ("'a' downTo 'b'", true),
        ("'b' downTo 'a'", false),
        ("1.downTo(2)", true),
    ]);
}

/// kotlinc compares two literals of one type and nothing else.
#[test]
fn bounds_that_are_no_literals_of_one_type_report_nothing() {
    assert_ranges(&[
        ("n..1", false),
        ("2..n", false),
        ("2..1.0", false),
        ("2.0..1", false),
        ("2.0f..1.0", false),
        ("'b'..1", false),
        ("-1.0..-2.0", false),
        ("\"b\"..\"a\"", false),
        ("true..false", false),
        ("2 step 1", false),
        ("2.rangeTo()", false),
        ("2.rangeTo(1, 0)", false),
        ("rangeTo(1)", false),
        ("n?.rangeTo(1)", false),
        ("2.coerceAtLeast(1)", false),
    ]);
}

/// The rule reads the callee's name alone, as kotlinc's does.
#[test]
fn a_range_function_a_program_declares_is_read_by_its_name() {
    Project::new(
        &[],
        "\
infix fun Int.downTo(other: Int): Int = other
infix fun Int.upTo(other: Int): Int = other
fun f() { «1 downTo 5»; 5 upTo 1 }
",
    )
    .options(EXPERIMENTAL)
    .expect(KEmptyRange);
}

#[test]
fn an_empty_range_is_reported_inside_what_uses_it() {
    Project::new(
        &[],
        "fun f(n: Int) { for (i in «10..1») {}; if (n in «3..<3») {}; «2?.rangeTo(1)» }",
    )
    .options(EXPERIMENTAL)
    .expect(KEmptyRange);
}

/// The reference kotlinc reports an empty range only with its experimental
/// checkers, so without the option the check doesn't run.
#[test]
fn an_empty_range_is_reported_only_under_the_experimental_checkers() {
    let mut project = Project::new(&[], "fun f() = 2..1");
    project.expect(KEmptyRange);
    project.set_options(&["-Wextra"]);
    project.expect(KEmptyRange);
    project.set_options(EXPERIMENTAL);
    assert_eq!(project.findings(KEmptyRange).len(), 1);
}

/// `Char.isWhitespace` holds for the control and separator characters the
/// JVM calls whitespace and for the spaces it leaves out, and not for U+0085.
#[test]
fn a_margin_prefix_is_blank_by_kotlins_whitespace() {
    for (prefix, blank) in [
        ("", true),
        (" ", true),
        ("   ", true),
        ("\\t", true),
        ("\\n\\r", true),
        ("\\u000B", true),
        ("\\u000C", true),
        ("\\u001C", true),
        ("\\u001F", true),
        ("\\u00A0", true),
        ("\\u1680", true),
        ("\\u2000\\u200A", true),
        ("\\u2028\\u2029", true),
        ("\\u202F", true),
        ("\\u205F", true),
        ("\\u3000", true),
        ("\\u001B", false),
        ("\\u0085", false),
        ("\\u200B", false),
        ("\\u180E", false),
        ("|", false),
        (" |", false),
        ("> ", false),
    ] {
        let call = format!("s.trimMargin(\"{prefix}\")");
        let source = if blank {
            format!("fun f(s: String) = «{call}»")
        } else {
            format!("fun f(s: String) = {call}")
        };
        Project::new(&[TEXT], &source).expect(KTrimMarginBlankPrefix);
    }
}

#[test]
fn a_blank_margin_prefix_is_found_however_the_call_is_written() {
    for source in [
        "fun f(s: String?) = «s?.trimMargin(\" \")»",
        "fun f(s: String) = with(s) { «trimMargin(\" \")» }",
        "fun String.f() = «trimMargin(\" \")»",
        "fun f(s: String) = «s.trimMargin(marginPrefix = \" \")»",
        "fun f(s: String) = «s.trimMargin(\"\"\"\n\n\"\"\")»",
        "fun f() = «\"|a\".trimMargin(\"\")».length",
    ] {
        let string = "package kotlin\nclass String";
        Project::new(&[string, TEXT, SCOPE_FUNCTIONS], source).expect(KTrimMarginBlankPrefix);
    }
}

#[test]
fn a_prefix_that_is_no_string_literal_reports_nothing() {
    for call in [
        "s.trimMargin()",
        "s.trimMargin(s)",
        "s.trimMargin(BLANK)",
        "s.trimMargin(\"$s\")",
        "s.trimMargin(\" $s\")",
        "s.trimMargin(\" \" + \" \")",
        "s.trimMargin(1)",
        "s.trimMargin(\" \", \" \")",
        "s.trimIndent()",
        "s.trimMargin",
    ] {
        let source = format!("const val BLANK = \" \"\nfun f(s: String) {{ {call} }}");
        Project::new(&[TEXT], &source).expect(KTrimMarginBlankPrefix);
    }
}

/// Only the function of `kotlin.text` reads its argument as a margin prefix.
#[test]
fn a_trim_margin_of_another_package_reports_nothing() {
    for source in [
        "package app\nfun String.trimMargin(p: String) = p\nfun f(s: String) = s.trimMargin(\" \")",
        "package app\nclass Text { fun trimMargin(p: String) = p }\n\
         fun f(s: Text) = s.trimMargin(\" \")",
        "package app\nclass Text(val trimMargin: (String) -> Int)\n\
         fun f(s: Text) = s.trimMargin(\" \")",
    ] {
        Project::new(&[TEXT], source).expect(KTrimMarginBlankPrefix);
    }
}
