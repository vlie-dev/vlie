// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the tokens ahead of the cursor spell.
//!
//! Every function takes the offset of a token from the cursor and returns the
//! offset after the construct that starts there. None moves the cursor or
//! builds a node, and none counts tokens: a scan ends at the first token its
//! construct can't hold, so an answer never depends on how long the construct
//! is. Constructs nest, so what closes each `(` and `{`, and what each `<`
//! opens, is found once and kept.

mod angles;
mod declarations;
mod parens;
mod patterns;

pub(crate) use angles::*;
pub(crate) use declarations::*;
pub(crate) use parens::*;
pub(crate) use patterns::*;
use vlie_common::SyntaxKind;

use crate::parser::core::Parser;

/// What the scans of one file have found so far, for constructs that a later
/// scan may enter again at a token inside them.
#[derive(Default)]
pub(in crate::parser) struct Scans {
    angles: AngleMemo,
    modifiers: ModifierMemo,
    pub(super) bodies: super::recovery::BodyEnds,
}

/// Whether `kind` names a primitive type or `void`.
pub(crate) fn is_primitive_or_void(kind: SyntaxKind) -> bool {
    is_primitive(kind) || kind == SyntaxKind::VOID_KW
}

/// Whether `kind` names a primitive type (JLS 4.2).
pub(crate) fn is_primitive(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::BOOLEAN_KW
            | SyntaxKind::BYTE_KW
            | SyntaxKind::SHORT_KW
            | SyntaxKind::INT_KW
            | SyntaxKind::LONG_KW
            | SyntaxKind::FLOAT_KW
            | SyntaxKind::DOUBLE_KW
            | SyntaxKind::CHAR_KW
    )
}

/// Whether `kind` is a reserved modifier keyword.
pub(crate) fn is_modifier_keyword(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::PUBLIC_KW
            | SyntaxKind::PRIVATE_KW
            | SyntaxKind::PROTECTED_KW
            | SyntaxKind::STATIC_KW
            | SyntaxKind::FINAL_KW
            | SyntaxKind::ABSTRACT_KW
            | SyntaxKind::NATIVE_KW
            | SyntaxKind::SYNCHRONIZED_KW
            | SyntaxKind::TRANSIENT_KW
            | SyntaxKind::VOLATILE_KW
            | SyntaxKind::STRICTFP_KW
            | SyntaxKind::DEFAULT_KW
    )
}

/// Whether `kind` is a token javac's parser takes for an identifier while it
/// looks ahead: a name, or `assert` or `enum` written as one.
pub(crate) fn is_name_like(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::IDENT | SyntaxKind::ASSERT_KW | SyntaxKind::ENUM_KW
    )
}

/// The offset after the qualified name at `at`, `None` with no name there.
pub(crate) fn name_end(p: &Parser, at: usize) -> Option<usize> {
    if p.nth(at) != SyntaxKind::IDENT {
        return None;
    }
    let mut end = at + 1;
    while p.nth(end) == SyntaxKind::DOT && p.nth(end + 1) == SyntaxKind::IDENT {
        end += 2;
    }
    Some(end)
}

/// The offset after the name of the annotation whose `@` is at `at`, `None`
/// when no name follows an `@` there.
pub(crate) fn annotation_name_end(p: &Parser, at: usize) -> Option<usize> {
    (p.nth(at) == SyntaxKind::AT)
        .then(|| name_end(p, at + 1))
        .flatten()
}

/// The offset after the annotation at `at`, its argument list included.
/// `None` when no annotation starts there or its list never closes.
fn annotation_end(p: &Parser, at: usize) -> Option<usize> {
    let end = annotation_name_end(p, at)?;
    if p.nth(end) == SyntaxKind::L_PAREN {
        return p.closing_paren(end).map(|close| close + 1);
    }
    Some(end)
}

/// The offset after the annotations at `at`, `at` itself when there are none.
/// `None` when one has no name or never ends. The `@` of `@interface` is a
/// declaration's and starts no annotation.
pub(crate) fn annotations_end(p: &Parser, at: usize) -> Option<usize> {
    scan_annotations(p, at).ok()
}

/// Like [`annotations_end`], with the offset of the annotation that has no name
/// or never ends as the error.
fn scan_annotations(p: &Parser, at: usize) -> Result<usize, usize> {
    let mut end = at;
    while p.nth(end) == SyntaxKind::AT && p.nth(end + 1) != SyntaxKind::INTERFACE_KW {
        end = annotation_end(p, end).ok_or(end)?;
    }
    Ok(end)
}

/// The offset after the array dimensions at `at`, each annotated or not
/// (JLS 4.3), `at` itself when there are none.
pub(crate) fn dimensions_end(p: &Parser, at: usize) -> usize {
    let mut end = at;
    while let Some(bracket) = annotations_end(p, end)
        && p.nth(bracket) == SyntaxKind::L_BRACKET
        && p.nth(bracket + 1) == SyntaxKind::R_BRACKET
    {
        end = bracket + 2;
    }
    end
}

/// The offset after the type at `at` without its array dimensions: a
/// primitive type, or a class type with each segment annotated or not and
/// with type arguments or not (JLS 4.3).
pub(crate) fn element_type_end(p: &Parser, at: usize, tokens: TypeArgs) -> Option<usize> {
    scan_element_type(p, at, tokens).ok()
}

/// Like [`element_type_end`], with the offset of the first token that fits no
/// type as the error.
fn scan_element_type(p: &Parser, at: usize, tokens: TypeArgs) -> Result<usize, usize> {
    let start = scan_annotations(p, at)?;
    if is_primitive_or_void(p.nth(start)) {
        return Ok(start + 1);
    }
    let mut segment = start;
    loop {
        if p.nth(segment) != SyntaxKind::IDENT {
            return Err(segment);
        }
        let mut end = segment + 1;
        if p.nth(end) == SyntaxKind::LT {
            end = type_args_end(p, end, tokens).ok_or(end)?;
        }
        if p.nth(end) != SyntaxKind::DOT
            || !matches!(p.nth(end + 1), SyntaxKind::IDENT | SyntaxKind::AT)
        {
            return Ok(end);
        }
        segment = scan_annotations(p, end + 1)?;
    }
}

/// The offset after the type at `at`, its array dimensions included.
pub(crate) fn type_end(p: &Parser, at: usize, tokens: TypeArgs) -> Option<usize> {
    Some(dimensions_end(p, element_type_end(p, at, tokens)?))
}

/// Whether annotations at the cursor stand before a `[`, empty or not.
pub(crate) fn annotated_bracket_ahead(p: &Parser) -> bool {
    p.nth(0) == SyntaxKind::AT
        && annotations_end(p, 0).is_some_and(|end| p.nth(end) == SyntaxKind::L_BRACKET)
}

/// Whether the annotations at the cursor stand before a type.
pub(crate) fn annotated_type_ahead(p: &Parser) -> bool {
    annotations_end(p, 0)
        .is_some_and(|end| p.nth(end) == SyntaxKind::IDENT || is_primitive_or_void(p.nth(end)))
}

/// Whether the annotations at the cursor stand before a wildcard's `?`.
pub(crate) fn annotated_wildcard_ahead(p: &Parser) -> bool {
    annotations_end(p, 0).is_some_and(|end| p.nth(end) == SyntaxKind::QUESTION)
}

/// Whether the annotations at the cursor are the receiver type's of a method
/// reference, `@A Type::method` (JLS 15.13).
pub(crate) fn annotated_method_ref_ahead(p: &Parser) -> bool {
    p.nth(0) == SyntaxKind::AT
        && type_end(p, 0, TypeArgs::Tolerant)
            .is_some_and(|end| p.nth(end) == SyntaxKind::COLON_COLON)
}

/// Whether the primitive type or `void` at the cursor is an operand: a class
/// literal's type or an array constructor reference's.
pub(crate) fn primitive_type_operand_ahead(p: &Parser) -> bool {
    class_literal_suffix_at(p, dimensions_end(p, 1)) || array_type_operand_at(p, 1)
}

/// Whether array dimensions at `at`, after a type's name, end in a class
/// literal or a method reference. Empty brackets tell a type from an index.
pub(crate) fn array_type_operand_at(p: &Parser, at: usize) -> bool {
    let end = dimensions_end(p, at);
    end > at && (class_literal_suffix_at(p, end) || p.nth(end) == SyntaxKind::COLON_COLON)
}

fn class_literal_suffix_at(p: &Parser, at: usize) -> bool {
    p.nth(at) == SyntaxKind::DOT && p.nth(at + 1) == SyntaxKind::CLASS_KW
}

#[cfg(test)]
mod tests {
    use crate::parser::token_source::KIND_READS;
    use crate::parser::{ParseMode, parse_java};

    /// What a file can repeat: whole constructs, their openings and closings
    /// with nothing that matches them, and the words a scan passes or stops at.
    const FRAGMENTS: &[&str] = &[
        "@A ",
        "@A( ",
        "@A(b) ",
        "@ ",
        "@interface ",
        "a ",
        "a. ",
        "a.b c ",
        "int ",
        "int a; ",
        "a< ",
        "a<b> ",
        "> ",
        ">> ",
        "? ",
        "& ",
        ", ",
        "; ",
        ": ",
        "= ",
        "-> ",
        "( ",
        "(a ",
        "(a) ",
        ") ",
        "{ ",
        "} ",
        "{ } ",
        "[ ",
        "[] ",
        "] ",
        "1 ",
        "+ ",
        "++ ",
        "final ",
        "static ",
        "default ",
        "sealed ",
        "non-sealed ",
        "record ",
        "record a ",
        "record a(int b) { } ",
        "yield ",
        "yield ( ",
        "module a ",
        "import a; ",
        "import ",
        "class ",
        "class a { } ",
        "class a { ",
        "enum a { ",
        "void a() ",
        "void a() { ",
        "a(b, c) ",
        "new ",
        "new a() { ",
        "if (a) ",
        "else ",
        "for ( ",
        "for (a b : ",
        "try ",
        "try (a b = ",
        "catch (a b) ",
        "switch (a) { ",
        "case ",
        "case a ",
        "case a(b c) ",
        "instanceof ",
        "when ",
    ];

    fn reads(source: &str) -> usize {
        let before = KIND_READS.get();
        parse_java(source, ParseMode::Full);
        KIND_READS.get() - before
    }

    /// The parser reads the tokens of a file a bounded number of times,
    /// whatever they are: a file that repeats any two fragments twice as often
    /// takes about twice the reads. A scan that started again at each token
    /// would take four times as many.
    #[test]
    fn a_parse_reads_each_token_a_bounded_number_of_times() {
        let mut slow = Vec::new();
        for before in ["", "class A { void f() { "] {
            for first in FRAGMENTS {
                for second in FRAGMENTS {
                    let reads = |n: usize| {
                        reads(&format!("{before}{}", format!("{first}{second}").repeat(n)))
                    };
                    let grows = |n: usize| reads(2 * n) > reads(n) * 5 / 2 + 200;
                    // Recovery changes its course a few tokens into a fault,
                    // so only growth that goes on is the scans' cost.
                    if grows(12) && grows(48) {
                        slow.push(format!("`{before}` `{first}{second}`"));
                    }
                }
            }
        }
        assert!(slow.is_empty(), "{}:\n{}", slow.len(), slow.join("\n"));
    }
}
