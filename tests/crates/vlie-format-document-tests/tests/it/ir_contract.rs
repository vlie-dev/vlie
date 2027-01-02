// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Construction and rendering boundaries of the document IR.

use text_size::{TextRange, TextSize};
use vlie_core::IndentStyle;
use vlie_format_document::ir::{self, FormatElement, LineMode};
use vlie_format_document::printer::print;
use vlie_format_document::{LayoutOptions, SourceMapEntry};

fn text(value: &str) -> FormatElement {
    ir::source_text(value, TextRange::empty(TextSize::from(0)))
}

fn width(line_width: u16) -> LayoutOptions {
    LayoutOptions::new(IndentStyle::Spaces, 4, line_width)
}

#[test]
fn empty_and_singleton_lists_have_canonical_shapes() {
    assert_eq!(ir::list(vec![]), FormatElement::List(vec![]));
    assert_eq!(ir::list(vec![ir::space()]), FormatElement::Space);
    assert_eq!(
        ir::list(vec![ir::space(), ir::hard_line()]),
        FormatElement::List(vec![
            FormatElement::Space,
            FormatElement::Line(LineMode::Hard)
        ])
    );
    assert_eq!(
        ir::list(vec![ir::list(vec![ir::space(), ir::soft_line()])]),
        FormatElement::List(vec![
            FormatElement::Space,
            FormatElement::Line(LineMode::Soft)
        ])
    );
}

#[test]
fn line_constructors_distinguish_all_four_modes() {
    assert_eq!(ir::soft_line(), FormatElement::Line(LineMode::Soft));
    assert_eq!(
        ir::soft_line_or_space(),
        FormatElement::Line(LineMode::SoftOrSpace)
    );
    assert_eq!(ir::hard_line(), FormatElement::Line(LineMode::Hard));
    assert_eq!(ir::empty_line(), FormatElement::Line(LineMode::Empty));
}

#[test]
fn grouping_preserves_content_and_expansion_flag() {
    assert_eq!(
        ir::group(ir::space()),
        FormatElement::Group {
            content: Box::new(FormatElement::Space),
            expand: false,
        }
    );
    assert_eq!(
        ir::expand_group(ir::space()),
        FormatElement::Group {
            content: Box::new(FormatElement::Space),
            expand: true,
        }
    );
    assert_eq!(
        ir::indent(ir::space()),
        FormatElement::Indent(Box::new(FormatElement::Space))
    );
}

#[test]
fn suffix_constructors_preserve_content_and_inline_flag() {
    assert_eq!(
        ir::line_suffix(ir::space()),
        FormatElement::LineSuffix {
            content: Box::new(FormatElement::Space),
            inline: false,
        }
    );
    assert_eq!(
        ir::inline_suffix(ir::space()),
        FormatElement::LineSuffix {
            content: Box::new(FormatElement::Space),
            inline: true,
        }
    );
    assert_eq!(
        ir::line_suffix_boundary(),
        FormatElement::LineSuffixBoundary
    );
    assert_eq!(ir::no_break(), FormatElement::NoBreak);
}

#[test]
fn best_fitting_keeps_variant_order_and_empty_choices() {
    let FormatElement::BestFitting(variants) = ir::best_fitting(vec![ir::space(), ir::hard_line()])
    else {
        panic!("expected alternatives");
    };
    assert_eq!(variants.as_ref(), &[ir::space(), ir::hard_line()]);
    assert_eq!(print(&ir::best_fitting(vec![]), &width(0)).code, "");
    assert_eq!(
        print(&ir::best_fitting(vec![text("x")]), &width(0)).code,
        "x"
    );
}

#[test]
fn source_and_verbatim_constructors_preserve_byte_ranges() {
    let range = TextRange::new(3.into(), 7.into());
    assert_eq!(
        ir::source_text("éβ", range),
        FormatElement::SourceText {
            text: "éβ".into(),
            range,
        }
    );
    assert_eq!(
        ir::verbatim("éβ", range),
        FormatElement::Verbatim {
            text: "éβ".into(),
            range,
        }
    );
}

#[test]
fn empty_text_emits_no_source_map_and_does_not_consume_a_break() {
    let doc = ir::list(vec![
        text("a"),
        ir::hard_line(),
        text(""),
        ir::verbatim("", TextRange::empty(0.into())),
        text("b"),
    ]);
    let printed = print(&doc, &width(10));
    assert_eq!(printed.code, "a\nb");
    assert_eq!(printed.source_map.len(), 4);
}

#[test]
fn leading_breaks_and_trailing_spaces_emit_no_layout_trivia() {
    let doc = ir::list(vec![ir::empty_line(), ir::space(), text("x"), ir::space()]);
    assert_eq!(print(&doc, &width(10)).code, "x");
    assert_eq!(
        print(&ir::list(vec![ir::hard_line(), ir::space()]), &width(10)).code,
        ""
    );
}

#[test]
fn consecutive_breaks_collapse_to_the_largest_requested_break() {
    let doc = ir::list(vec![
        text("a"),
        ir::hard_line(),
        ir::empty_line(),
        ir::hard_line(),
        text("b"),
        ir::empty_line(),
    ]);
    assert_eq!(print(&doc, &width(10)).code, "a\n\nb\n");
}

#[test]
fn a_verbatim_newline_satisfies_the_final_break() {
    let doc = ir::list(vec![
        ir::verbatim("x\n", TextRange::new(0.into(), 2.into())),
        ir::hard_line(),
    ]);
    assert_eq!(print(&doc, &width(10)).code, "x\n");
}

#[test]
fn a_soft_line_is_empty_at_the_exact_width_and_breaks_one_column_below() {
    let doc = ir::group(ir::list(vec![text("("), ir::soft_line(), text("x)")]));
    assert_eq!(print(&doc, &width(3)).code, "(x)");
    assert_eq!(print(&doc, &width(2)).code, "(\nx)");
}

#[test]
fn an_expanded_group_breaks_inside_an_otherwise_flat_group() {
    let doc = ir::group(ir::list(vec![
        text("a"),
        ir::soft_line_or_space(),
        ir::expand_group(ir::list(vec![
            text("b"),
            ir::soft_line_or_space(),
            text("c"),
        ])),
    ]));
    assert_eq!(print(&doc, &width(120)).code, "a\nb\nc");
}

#[test]
fn a_group_counts_the_continuation_on_the_current_line() {
    let doc = ir::list(vec![
        ir::group(ir::list(vec![
            text("a"),
            ir::soft_line_or_space(),
            text("b"),
        ])),
        text(";"),
    ]);
    assert_eq!(print(&doc, &width(4)).code, "a b;");
    assert_eq!(print(&doc, &width(3)).code, "a\nb;");
}

#[test]
fn a_group_does_not_count_the_continuation_after_a_hard_break() {
    let doc = ir::list(vec![
        ir::group(ir::list(vec![
            text("a"),
            ir::soft_line_or_space(),
            text("b"),
        ])),
        ir::hard_line(),
        text("longer"),
    ]);
    assert_eq!(print(&doc, &width(3)).code, "a b\nlonger");
}

#[test]
fn unicode_columns_and_source_map_byte_offsets_are_independent() {
    let doc = ir::group(ir::list(vec![
        ir::source_text("é", TextRange::new(0.into(), 2.into())),
        ir::soft_line_or_space(),
        ir::source_text("β", TextRange::new(3.into(), 5.into())),
    ]));
    let printed = print(&doc, &width(3));
    assert_eq!(printed.code, "é β");
    assert_eq!(
        printed.source_map,
        vec![
            SourceMapEntry {
                source_offset: 0.into(),
                output_offset: 0.into()
            },
            SourceMapEntry {
                source_offset: 2.into(),
                output_offset: 2.into()
            },
            SourceMapEntry {
                source_offset: 3.into(),
                output_offset: 3.into()
            },
            SourceMapEntry {
                source_offset: 5.into(),
                output_offset: 5.into()
            },
        ]
    );
    assert_eq!(print(&doc, &width(2)).code, "é\nβ");
}

#[test]
fn zero_indent_width_uses_one_column_in_both_styles() {
    let doc = ir::list(vec![
        text("a"),
        ir::indent(ir::list(vec![ir::hard_line(), text("b")])),
    ]);
    for (style, expected) in [
        (IndentStyle::Spaces, "a\n b"),
        (IndentStyle::Tabs, "a\n\tb"),
    ] {
        assert_eq!(
            print(&doc, &LayoutOptions::new(style, 0, 10)).code,
            expected
        );
    }
}

#[test]
fn tab_width_counts_in_variant_measurement() {
    let doc = ir::best_fitting(vec![text("a\tb"), text("x")]);
    assert_eq!(
        print(&doc, &LayoutOptions::new(IndentStyle::Tabs, 4, 6)).code,
        "a\tb"
    );
    assert_eq!(
        print(&doc, &LayoutOptions::new(IndentStyle::Tabs, 4, 5)).code,
        "x"
    );
}

#[test]
fn variants_check_all_lines_and_fall_back_even_when_none_fit() {
    let doc = ir::best_fitting(vec![text("a\nlong"), text("wide")]);
    assert_eq!(print(&doc, &width(4)).code, "a\nlong");
    assert_eq!(print(&doc, &width(3)).code, "wide");
}

#[test]
fn a_group_counts_only_the_first_line_of_following_verbatim_text() {
    let doc = ir::list(vec![
        ir::group(ir::list(vec![
            text("a"),
            ir::soft_line_or_space(),
            text("b"),
        ])),
        ir::verbatim(";\nlong continuation", TextRange::empty(0.into())),
    ]);
    assert_eq!(print(&doc, &width(4)).code, "a b;\nlong continuation");
    assert_eq!(print(&doc, &width(3)).code, "a\nb;\nlong continuation");
}

#[test]
fn variant_measures_only_first_line_of_following_verbatim_text() {
    let doc = ir::list(vec![
        ir::best_fitting(vec![text("abcd"), text("x")]),
        ir::verbatim(";\nlong continuation", TextRange::empty(0.into())),
    ]);
    assert_eq!(print(&doc, &width(5)).code, "abcd;\nlong continuation");
    assert_eq!(print(&doc, &width(4)).code, "x;\nlong continuation");
}

#[test]
fn nested_empty_variants_do_not_prevent_a_group_from_fitting() {
    let doc = ir::group(ir::list(vec![
        text("a"),
        ir::soft_line_or_space(),
        ir::best_fitting(vec![]),
        text("b"),
    ]));
    assert_eq!(print(&doc, &width(3)).code, "a b");
    assert_eq!(print(&doc, &width(2)).code, "a\nb");
}

#[test]
fn empty_text_inside_a_variant_does_not_take_a_column() {
    let doc = ir::best_fitting(vec![
        ir::list(vec![
            text("a"),
            text(""),
            ir::verbatim("", TextRange::empty(0.into())),
            text("b"),
        ]),
        text("x"),
    ]);
    assert_eq!(print(&doc, &width(2)).code, "ab");
    assert_eq!(print(&doc, &width(1)).code, "x");
}

#[test]
fn group_counts_an_explicit_space_at_the_width_limit() {
    let doc = ir::group(ir::list(vec![
        text("ab"),
        ir::soft_line(),
        text("cd"),
        ir::space(),
    ]));
    assert_eq!(print(&doc, &width(5)).code, "abcd");
    assert_eq!(print(&doc, &width(4)).code, "ab\ncd");
}

#[test]
fn first_line_of_multiline_variant_must_fit() {
    let doc = ir::best_fitting(vec![text("long\nx"), text("ok")]);
    assert_eq!(print(&doc, &width(4)).code, "long\nx");
    assert_eq!(print(&doc, &width(3)).code, "ok");
}

#[test]
fn nested_choice_measures_its_first_variant() {
    let doc = ir::best_fitting(vec![
        ir::list(vec![
            text("a"),
            ir::space(),
            ir::best_fitting(vec![text("bc"), text("c")]),
        ]),
        text("x"),
    ]);
    assert_eq!(print(&doc, &width(4)).code, "a bc");
    assert_eq!(print(&doc, &width(3)).code, "x");
}

#[test]
fn flat_soft_space_never_indents_a_line_start() {
    let body = ir::group(ir::list(vec![
        ir::soft_line_or_space(),
        text("a"),
        ir::soft_line_or_space(),
        text("b"),
    ]));
    assert_eq!(print(&body, &width(20)).code, "a b");
    let after_break = ir::list(vec![text("x"), ir::hard_line(), body]);
    assert_eq!(print(&after_break, &width(20)).code, "x\na b");
}

#[test]
fn no_break_is_widthless_in_group_and_variant_measurement() {
    let content = ir::list(vec![
        text("ab"),
        ir::soft_line(),
        ir::no_break(),
        text("cd"),
    ]);
    let doc = ir::best_fitting(vec![content.clone(), text("x")]);
    assert_eq!(print(&doc, &width(4)).code, "abcd");
    assert_eq!(print(&doc, &width(3)).code, "x");
    let doc = ir::group(ir::list(vec![text("x"), ir::soft_line_or_space(), content]));
    assert_eq!(print(&doc, &width(6)).code, "x abcd");
    assert_eq!(print(&doc, &width(5)).code, "x\nabcd");
}

#[test]
fn a_pending_suffix_boundary_distinguishes_group_and_continuation() {
    let queued = || ir::line_suffix(ir::list(vec![ir::space(), text("/*c*/")]));
    let pair = || ir::list(vec![text("a"), ir::soft_line_or_space(), text("b")]);
    let inside = ir::list(vec![
        text("x"),
        queued(),
        ir::group(ir::list(vec![
            pair(),
            ir::line_suffix_boundary(),
            text("c"),
        ])),
    ]);
    assert_eq!(print(&inside, &width(80)).code, "xa /*c*/\nbc");
    let outside = ir::list(vec![
        text("x"),
        queued(),
        ir::group(pair()),
        ir::line_suffix_boundary(),
        text("c"),
    ]);
    assert_eq!(print(&outside, &width(80)).code, "xa b /*c*/\nc");
}

#[test]
fn a_suffix_group_does_not_measure_beyond_its_queued_newline() {
    let suffix = ir::group(ir::list(vec![
        ir::space(),
        text("a"),
        ir::soft_line_or_space(),
        text("b"),
    ]));
    let doc = ir::list(vec![
        text("x"),
        ir::line_suffix(suffix),
        ir::hard_line(),
        text("longer"),
    ]);
    assert_eq!(print(&doc, &width(5)).code, "x a b\nlonger");
    assert_eq!(print(&doc, &width(4)).code, "x a\nb\nlonger");
}

#[test]
fn empty_nested_choice_takes_no_width_in_variant_measurement() {
    let doc = ir::best_fitting(vec![
        ir::list(vec![text("ab"), ir::best_fitting(vec![]), text("cd")]),
        text("x"),
    ]);
    assert_eq!(print(&doc, &width(4)).code, "abcd");
    assert_eq!(print(&doc, &width(3)).code, "x");
}

#[test]
fn shared_nested_group_keeps_its_break_requirement_in_each_alternative() {
    let shared = ir::best_fitting(vec![
        ir::group(ir::list(vec![
            text("a"),
            ir::soft_line_or_space(),
            text("z"),
            ir::hard_line(),
            text("b"),
        ])),
        text("unused"),
    ]);
    let doc = ir::best_fitting(vec![
        ir::list(vec![
            text("q"),
            ir::soft_line_or_space(),
            shared.clone(),
            text("long"),
        ]),
        ir::list(vec![text("q"), ir::soft_line_or_space(), shared, text("c")]),
        text("x"),
    ]);
    assert_eq!(print(&doc, &width(5)).code, "q\na\nz\nblong");
    assert_eq!(print(&doc, &width(2)).code, "q\na\nz\nbc");
    assert_eq!(print(&doc, &width(1)).code, "x");
}

#[test]
fn a_multiline_variant_with_an_empty_first_line_checks_later_width() {
    let doc = ir::best_fitting(vec![text("\nwide"), text("x")]);
    assert_eq!(print(&doc, &width(4)).code, "\nwide");
    assert_eq!(print(&doc, &width(3)).code, "x");
}
