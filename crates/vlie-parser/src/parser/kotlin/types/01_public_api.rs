// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Public API ===

/// Parse a required type reference. Emits error if no type can be parsed.
pub(crate) fn expect_type(p: &mut Parser) -> CompletedMarker {
    driver::run_parse_type(p, true)
        .expect("invariant: expect=true always produces a CompletedMarker")
}

/// Parse a Kotlin type reference (returns None on failure).
pub(crate) fn parse_type(p: &mut Parser) -> Option<CompletedMarker> {
    driver::run_parse_type(p, false)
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
