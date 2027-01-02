// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Encoder properties with independent expected text and offset oracles.

use proptest::prelude::*;
use text_size::{TextRange, TextSize};
use vlie_core::IndentStyle;
use vlie_format_document::ir::{self, FormatElement};
use vlie_format_document::printer::{print, print_fragment};
use vlie_format_document::{LayoutOptions, Printed, SourceMapEntry};

fn size(n: usize) -> TextSize {
    TextSize::try_from(n).expect("small document")
}

fn token(text: &str, offset: usize) -> FormatElement {
    ir::source_text(text, TextRange::at(size(offset), size(text.len())))
}

fn word() -> impl Strategy<Value = String> {
    prop::collection::vec(
        prop::sample::select(vec!['a', 'β', '界', 'é', '𐐀', '7', '_']),
        1..8,
    )
    .prop_map(|chars| chars.into_iter().collect())
}

fn words() -> impl Strategy<Value = Vec<String>> {
    prop::collection::vec(word(), 2..12)
}

fn assert_mapping(printed: &Printed, source: &str, expected: &[(usize, usize, usize)]) {
    let mut offsets = Vec::new();
    for &(source_start, output_start, len) in expected {
        let source_end = source_start + len;
        let output_end = output_start + len;
        assert_eq!(
            &source[source_start..source_end],
            &printed.code[output_start..output_end],
            "source {source:?}, output {:?}",
            printed.code
        );
        offsets.extend([
            SourceMapEntry {
                source_offset: size(source_start),
                output_offset: size(output_start),
            },
            SourceMapEntry {
                source_offset: size(source_end),
                output_offset: size(output_end),
            },
        ]);
    }
    assert_eq!(printed.source_map, offsets);
}

proptest! {
    #![proptest_config(ProptestConfig {
        rng_seed: proptest::test_runner::RngSeed::Fixed(3858),
        ..ProptestConfig::with_cases(128)
    })]
    #[test]
    fn generated_group_layout_has_exact_width_boundary_and_byte_map(
        words in words(), indent_width in 0u8..9, tabs in any::<bool>(),
        extra_indent in 1usize..4,
    ) {
        let source = words.join(" ");
        let flat_width = words.iter().map(|word| word.chars().count()).sum::<usize>() + words.len() - 1;
        let mut elements = Vec::new();
        let mut source_offset = 0;
        for (index, word) in words.iter().enumerate() {
            if index != 0 {
                elements.push(ir::soft_line_or_space());
            }
            elements.push(token(word, source_offset));
            source_offset += word.len() + 1;
        }
        let mut body = ir::list(elements);
        for _ in 0..extra_indent {
            body = ir::indent(body);
        }
        let doc = ir::group(body);
        let style = if tabs { IndentStyle::Tabs } else { IndentStyle::Spaces };
        let indent = if tabs { "\t".repeat(extra_indent) } else { " ".repeat(extra_indent * usize::from(indent_width.max(1))) };
        for (width, separator) in [(flat_width, " ".to_owned()), (flat_width - 1, format!("\n{indent}"))] {
            let options = LayoutOptions::new(style, indent_width, u16::try_from(width).unwrap());
            let printed = print(&doc, &options);
            prop_assert_eq!(&printed.code, &words.join(&separator));
            let mut offsets = Vec::new();
            let mut src = 0;
            let mut out = 0;
            for word in &words {
                offsets.push((src, out, word.len()));
                src += word.len() + 1;
                out += word.len() + separator.len();
            }
            assert_mapping(&printed, &source, &offsets);
        }
    }

    #[test]
    fn generated_verbatim_regions_retain_all_bytes_and_map_only_their_spans(
        first in word(), second in word(), left in 0usize..6,
        right in 0usize..6, tabs in any::<bool>(), width in 0u16..30,
    ) {
        let literal = format!("{first}\n{}{}\r\n{second}", " ".repeat(left), "\t".repeat(right));
        let source = format!("< {literal} >");
        let start = 2;
        let end = start + literal.len();
        let doc = ir::list(vec![
            token("<", 0),
            ir::hard_line(),
            ir::indent(ir::verbatim(literal.as_str(), TextRange::new(size(start), size(end)))),
            ir::hard_line(),
            token(">", end + 1),
            ir::hard_line(),
        ]);
        let options = LayoutOptions::new(if tabs { IndentStyle::Tabs } else { IndentStyle::Spaces }, 4, width);
        let printed = print(&doc, &options);
        // The break is outside the indentation wrapper, hence the literal's
        // first line starts at column zero, as do the other literal lines.
        let expected = format!("<\n{literal}\n>\n");
        prop_assert_eq!(&printed.code, &expected);
        let end_output = 2 + literal.len() + 1;
        assert_mapping(&printed, &source, &[(0, 0, 1), (start, 2, literal.len()), (end + 1, end_output, 1)]);
        let fragment = print_fragment(&doc, &options);
        prop_assert_eq!(&fragment.code, expected.trim_end_matches('\n'));
        prop_assert_eq!(fragment.source_map, printed.source_map);
    }

    #[test]
    fn generated_suffix_reordering_preserves_original_span_order(
        head in word(), comment in word(), tail in word(), comma in any::<bool>(),
    ) {
        let punctuation = if comma { "," } else { ";" };
        let comment = format!("// {comment}");
        let source = format!("{head} {comment}\n{punctuation}{tail}");
        let comment_at = head.len() + 1;
        let separator_at = comment_at + comment.len() + 1;
        let tail_at = separator_at + 1;
        let doc = ir::list(vec![
            token(&head, 0),
            ir::line_suffix(ir::list(vec![ir::space(), token(&comment, comment_at)])),
            token(punctuation, separator_at),
            ir::line_suffix_boundary(),
            token(&tail, tail_at),
        ]);
        let printed = print(&doc, &LayoutOptions::new(IndentStyle::Spaces, 4, 80));
        let expected = format!("{head}{punctuation} {comment}\n{tail}");
        prop_assert_eq!(&printed.code, &expected);
        assert_mapping(&printed, &source, &[
            (0, 0, head.len()),
            (comment_at, head.len() + 2, comment.len()),
            (separator_at, head.len(), 1),
            (tail_at, head.len() + 2 + comment.len() + 1, tail.len()),
        ]);
    }

    #[test]
    fn generated_best_fitting_chooses_first_variant_at_its_exact_limit(
        left in word(), middle in word(), right in word(),
    ) {
        let source = format!("{left} {middle} {right}");
        let middle_at = left.len() + 1;
        let right_at = middle_at + middle.len() + 1;
        let a = token(&left, 0);
        let b = token(&middle, middle_at);
        let c = token(&right, right_at);
        let doc = ir::best_fitting(vec![
            ir::list(vec![a.clone(), ir::space(), b.clone(), ir::space(), c.clone()]),
            ir::list(vec![a.clone(), ir::hard_line(), b.clone(), ir::space(), c.clone()]),
            ir::list(vec![a, ir::hard_line(), b, ir::hard_line(), c]),
        ]);
        let first = source.chars().count();
        let second = left.chars().count().max(middle.chars().count() + 1 + right.chars().count());
        for width in [first, first - 1, second, second - 1, 0] {
            let (one, two) = if width >= first { (" ", " ") } else if width >= second { ("\n", " ") } else { ("\n", "\n") };
            let expected = format!("{left}{one}{middle}{two}{right}");
            let printed = print(&doc, &LayoutOptions::new(IndentStyle::Spaces, 4, u16::try_from(width).unwrap()));
            prop_assert_eq!(&printed.code, &expected, "width {}", width);
            assert_mapping(&printed, &source, &[(0, 0, left.len()), (middle_at, left.len() + one.len(), middle.len()), (right_at, left.len() + one.len() + middle.len() + two.len(), right.len())]);
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        rng_seed: proptest::test_runner::RngSeed::Fixed(3859),
        ..ProptestConfig::with_cases(128)
    })]

    #[test]
    fn generated_delimited_groups_keep_tight_flat_edges_and_rebase_broken_edges(
        words in words(), bracket in 0u8..3, indent_width in 1u8..9,
    ) {
        let (open, close) = match bracket {
            0 => ("(", ")"),
            1 => ("[", "]"),
            _ => ("<", ">"),
        };
        let source = format!("{open}{}{close}", words.join(", "));
        let mut elements = vec![ir::soft_line()];
        let mut sourced = vec![(0, open)];
        let mut offset = open.len();
        for (i, word) in words.iter().enumerate() {
            elements.push(token(word, offset));
            sourced.push((offset, word.as_str()));
            offset += word.len();
            if i + 1 != words.len() {
                elements.push(token(",", offset));
                sourced.push((offset, ","));
                elements.push(ir::soft_line_or_space());
                offset += 2;
            }
        }
        sourced.push((offset, close));
        let doc = ir::group(ir::list(vec![
            token(open, 0),
            ir::indent(ir::list(elements)),
            ir::soft_line(),
            token(close, offset),
        ]));
        let flat_width = source.chars().count();
        let indentation = " ".repeat(usize::from(indent_width));
        let broken = format!("{open}\n{indentation}{}\n{close}", words.join(&format!(",\n{indentation}")));
        for (width, expected) in [(flat_width, source.as_str()), (flat_width - 1, broken.as_str())] {
            let printed = print(&doc, &LayoutOptions::new(IndentStyle::Spaces, indent_width, u16::try_from(width).unwrap()));
            prop_assert_eq!(&printed.code, expected);
            let mut cursor = 0;
            let offsets: Vec<_> = sourced.iter().map(|&(source_at, text)| {
                let output_at = cursor + expected[cursor..].find(text).unwrap();
                cursor = output_at + text.len();
                (source_at, output_at, text.len())
            }).collect();
            assert_mapping(&printed, &source, &offsets);
        }
    }
}
