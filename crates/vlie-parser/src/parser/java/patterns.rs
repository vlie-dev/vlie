// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// Java 21 pattern matching: type patterns, record patterns, unnamed patterns.
//
// There is no guarded-pattern node: a `when` guard is emitted as flat `'when'
// Expr` siblings inside the enclosing switch label (see `grammar/java.ungram`).

use vlie_common::SyntaxKind;

use crate::parser::core::Parser;
use crate::parser::diagnostic::DiagnosticKind;
use crate::parser::java::declarations;
use crate::parser::java::types;
use crate::parser::marker::{CompletedMarker, Marker};

/// Parse a pattern. Dispatches based on what follows.
///
/// ```text
/// Pattern = TypePattern | RecordPattern | UnnamedPattern
/// ```
///
/// A `when` guard is not part of the pattern: it is parsed by the switch-label
/// parser as flat `'when' Expr` siblings after the pattern completes.
pub(crate) fn parse_pattern(p: &mut Parser) {
    parse_primary_pattern(p);
}

/// Parse a pattern and say whether it was a bare type with no variable,
/// which `instanceof Type` writes and a case label never does: a type
/// pattern declares a variable (JLS 14.30.1), so `case Ids.A:` is a constant.
pub(crate) fn parse_pattern_is_bare_type(p: &mut Parser) -> bool {
    parse_primary_pattern(p).1
}

/// Parse a primary pattern (not guarded), with whether it was a bare type.
///
/// Disambiguation:
/// - `_` -> UnnamedPattern
/// - `Type(...)` -> RecordPattern
/// - `Type name` -> TypePattern
fn parse_primary_pattern(p: &mut Parser) -> (CompletedMarker, bool) {
    // Parenthesized pattern: `(String s)`.
    if p.at(SyntaxKind::L_PAREN) {
        let m = p.start();
        p.bump();
        let bare = parse_primary_pattern(p).1;
        p.expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
        return (m.complete(p, SyntaxKind::TYPE_PATTERN), bare);
    }

    // Unnamed pattern: `_`
    if p.at_ident("_") {
        let m = p.start();
        p.bump();
        return (m.complete(p, SyntaxKind::UNNAMED_PATTERN), false);
    }

    // Annotations ahead of a type that declares nothing, as in
    // `o instanceof @A String`, annotate the type rather than a variable, so
    // they stay inside the type node.
    if p.at(SyntaxKind::AT) {
        let cp = p.checkpoint();
        let parsed = parse_modified_pattern(p);
        if parsed.shape != Shape::BareType || parsed.keyword {
            return (parsed.marker, false);
        }
        p.rollback(cp);
        let m = p.start();
        types::parse_type(p);
        return (m.complete(p, SyntaxKind::TYPE_PATTERN), true);
    }
    let parsed = parse_modified_pattern(p);
    let bare = parsed.shape == Shape::BareType && !parsed.modified;
    (parsed.marker, bare)
}

/// What a pattern past its modifiers turned out to be.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Shape {
    /// A type with a binding, a record pattern or an unnamed pattern.
    Declaring,
    /// A type with nothing after it.
    BareType,
    /// No type at all.
    Missing,
}

struct ParsedPattern {
    marker: CompletedMarker,
    shape: Shape,
    /// Whether a `MODIFIER_LIST` was parsed.
    modified: bool,
    /// Whether a modifier keyword was among the modifiers.
    keyword: bool,
}

/// Parse a type, record or unnamed pattern with the modifiers ahead of it.
///
/// A type pattern declares a local variable (JLS 14.30.1), whose modifiers
/// are annotations and `final` (JLS 14.4), so they're parsed into a
/// `MODIFIER_LIST` as a local variable's are. The syntax analysis reports a
/// keyword the pattern can't take, and modifiers on a record pattern.
/// javac also accepts modifiers ahead of an unnamed pattern, as in
/// `R(final _)`, so those form an `UNNAMED_PATTERN` too.
fn parse_modified_pattern(p: &mut Parser) -> ParsedPattern {
    let m = p.start();
    let keyword = parse_pattern_modifiers(p);
    let modified = keyword.is_some();
    let keyword = keyword.unwrap_or(false);
    let done = |p: &mut Parser, m: Marker, kind, shape| ParsedPattern {
        marker: m.complete(p, kind),
        shape,
        modified,
        keyword,
    };
    if modified && p.at_ident("_") && !continues_type_name(p) {
        p.bump();
        return done(p, m, SyntaxKind::UNNAMED_PATTERN, Shape::Declaring);
    }
    if types::parse_type(p).is_some() {
        if p.at(SyntaxKind::L_PAREN) {
            // Record pattern: `Type(pattern, ...)`
            parse_record_pattern_args(p);
            done(p, m, SyntaxKind::RECORD_PATTERN, Shape::Declaring)
        } else if p.at(SyntaxKind::IDENT) {
            // Type pattern: `Type name`
            declarations::parse_name(p, DiagnosticKind::JExpectedIdent); // binding variable name
            while p.at(SyntaxKind::L_BRACKET) && p.nth(1) == SyntaxKind::R_BRACKET {
                p.bump();
                p.bump();
            }
            done(p, m, SyntaxKind::TYPE_PATTERN, Shape::Declaring)
        } else {
            // Bare type (used in instanceof without binding)
            done(p, m, SyntaxKind::TYPE_PATTERN, Shape::BareType)
        }
    } else {
        // Modifiers with no type after them, as in `R(final)`, leave the
        // token for the enclosing construct; with nothing parsed, the
        // offending token is skipped.
        if modified {
            p.error_diagnostic(DiagnosticKind::JExpectedType);
        } else {
            p.error_and_bump_diagnostic(DiagnosticKind::JExpectedType);
        }
        done(p, m, SyntaxKind::TYPE_PATTERN, Shape::Missing)
    }
}

/// Parse the annotations and modifier keywords ahead of a pattern into a
/// `MODIFIER_LIST`. `None` when there are none, otherwise whether a keyword
/// was among them.
fn parse_pattern_modifiers(p: &mut Parser) -> Option<bool> {
    if !at_pattern_modifier(p) {
        return None;
    }
    let m = p.start();
    let mut keyword = false;
    while at_pattern_modifier(p) {
        if p.at(SyntaxKind::AT) {
            declarations::parse_annotation(p);
        } else {
            keyword = true;
            p.bump();
        }
    }
    m.complete(p, SyntaxKind::MODIFIER_LIST);
    Some(keyword)
}

fn at_pattern_modifier(p: &Parser) -> bool {
    (p.at(SyntaxKind::AT) && p.nth(1) == SyntaxKind::IDENT)
        || matches!(
            p.current(),
            SyntaxKind::FINAL_KW
                | SyntaxKind::PUBLIC_KW
                | SyntaxKind::PRIVATE_KW
                | SyntaxKind::PROTECTED_KW
                | SyntaxKind::STATIC_KW
                | SyntaxKind::ABSTRACT_KW
                | SyntaxKind::NATIVE_KW
                | SyntaxKind::SYNCHRONIZED_KW
                | SyntaxKind::TRANSIENT_KW
                | SyntaxKind::VOLATILE_KW
                | SyntaxKind::STRICTFP_KW
        )
}

/// Whether the `_` at the cursor goes on as a type's name, as in `_ x` or
/// `_.T y`, rather than standing alone as an unnamed pattern.
fn continues_type_name(p: &Parser) -> bool {
    match p.nth(1) {
        SyntaxKind::IDENT => !p.nth_is_ident(1, "when"),
        SyntaxKind::L_PAREN
        | SyntaxKind::DOT
        | SyntaxKind::LT
        | SyntaxKind::L_BRACKET
        | SyntaxKind::AT => true,
        _ => false,
    }
}

/// Parse record pattern argument list: `(pattern, pattern, ...)`
fn parse_record_pattern_args(p: &mut Parser) {
    p.expect_diagnostic(SyntaxKind::L_PAREN, DiagnosticKind::JExpectedLParen);
    if !p.at(SyntaxKind::R_PAREN) {
        parse_primary_pattern(p);
        while p.eat(SyntaxKind::COMMA) {
            parse_primary_pattern(p);
        }
    }
    p.expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
}
