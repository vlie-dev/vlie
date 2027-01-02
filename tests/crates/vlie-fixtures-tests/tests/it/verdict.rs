// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public API unit and property tests for `Verdict`, `VerdictDiagnostic`,
//! `fixture_header_line`, `kotlin_fixture_option`, and `javac_column_offset`
//! (`verdict.rs`).

use proptest::prelude::*;
use vlie_fixtures::{
    Verdict, VerdictDiagnostic, fixture_header_line, javac_column_offset, kotlin_fixture_option,
};

#[test]
fn verdict_renders_and_parses_accept_and_reject_with_all_optional_parts() {
    let accept = Verdict {
        compiler: "kotlinc".into(),
        version: "2.5.0".into(),
        accepts: true,
        source_hash: "fedcba9876543210".into(),
        diagnostics: Vec::new(),
    };
    let rendered = accept.render();
    assert_eq!(rendered, "kotlinc 2.5.0 accept h=fedcba9876543210");
    assert_eq!(Verdict::parse(&rendered), Ok(accept));

    let reject = Verdict {
        compiler: "javac".into(),
        version: "25.0.5".into(),
        accepts: false,
        source_hash: "0123456789abcdef".into(),
        diagnostics: vec![
            VerdictDiagnostic {
                line: 0,
                column: 0,
                key: "compiler.warn.option.obsolete.source".into(),
                fragment: None,
                kind: None,
            },
            VerdictDiagnostic {
                line: 1,
                column: 30,
                key: "compiler.err.prob.found.req".into(),
                fragment: Some("compiler.misc.inconvertible.types".into()),
                kind: None,
            },
            VerdictDiagnostic {
                line: 2,
                column: 7,
                key: "compiler.err.cant.apply.symbols".into(),
                fragment: None,
                kind: Some("kindname.method".into()),
            },
            VerdictDiagnostic {
                line: 3,
                column: 12,
                key: "compiler.err.cant.resolve.location".into(),
                fragment: Some("compiler.misc.location".into()),
                kind: Some("kindname.variable".into()),
            },
        ],
    };
    let line = reject.render();
    assert_eq!(
        line,
        "javac 25.0.5 reject h=0123456789abcdef \
         compiler.warn.option.obsolete.source@0:0 \
         compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@1:30 \
         compiler.err.cant.apply.symbols(-,kindname.method)@2:7 \
         compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@3:12"
    );
    assert_eq!(Verdict::parse(&line), Ok(reject));
}

#[test]
fn verdict_parse_accepts_dash_dash_tuple_as_absent_fragment_and_kind() {
    let parsed = Verdict::parse("javac 25 accept h=aa compiler.err.x(-,-)@4:8").unwrap();
    assert_eq!(
        parsed.diagnostics,
        vec![VerdictDiagnostic {
            line: 4,
            column: 8,
            key: "compiler.err.x".into(),
            fragment: None,
            kind: None,
        }]
    );
    // Re-rendering omits `(-,-)` cleanly.
    assert_eq!(parsed.render(), "javac 25 accept h=aa compiler.err.x@4:8");
}

#[test]
fn verdict_parse_rejects_missing_or_malformed_fields_and_entries() {
    for value in [
        "",
        "   ",
        "javac",
        "javac 25.0.5",
        "javac 25.0.5 accept",
        "javac 25.0.5 maybe h=00",
        "javac 25.0.5 ACCEPT h=00",
        "javac 25.0.5 accept 00",
        "javac 25.0.5 accept h=",
        "javac 25.0.5 reject h=00 compiler.err.x",
        "javac 25.0.5 reject h=00 compiler.err.x@1",
        "javac 25.0.5 reject h=00 compiler.err.x@a:2",
        "javac 25.0.5 reject h=00 compiler.err.x@1:b",
        "javac 25.0.5 reject h=00 compiler.err.x@-1:2",
        "javac 25.0.5 reject h=00 @1:2",
        "javac 25.0.5 reject h=00 (a,b)@1:2",
        "javac 25.0.5 reject h=00 compiler.err.x(a)@1:2",
        "javac 25.0.5 reject h=00 compiler.err.x(a,b@1:2",
        "javac 25.0.5 reject h=00 compiler.err.x(,)@1:2",
        "javac 25.0.5 reject h=00 compiler.err.x(a,)@1:2",
        "javac 25.0.5 reject h=00 compiler.err.x(,b)@1:2",
        "javac 25.0.5 reject h=00 compiler.err.x(a,b,c)@1:2",
        "javac 25.0.5 reject h=00 compiler.err.x@+1:2",
        "javac 25.0.5 reject h=00 compiler.err.x@1:+2",
    ] {
        assert!(Verdict::parse(value).is_err(), "accepted {value:?}");
    }
}

#[test]
fn verdict_diagnostic_ordering_sorts_by_line_column_key_fragment_kind() {
    let mut items = [
        VerdictDiagnostic {
            line: 2,
            column: 1,
            key: "a".into(),
            fragment: None,
            kind: None,
        },
        VerdictDiagnostic {
            line: 1,
            column: 5,
            key: "b".into(),
            fragment: None,
            kind: None,
        },
        VerdictDiagnostic {
            line: 1,
            column: 5,
            key: "a".into(),
            fragment: Some("z".into()),
            kind: None,
        },
        VerdictDiagnostic {
            line: 1,
            column: 5,
            key: "a".into(),
            fragment: None,
            kind: None,
        },
    ];
    items.sort();
    assert_eq!(
        items
            .iter()
            .map(|d| (d.line, d.column, d.key.as_str(), d.fragment.as_deref()))
            .collect::<Vec<_>>(),
        vec![
            (1, 5, "a", None),
            (1, 5, "a", Some("z")),
            (1, 5, "b", None),
            (2, 1, "a", None),
        ]
    );
}

#[test]
fn fixture_header_line_trims_key_and_value_and_rejects_non_headers() {
    for (line, expected) in [
        ("//! release: 21", Some(("release", "21"))),
        ("//!release:21", Some(("release", "21"))),
        (
            "//!  options :  -Xlint:all  ",
            Some(("options", "-Xlint:all")),
        ),
        ("//! from: a:b:c\n", Some(("from", "a:b:c"))),
        ("//! empty:", Some(("empty", ""))),
        ("//! no-colon", None),
        ("// not a header: x", None),
        (" //! leading-space: x", None),
        ("", None),
    ] {
        assert_eq!(fixture_header_line(line), expected, "line: {line:?}");
    }
}

#[test]
fn kotlin_fixture_option_recognizes_every_supported_flag_and_rejects_javac_flags() {
    for kotlin_opt in [
        "-XXLanguage:+ContextParameters",
        "-XXLanguage:-MultiDollarInterpolation",
        "-Xcontext-parameters",
        "-Wextra",
        "-Xuse-fir-experimental-checkers",
        "-Xreport-all-warnings",
        "-Xreturn-value-checker=full",
        "-opt-in=kotlin.RequiresOptIn",
        "-Xopt-in=pkg.Experimental",
        "-Xjsr305=strict",
        "-Xjsr305-annotations=warn",
        "-Xjspecify-annotations=strict",
        "-Xnullability-annotations=@org.jspecify.annotations:strict",
        "-P=plugin:org.jetbrains.kotlin.allopen:annotation=com.example.Open",
    ] {
        assert!(
            kotlin_fixture_option(&[kotlin_opt]).is_some(),
            "should recognize Kotlin option: {kotlin_opt:?}"
        );
    }

    for (flag, value) in [
        ("-XXLanguage", "+ContextParameters"),
        ("-Xreturn-value-checker", "full"),
        ("-opt-in", "kotlin.RequiresOptIn"),
        ("-Xjsr305", "strict"),
        (
            "-P",
            "plugin:org.jetbrains.kotlin.assignment:annotation=com.example.Value",
        ),
    ] {
        let words = [flag, value, "-Werror"];
        let (argument, consumed) = kotlin_fixture_option(&words).unwrap();
        assert_eq!(argument.flag, flag);
        assert_eq!(argument.value, Some(value));
        assert_eq!(consumed, 2);
    }

    // A Kotlin argument with a missing value still belongs to Kotlin.
    for flag in ["-P", "-Xreturn-value-checker", "-opt-in", "-Xjsr305"] {
        let words = [flag];
        let (argument, consumed) = kotlin_fixture_option(&words).unwrap();
        assert_eq!(argument.flag, flag);
        assert_eq!(argument.value, None);
        assert_eq!(consumed, 1);
    }

    for non_kotlin in [
        "",
        "-Xlint:all",
        "-Werror",
        "--enable-preview",
        "--add-modules",
        "-encoding",
        "-Pplugin:foo",
        "plugin:org.jetbrains.kotlin.assignment:annotation=com.example.Value",
        "plugin:other:annotation=x",
    ] {
        assert!(
            kotlin_fixture_option(&[non_kotlin]).is_none(),
            "should not classify as Kotlin option: {non_kotlin:?}"
        );
    }
}

#[test]
fn javac_column_offset_handles_tabs_bmp_supplementary_and_boundary_columns() {
    // Column 0 and 1 both map to offset 0; empty line always returns 0.
    assert_eq!(javac_column_offset("", 0), 0);
    assert_eq!(javac_column_offset("", 1), 0);
    assert_eq!(javac_column_offset("", 99), 0);
    assert_eq!(javac_column_offset("abc", 0), 0);
    assert_eq!(javac_column_offset("abc", 1), 0);
    assert_eq!(javac_column_offset("abc", 2), 1);
    assert_eq!(javac_column_offset("abc", 4), 3);
    assert_eq!(javac_column_offset("abc", 100), 3);

    // Tab stops advance to the next multiple of 8 + 1 (1->9, 8->9, 9->17).
    assert_eq!(javac_column_offset("é\t中\tx", 9), "é\t".len());
    assert_eq!(javac_column_offset("é\t中\tx", 17), "é\t中\t".len());
    assert_eq!(javac_column_offset("é\t中\tx", 18), "é\t中\tx".len());
    assert_eq!(javac_column_offset("1234567\tx", 9), "1234567\t".len());
    assert_eq!(javac_column_offset("12345678\tx", 17), "12345678\t".len());
    // A column falling inside a tab expansion stops at the char after the tab.
    assert_eq!(javac_column_offset("\tx", 5), "\t".len());

    // Supplementary (non-BMP) characters consume 2 UTF-16 code units.
    for (prefix, column) in [
        ("/*😀*/\tint ", 13),
        ("f(\"😀😀\", ", 11),
        ("\tf(\"😀😀\", ", 19),
        ("123456😀\t", 17),
    ] {
        let line = format!("{prefix}y");
        assert_eq!(
            javac_column_offset(&line, column),
            prefix.len(),
            "prefix: {prefix:?}"
        );
        assert_eq!(
            javac_column_offset(&line, column + 1),
            line.len(),
            "prefix: {prefix:?}"
        );
    }
    // Column landing on the low surrogate of a 4-byte character lands on the next char.
    let emoji = "😀x";
    assert_eq!(javac_column_offset(emoji, 1), 0);
    assert_eq!(javac_column_offset(emoji, 2), "😀".len());
    assert_eq!(javac_column_offset(emoji, 3), "😀".len());
}

proptest! {
    #[test]
    fn verdict_render_then_parse_is_identity(
        compiler in "[a-z]{3,10}",
        version in "[0-9]+\\.[0-9]+\\.[0-9]+",
        accepts in any::<bool>(),
        source_hash in "[0-9a-f]{16}",
        diagnostics in prop::collection::vec(
            (
                0usize..500,
                0usize..200,
                "[a-z]+(\\.[a-z0-9_]+){1,4}",
                prop::option::of("[a-z]+(\\.[a-z0-9_]+){1,3}"),
                prop::option::of("[a-z]+(\\.[a-z0-9_]+){1,2}"),
            ),
            0..=6,
        ),
    ) {
        let verdict = Verdict {
            compiler,
            version,
            accepts,
            source_hash,
            diagnostics: diagnostics
                .into_iter()
                .map(|(line, column, key, fragment, kind)| VerdictDiagnostic {
                    line,
                    column,
                    key,
                    fragment,
                    kind,
                })
                .collect(),
        };
        let rendered = verdict.render();
        prop_assert_eq!(Verdict::parse(&rendered), Ok(verdict));
    }

    #[test]
    fn javac_column_offset_is_always_monotonic_and_a_utf8_boundary(
        line in "([a-z\t é中😀]){0,32}",
        col_a in 0usize..80,
        col_b in 0usize..80,
    ) {
        let (lo, hi) = if col_a <= col_b { (col_a, col_b) } else { (col_b, col_a) };
        let off_lo = javac_column_offset(&line, lo);
        let off_hi = javac_column_offset(&line, hi);
        prop_assert!(off_lo <= off_hi);
        prop_assert!(off_hi <= line.len());
        prop_assert!(line.is_char_boundary(off_lo));
        prop_assert!(line.is_char_boundary(off_hi));
    }
}
