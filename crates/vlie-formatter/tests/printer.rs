// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Direct integration tests for the language-agnostic Wadler-Lindig printer
//! and [`vlie_formatter::ir`] primitives (`REQ-8207`, `REQ-8217`).

use text_size::TextRange;
use vlie_formatter::ir::{
    FormatElement, best_fitting, empty_line, expand_group, group, hard_line, indent, line_suffix,
    line_suffix_boundary, list, soft_line, soft_line_or_space, source_text, space, static_text,
    verbatim,
};
use vlie_formatter::printer::print;
use vlie_formatter::{FormatOptions, IndentStyle, SourceMapEntry};

fn options(line_width: u16) -> FormatOptions {
    FormatOptions {
        indent_style: IndentStyle::Spaces,
        indent_width: 4,
        line_width,
        ..FormatOptions::default()
    }
}

/// REQ-8207: a group prints flat while within line width and switches to break
/// mode once its flat width exceeds the remaining line width.
#[test]
fn group_breaks_when_exceeding_line_width() {
    let doc = group(list(vec![
        static_text("call("),
        indent(list(vec![
            soft_line(),
            static_text("alpha,"),
            soft_line_or_space(),
            static_text("beta"),
        ])),
        soft_line(),
        static_text(")"),
    ]));

    assert_eq!(print(&doc, &options(20)).code, "call(alpha, beta)");
    assert_eq!(
        print(&doc, &options(15)).code,
        "call(\n    alpha,\n    beta\n)"
    );
}

/// REQ-8217: BestFitting tries variants from most flat to least flat and prints
/// the first one that fits, falling back to the last variant.
#[test]
fn best_fitting_picks_flattest_fitting_variant() {
    let doc = best_fitting(vec![
        static_text("fn(alpha, beta, gamma)"),
        list(vec![
            static_text("fn(alpha, beta,"),
            indent(list(vec![hard_line(), static_text("gamma)")])),
        ]),
        list(vec![
            static_text("fn("),
            indent(list(vec![
                hard_line(),
                static_text("alpha,"),
                hard_line(),
                static_text("beta,"),
                hard_line(),
                static_text("gamma"),
            ])),
            hard_line(),
            static_text(")"),
        ]),
    ]);

    assert_eq!(print(&doc, &options(30)).code, "fn(alpha, beta, gamma)");
    assert_eq!(
        print(&doc, &options(18)).code,
        "fn(alpha, beta,\n    gamma)"
    );
    assert_eq!(
        print(&doc, &options(10)).code,
        "fn(\n    alpha,\n    beta,\n    gamma\n)"
    );
}

/// LineSuffix content flushes immediately before the next hard or empty break
/// (and at EOF) without displacing punctuation printed after it.
#[test]
fn line_suffix_flushes_before_next_hard_break_and_eof() {
    let doc = list(vec![
        static_text("first"),
        line_suffix(list(vec![space(), static_text("// trailing 1")])),
        static_text(";"),
        hard_line(),
        static_text("second"),
        line_suffix(list(vec![space(), static_text("// trailing 2")])),
        static_text(";"),
    ]);

    assert_eq!(
        print(&doc, &options(80)).code,
        "first; // trailing 1\nsecond; // trailing 2"
    );
}

#[test]
fn queued_line_suffixes_keep_their_own_lines_at_breaks_and_eof() {
    let pair = list(vec![
        static_text("a"),
        line_suffix(list(vec![space(), static_text("// first")])),
        static_text(","),
        line_suffix(list(vec![space(), static_text("// second")])),
    ]);
    let doc = indent(list(vec![pair.clone(), hard_line(), pair]));
    assert_eq!(
        print(&doc, &options(80)).code,
        "a, // first\n    // second\n    a, // first\n    // second"
    );
}

#[test]
fn best_fitting_measures_suffix_width_at_each_flush() {
    let suffix = line_suffix(list(vec![space(), static_text("//ok")]));
    for (end, ending) in [
        (list(vec![hard_line(), static_text("x")]), "\nx"),
        (list(vec![line_suffix_boundary(), static_text("x")]), "\nx"),
        (list(vec![]), ""),
    ] {
        let variant = |separator| {
            list(vec![
                static_text("ab"),
                separator,
                static_text("cd"),
                suffix.clone(),
                end.clone(),
            ])
        };
        let doc = best_fitting(vec![variant(space()), variant(hard_line())]);
        assert_eq!(
            print(&doc, &options(8)).code,
            format!("ab\ncd //ok{ending}")
        );
        assert_eq!(
            print(&doc, &options(10)).code,
            format!("ab cd //ok{ending}")
        );
    }
}

#[test]
fn best_fitting_counts_a_suffix_in_the_same_line_continuation() {
    let doc = list(vec![
        best_fitting(vec![
            static_text("ab cd"),
            list(vec![static_text("ab"), hard_line(), static_text("cd")]),
        ]),
        line_suffix(list(vec![space(), static_text("//ok")])),
        hard_line(),
    ]);
    assert_eq!(print(&doc, &options(8)).code, "ab\ncd //ok\n");
    assert_eq!(print(&doc, &options(10)).code, "ab cd //ok\n");
}

#[test]
fn best_fitting_rejects_text_that_would_overtake_a_line_suffix() {
    let open = list(vec![
        static_text("("),
        line_suffix(list(vec![space(), static_text("// here")])),
    ]);
    let doc = best_fitting(vec![
        list(vec![open.clone(), static_text("x)")]),
        list(vec![
            open,
            indent(list(vec![hard_line(), static_text("x")])),
            hard_line(),
            static_text(")"),
        ]),
    ]);
    assert_eq!(print(&doc, &options(80)).code, "( // here\n    x\n)");
}

#[test]
fn best_fitting_accounts_for_a_suffix_queued_before_the_choice() {
    let doc = list(vec![
        static_text("("),
        line_suffix(list(vec![space(), static_text("// here")])),
        best_fitting(vec![
            static_text("x)"),
            list(vec![line_suffix_boundary(), static_text("x)")]),
            list(vec![
                hard_line(),
                static_text("x"),
                hard_line(),
                static_text(")"),
            ]),
        ]),
    ]);
    assert_eq!(print(&doc, &options(80)).code, "( // here\nx)");
}

/// LineSuffixBoundary flushes queued suffixes onto their line before the next
/// token and does nothing when no suffix is queued.
#[test]
fn line_suffix_boundary_flushes_only_when_suffix_is_pending() {
    let with_comment = list(vec![
        static_text("public"),
        line_suffix(list(vec![space(), static_text("// comment")])),
        line_suffix_boundary(),
        space(),
        static_text("class A {}"),
    ]);
    assert_eq!(
        print(&with_comment, &options(80)).code,
        "public // comment\nclass A {}"
    );

    let without_comment = list(vec![
        static_text("public"),
        line_suffix_boundary(),
        space(),
        static_text("class A {}"),
    ]);
    assert_eq!(
        print(&without_comment, &options(80)).code,
        "public class A {}"
    );
}

/// A group containing a LineSuffix breaks so tokens after the comment stay on
/// the following line instead of being swallowed by a line comment.
#[test]
fn line_suffix_inside_group_forces_group_to_break() {
    let doc = group(list(vec![
        static_text("call("),
        indent(list(vec![
            soft_line(),
            static_text("a"),
            line_suffix(list(vec![space(), static_text("// comment")])),
            static_text(","),
            soft_line_or_space(),
            static_text("b"),
        ])),
        soft_line(),
        static_text(")"),
    ]));

    assert_eq!(
        print(&doc, &options(120)).code,
        "call(\n    a, // comment\n    b\n)"
    );
}

#[test]
fn empty_line_emits_single_blank_line_with_no_trailing_spaces() {
    let doc = list(vec![
        static_text("{"),
        indent(list(vec![
            hard_line(),
            static_text("a;"),
            empty_line(),
            static_text("b;"),
        ])),
        hard_line(),
        static_text("}"),
        hard_line(),
    ]);

    assert_eq!(print(&doc, &options(80)).code, "{\n    a;\n\n    b;\n}\n");
}

#[test]
fn tabs_indent_style_emits_tabs() {
    let opts = FormatOptions {
        indent_style: IndentStyle::Tabs,
        indent_width: 4,
        line_width: 80,
        ..FormatOptions::default()
    };
    let doc = expand_group(list(vec![
        static_text("{"),
        indent(list(vec![hard_line(), static_text("x;")])),
        hard_line(),
        static_text("}"),
    ]));

    assert_eq!(print(&doc, &opts).code, "{\n\tx;\n}");
}

#[test]
fn verbatim_and_source_text_populate_source_map() {
    let doc = list(vec![
        source_text("foo", TextRange::new(0.into(), 3.into())),
        space(),
        verbatim("a  +  \n  b", TextRange::new(10.into(), 20.into())),
    ]);

    let printed = print(&doc, &options(80));
    assert_eq!(printed.code, "foo a  +  \n  b");
    assert!(printed.source_map.contains(&SourceMapEntry {
        source_offset: 0.into(),
        output_offset: 0.into(),
    }));
    assert!(printed.source_map.contains(&SourceMapEntry {
        source_offset: 10.into(),
        output_offset: 4.into(),
    }));
    assert!(printed.source_map.contains(&SourceMapEntry {
        source_offset: 20.into(),
        output_offset: 14.into(),
    }));
}

/// A nested argument used in both layouts must share its alternatives.
/// Copying both subtrees doubles the allocation at every nesting level.
#[test]
fn nested_layouts_share_their_alternatives() {
    let argument = best_fitting(vec![static_text("x"), static_text("y")]);
    let layouts = best_fitting(vec![argument.clone(), argument]);
    let FormatElement::BestFitting(outer) = &layouts else {
        panic!("missing outer layouts");
    };
    let [FormatElement::BestFitting(a), FormatElement::BestFitting(b)] = outer.as_ref() else {
        panic!("missing argument alternatives");
    };
    assert_eq!(a.as_ptr(), b.as_ptr());
}

/// Deeply nested IR trees must print iteratively without stack overflow.
#[test]
fn deeply_nested_ir_does_not_overflow_stack() {
    let mut doc = static_text("leaf");
    for _ in 0..4_000 {
        doc = group(indent(doc));
    }
    assert_eq!(print(&doc, &options(120)).code, "leaf");
}
