// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;
use crate::parser::kotlin::statements::starts_declaration;

// === Public API ===

/// Parse a required type reference. Emits error if no type can be parsed.
pub(crate) fn expect_type(p: &mut Parser) -> CompletedMarker {
    require_type(p, DiagnosticKind::KExpectedType)
}

/// Parse a required type, reporting the position's chosen diagnostic if missing.
pub(crate) fn require_type(p: &mut Parser, kind: DiagnosticKind) -> CompletedMarker {
    crate::parser::kotlin::driver::run_parse_type(p, Some(kind))
        .expect("invariant: a required type always produces a CompletedMarker")
}

/// Parse a Kotlin type reference without requiring one.
#[cfg(test)]
pub(crate) fn parse_type(p: &mut Parser) -> Option<CompletedMarker> {
    crate::parser::kotlin::driver::run_parse_type(p, None)
}

/// Parse the `: Type` of a declaration, if a colon follows. The type is then
/// required, and an `ERROR` node stands for a missing one.
pub(crate) fn parse_type_clause(p: &mut Parser) {
    if p.eat(SyntaxKind::COLON) {
        expect_type_after(p);
    }
}

/// Parse a type that has to follow what was just read, whatever encloses it. A
/// token that stands in its place and that the code around the type can't go on
/// from is skipped.
pub(crate) fn expect_type_after(p: &mut Parser) {
    if !takes_declared_type(p) {
        return;
    }
    let saved = p.context_error_code.replace(DiagnosticKind::KExpectedType);
    expect_type(p);
    p.context_error_code = saved;
}

/// Whether a type that has to follow what was just read is parsed next, or
/// reported as missing. If not, the token in its place was reported and
/// skipped.
pub(crate) fn takes_declared_type(p: &mut Parser) -> bool {
    let takes = at_type_start(p) || goes_on_after_type(p);
    if !takes {
        p.error_and_bump_diagnostic(DiagnosticKind::KUnexpectedInType);
    }
    takes
}

/// Whether the current token can be the first one of a type.
fn at_type_start(p: &Parser) -> bool {
    matches!(
        p.current(),
        SyntaxKind::IDENT | SyntaxKind::L_PAREN | SyntaxKind::AT | SyntaxKind::QUESTION
    )
}

/// Whether the current token is one the code after a type goes on from.
fn goes_on_after_type(p: &Parser) -> bool {
    p.at_end()
        || p.has_newline_before_nth(0)
        || starts_declaration(p)
        || matches!(
            p.current(),
            SyntaxKind::EQ
                | SyntaxKind::COMMA
                | SyntaxKind::DOT
                | SyntaxKind::SEMICOLON
                | SyntaxKind::ARROW
                | SyntaxKind::GT
                | SyntaxKind::R_PAREN
                | SyntaxKind::R_BRACKET
                | SyntaxKind::R_BRACE
                | SyntaxKind::L_BRACE
                | SyntaxKind::KT_IN_KW
        )
}

/// Wrap `ty` in one `KT_NULLABLE_TYPE` per consecutive `?`. A `?` on a type
/// that is already nullable is `REDUNDANT_NULLABLE` in kotlinc, so it parses
/// and reports the warning `K12012` over that `?`.
pub(crate) fn parse_nullable_markers(p: &mut Parser, mut ty: CompletedMarker) -> CompletedMarker {
    while p.at(SyntaxKind::QUESTION) {
        if ty.kind() == SyntaxKind::KT_NULLABLE_TYPE {
            p.error_diagnostic(DiagnosticKind::KNullableTypeMultiple);
        }
        let nm = ty.precede(p);
        p.bump();
        ty = nm.complete(p, SyntaxKind::KT_NULLABLE_TYPE);
    }
    ty
}

/// Like [`parse_nullable_markers`], then splits a fused `?.` so its `?`
/// wraps `ty` and the `.` stays for the caller. Returns the wrapped type.
/// The warning covers the `?` alone, not the separator dot.
pub(crate) fn split_safe_dot_nullable(p: &mut Parser, ty: CompletedMarker) -> CompletedMarker {
    let ty = parse_nullable_markers(p, ty);
    if !p.at(SyntaxKind::SAFE_DOT) {
        return ty;
    }
    if ty.kind() == SyntaxKind::KT_NULLABLE_TYPE {
        let start = p.current_token_start();
        p.error_over(DiagnosticKind::KNullableTypeMultiple, start, start + 1);
    }
    let nm = ty.precede(p);
    p.bump_split(SyntaxKind::QUESTION, SyntaxKind::DOT);
    nm.complete(p, SyntaxKind::KT_NULLABLE_TYPE)
}
