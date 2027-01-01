// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Direct integration tests for the language-agnostic Wadler-Lindig printer
//! and [`vlie_formatter::ir`] primitives (`REQ-8207`, `REQ-8217`).

use text_size::{TextRange, TextSize};
use vlie_formatter::ir::{
    FormatElement, best_fitting, empty_line, expand_group, group, hard_line, indent, inline_suffix,
    line_suffix, line_suffix_boundary, list, no_break, soft_line, soft_line_or_space, source_text,
    space, verbatim,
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

/// Source text that touches the texts beside it, so the printer keeps none of
/// them apart.
fn joined_text(text: &str) -> FormatElement {
    source_text(text, TextRange::empty(0.into()))
}

/// REQ-8207: a group prints flat while within line width and switches to break
/// mode once its flat width exceeds the remaining line width.
#[test]
fn group_breaks_when_exceeding_line_width() {
    let doc = group(list(vec![
        joined_text("call("),
        indent(list(vec![
            soft_line(),
            joined_text("alpha,"),
            soft_line_or_space(),
            joined_text("beta"),
        ])),
        soft_line(),
        joined_text(")"),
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
        joined_text("fn(alpha, beta, gamma)"),
        list(vec![
            joined_text("fn(alpha, beta,"),
            indent(list(vec![hard_line(), joined_text("gamma)")])),
        ]),
        list(vec![
            joined_text("fn("),
            indent(list(vec![
                hard_line(),
                joined_text("alpha,"),
                hard_line(),
                joined_text("beta,"),
                hard_line(),
                joined_text("gamma"),
            ])),
            hard_line(),
            joined_text(")"),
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
        joined_text("first"),
        line_suffix(list(vec![space(), joined_text("// trailing 1")])),
        joined_text(";"),
        hard_line(),
        joined_text("second"),
        line_suffix(list(vec![space(), joined_text("// trailing 2")])),
        joined_text(";"),
    ]);

    assert_eq!(
        print(&doc, &options(80)).code,
        "first; // trailing 1\nsecond; // trailing 2"
    );
}

#[test]
fn queued_line_suffixes_keep_their_own_lines_at_breaks_and_eof() {
    let pair = list(vec![
        joined_text("a"),
        line_suffix(list(vec![space(), joined_text("// first")])),
        joined_text(","),
        line_suffix(list(vec![space(), joined_text("// second")])),
    ]);
    let doc = indent(list(vec![pair.clone(), hard_line(), pair]));
    assert_eq!(
        print(&doc, &options(80)).code,
        "a, // first\n    // second\n    a, // first\n    // second"
    );
}

#[test]
fn best_fitting_measures_suffix_width_at_each_flush() {
    let suffix = line_suffix(list(vec![space(), joined_text("//ok")]));
    for (end, ending) in [
        (list(vec![hard_line(), joined_text("x")]), "\nx"),
        (list(vec![line_suffix_boundary(), joined_text("x")]), "\nx"),
        (list(vec![]), ""),
    ] {
        let variant = |separator| {
            list(vec![
                joined_text("ab"),
                separator,
                joined_text("cd"),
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
            joined_text("ab cd"),
            list(vec![joined_text("ab"), hard_line(), joined_text("cd")]),
        ]),
        line_suffix(list(vec![space(), joined_text("//ok")])),
        hard_line(),
    ]);
    assert_eq!(print(&doc, &options(8)).code, "ab\ncd //ok\n");
    assert_eq!(print(&doc, &options(10)).code, "ab cd //ok\n");
}

#[test]
fn best_fitting_rejects_text_that_would_overtake_a_line_suffix() {
    let open = list(vec![
        joined_text("("),
        line_suffix(list(vec![space(), joined_text("// here")])),
    ]);
    let doc = best_fitting(vec![
        list(vec![open.clone(), joined_text("x)")]),
        list(vec![
            open,
            indent(list(vec![hard_line(), joined_text("x")])),
            hard_line(),
            joined_text(")"),
        ]),
    ]);
    assert_eq!(print(&doc, &options(80)).code, "( // here\n    x\n)");
}

#[test]
fn best_fitting_accounts_for_a_suffix_queued_before_the_choice() {
    let doc = list(vec![
        joined_text("("),
        line_suffix(list(vec![space(), joined_text("// here")])),
        best_fitting(vec![
            joined_text("x)"),
            list(vec![line_suffix_boundary(), joined_text("x)")]),
            list(vec![
                hard_line(),
                joined_text("x"),
                hard_line(),
                joined_text(")"),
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
        joined_text("public"),
        line_suffix(list(vec![space(), joined_text("// comment")])),
        line_suffix_boundary(),
        space(),
        joined_text("class A {}"),
    ]);
    assert_eq!(
        print(&with_comment, &options(80)).code,
        "public // comment\nclass A {}"
    );

    let without_comment = list(vec![
        joined_text("public"),
        line_suffix_boundary(),
        space(),
        joined_text("class A {}"),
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
        joined_text("call("),
        indent(list(vec![
            soft_line(),
            joined_text("a"),
            line_suffix(list(vec![space(), joined_text("// comment")])),
            joined_text(","),
            soft_line_or_space(),
            joined_text("b"),
        ])),
        soft_line(),
        joined_text(")"),
    ]));

    assert_eq!(
        print(&doc, &options(120)).code,
        "call(\n    a, // comment\n    b\n)"
    );
}

/// A block comment at the end of a line takes its width in the line and forces
/// no break, so the layout is the same when the comment stands inside it.
#[test]
fn an_inline_suffix_counts_in_the_line_and_forces_no_break() {
    let suffix = inline_suffix(list(vec![space(), joined_text("/*c*/")]));
    let call = group(list(vec![
        joined_text("f("),
        indent(list(vec![soft_line(), joined_text("a")])),
        soft_line(),
        joined_text(")"),
    ]));
    let doc = list(vec![call, suffix.clone(), hard_line()]);
    assert_eq!(print(&doc, &options(10)).code, "f(a) /*c*/\n");
    assert_eq!(print(&doc, &options(9)).code, "f(\n    a\n) /*c*/\n");

    // The first layout holds the comment, so it can't be the flat one. A line
    // comment would choose it, since its line has to break anyway.
    let layouts = |suffix: FormatElement| {
        best_fitting(vec![
            list(vec![
                joined_text("("),
                joined_text("a"),
                suffix.clone(),
                soft_line_or_space(),
                joined_text("b)"),
            ]),
            list(vec![
                joined_text("("),
                hard_line(),
                joined_text("a"),
                suffix,
                hard_line(),
                joined_text("b)"),
            ]),
        ])
    };
    assert_eq!(print(&layouts(suffix), &options(80)).code, "(\na /*c*/\nb)");
    let line = line_suffix(list(vec![space(), joined_text("//c")]));
    assert_eq!(print(&layouts(line), &options(80)).code, "(a //c\nb)");
}

/// A separator prints ahead of a comment queued before it, in a measured
/// layout as well.
#[test]
fn best_fitting_lets_a_separator_pass_a_line_suffix() {
    let doc = best_fitting(vec![
        list(vec![
            joined_text("(a"),
            line_suffix(list(vec![space(), joined_text("//c")])),
            joined_text(","),
            hard_line(),
            joined_text("b)"),
        ]),
        joined_text("other"),
    ]);
    assert_eq!(print(&doc, &options(80)).code, "(a, //c\nb)");
}

/// Source text of `parts` with one byte between each two in the source and
/// nothing between them in the layout.
fn apart(parts: &[&str]) -> FormatElement {
    let mut offset = 0;
    list(
        parts
            .iter()
            .map(|text| {
                let range = TextRange::at(offset.into(), TextSize::of(*text));
                offset += u32::from(range.len()) + 1;
                source_text(*text, range)
            })
            .collect(),
    )
}

/// `REQ-1420`: no layout can join two tokens that the source keeps apart.
#[test]
fn texts_that_would_join_get_a_space() {
    for (parts, expected) in [
        (&["First", "Second"][..], "First Second"),
        (&["a", "1"], "a 1"),
        (&["-", "-x"], "- -x"),
        (&["-", "--x"], "- --x"),
        (&["+", "+x"], "+ +x"),
        (&["!", "!x"], "! !x"),
        (&["1.0..", ".5"], "1.0.. .5"),
        (&["/", "*"], "/ *"),
        (&["-", ">"], "- >"),
        (&["=", ">"], "= >"),
        (&[";", ";"], "; ;"),
        (&["+", "="], "+ ="),
        (&["/", "="], "/ ="),
        (&["^", "="], "^ ="),
        (&["==", "="], "== ="),
        (&["..", "<"], ".. <"),
        (&["..", "."], ".. ."),
        (&["A", "?", ".", "b"], "A? .b"),
        (&["A", "?", ":", "b"], "A? :b"),
        (&["1", ".5"], "1 .5"),
        (&["a", ".", "5"], "a. 5"),
        (&["=", "="], "= ="),
        (&["\"a\"", "\"b\""], "\"a\" \"b\""),
        (&["return", "@a"], "return @a"),
        (&["a", "(", "b", ")"], "a(b)"),
        (&["List", "<", "A", ">", ">"], "List<A>>"),
        (&["a", ".", "b", "?"], "a.b?"),
        (&["1", "..", "5"], "1..5"),
        (&["A", ".", "<", "T", ">", "f"], "A.<T>f"),
    ] {
        assert_eq!(print(&apart(parts), &options(80)).code, expected);
    }
}

/// Texts that touch in the source were read as separate tokens there. Only two
/// signs never touch in a source, so a spliced tree holds them.
#[test]
fn texts_that_touch_in_the_source_stay_together() {
    let touching = |a: &str, b: &str| {
        let first = TextRange::up_to(TextSize::of(a));
        let second = TextRange::at(first.end(), TextSize::of(b));
        list(vec![source_text(a, first), source_text(b, second)])
    };
    for (a, b, expected) in [
        ("return", "@a", "return@a"),
        ("text", "$name", "text$name"),
        (";", ";", ";;"),
        ("String?", "::", "String?::"),
        ("-", "-x", "- -x"),
    ] {
        assert_eq!(print(&touching(a, b), &options(80)).code, expected);
    }
}

/// The space that keeps two texts apart counts in the width.
#[test]
fn a_separating_space_counts_in_the_width() {
    let doc = group(list(vec![
        apart(&["ab", "cd"]),
        soft_line(),
        joined_text("e"),
    ]));
    assert_eq!(print(&doc, &options(6)).code, "ab cde");
    assert_eq!(print(&doc, &options(5)).code, "ab cd\ne");
    let doc = best_fitting(vec![apart(&["ab", "cd"]), joined_text("x")]);
    assert_eq!(print(&doc, &options(5)).code, "ab cd");
    assert_eq!(print(&doc, &options(4)).code, "x");
}

#[test]
fn no_break_drops_the_space_or_break_after_it() {
    for separator in [space(), hard_line(), empty_line()] {
        let doc = list(vec![
            joined_text("a"),
            no_break(),
            separator,
            joined_text("b"),
            hard_line(),
            joined_text("c"),
        ]);
        assert_eq!(print(&doc, &options(80)).code, "ab\nc");
    }
}

#[test]
fn empty_line_emits_single_blank_line_with_no_trailing_spaces() {
    let doc = list(vec![
        joined_text("{"),
        indent(list(vec![
            hard_line(),
            joined_text("a;"),
            empty_line(),
            joined_text("b;"),
        ])),
        hard_line(),
        joined_text("}"),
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
        joined_text("{"),
        indent(list(vec![hard_line(), joined_text("x;")])),
        hard_line(),
        joined_text("}"),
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
    let argument = best_fitting(vec![joined_text("x"), joined_text("y")]);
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
    let mut doc = joined_text("leaf");
    for _ in 0..4_000 {
        doc = group(indent(doc));
    }
    assert_eq!(print(&doc, &options(120)).code, "leaf");
}
