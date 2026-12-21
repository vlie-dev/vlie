// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Type Arguments ===

/// Parse a type argument list: `<in T, out U, *>`
pub(crate) fn parse_type_arg_list(p: &mut Parser) -> CompletedMarker {
    let saved_ctx = p.context_error_code;
    if matches!(p.context_error_code, Some(DiagnosticKind::KExpectedType)) {
        p.context_error_code = Some(DiagnosticKind::KUnexpectedInTypeArgumentList);
    }
    let m = p.start();
    p.kt_expect(SyntaxKind::LT);
    if !p.at(SyntaxKind::GT) {
        parse_type_projection(p);
        skip_to_type_arg_recovery(p);
        while p.eat(SyntaxKind::COMMA) {
            if p.at(SyntaxKind::GT) {
                break;
            }
            parse_type_projection(p);
            skip_to_type_arg_recovery(p);
        }
    }
    p.kt_expect(SyntaxKind::GT);
    let cm = m.complete(p, SyntaxKind::KT_TYPE_ARG_LIST);
    p.context_error_code = saved_ctx;
    cm
}

/// Skip stuck tokens in a type argument list up to the next `,` or `>`.
fn skip_to_type_arg_recovery(p: &mut Parser) {
    if p.at(SyntaxKind::GT) || p.at(SyntaxKind::COMMA) || p.at_end() {
        return;
    }
    let rec = p.start();
    while !p.at(SyntaxKind::GT)
        && !p.at(SyntaxKind::COMMA)
        && !p.at_end()
        && !matches!(
            p.current(),
            SyntaxKind::L_BRACE | SyntaxKind::R_BRACE | SyntaxKind::SEMICOLON
        )
    {
        p.bump_any();
    }
    rec.complete(p, SyntaxKind::ERROR);
}

/// Parse a single type projection: `in T`, `out T`, `*`, or plain `T`
/// Returns true if, scanning past any `@Ann` prefixes in the current position,
/// we find a variance keyword (`in` or `out`). Used to decide whether to
/// wrap annotations + variance in `KT_MODIFIER_LIST` for type projections.
/// Simplified: does not scan past annotation argument lists.
/// Returns true if the annotations starting at the current position are immediately followed
/// by a function type (`(` or `suspend`). Used in TYPE_PROJECTION to decide whether to wrap
/// annotation-only projections in KT_MODIFIER_LIST.
pub(crate) fn annotations_followed_by_function_type(p: &Parser) -> bool {
    if !p.at(SyntaxKind::AT) {
        return false;
    }
    let mut i = 0;
    // Skip all leading annotations
    loop {
        match p.nth(i) {
            SyntaxKind::AT => {
                i += 1;
                // Bracket annotation: @[...]
                if p.nth(i) == SyntaxKind::L_BRACKET {
                    i += 1;
                    let mut depth = 1usize;
                    while depth > 0 && !matches!(p.nth(i), SyntaxKind::EOF) {
                        match p.nth(i) {
                            SyntaxKind::L_BRACKET => depth += 1,
                            SyntaxKind::R_BRACKET => depth -= 1,
                            _ => {}
                        }
                        i += 1;
                    }
                    continue;
                }
                // Skip use-site target: `@target:`
                if p.nth(i) == SyntaxKind::IDENT && p.nth(i + 1) == SyntaxKind::COLON {
                    i += 2;
                }
                // Skip annotation name (possibly qualified: A.B.C)
                while p.nth(i) == SyntaxKind::IDENT {
                    i += 1;
                    if p.nth(i) == SyntaxKind::DOT && p.nth(i + 1) == SyntaxKind::IDENT {
                        i += 2;
                    } else {
                        break;
                    }
                }
                // Skip annotation args: balanced parentheses
                if p.nth(i) == SyntaxKind::L_PAREN {
                    i += 1;
                    let mut depth = 1usize;
                    while depth > 0 && !matches!(p.nth(i), SyntaxKind::EOF) {
                        match p.nth(i) {
                            SyntaxKind::L_PAREN => depth += 1,
                            SyntaxKind::R_PAREN => depth -= 1,
                            _ => {}
                        }
                        i += 1;
                    }
                }
            }
            // After all annotations: check for function type start
            SyntaxKind::L_PAREN => return true,
            SyntaxKind::IDENT => return p.nth_text(i) == "suspend",
            _ => return false,
        }
    }
}

pub(crate) fn variance_follows(p: &Parser) -> bool {
    if !p.at(SyntaxKind::AT) {
        return false;
    }
    let mut i = 0;
    loop {
        match p.nth(i) {
            SyntaxKind::AT => {
                i += 1;
                // Skip annotation name (IDENT)
                if p.nth(i) == SyntaxKind::IDENT {
                    i += 1;
                }
                // If annotation has args, we can't scan past them — bail out
                if p.nth(i) == SyntaxKind::L_PAREN {
                    return false;
                }
            }
            SyntaxKind::KT_IN_KW => return true,
            SyntaxKind::IDENT => return p.nth_text(i) == "out",
            _ => return false,
        }
    }
}

pub(crate) fn parse_type_projection(p: &mut Parser) {
    let m = p.start();
    if p.at(SyntaxKind::STAR) {
        // Star projection
        p.bump();
        m.complete(p, SyntaxKind::KT_TYPE_PROJECTION);
        return;
    }
    // Annotations + variance in type projections have different PSI representations:
    //
    //   Annotations only: PSI puts them inside TYPE_REFERENCE (transparent), so
    //     the normalizer exposes ANNOTATION_ENTRY directly in TYPE_PROJECTION.
    //     → Emit KT_ANNOTATION without KT_MODIFIER_LIST wrapper.
    //
    //   Variance (`in`/`out`), with or without annotation: PSI puts MODIFIER_LIST
    //     directly in TYPE_PROJECTION (outside TYPE_REFERENCE), so it normalizes
    //     to KT_MODIFIER_LIST. → Emit KT_MODIFIER_LIST.
    let variance_after_annotations = variance_follows(p);
    if variance_after_annotations
        || p.at(SyntaxKind::KT_IN_KW)
        || (p.at(SyntaxKind::IDENT) && p.current_text() == "out")
    {
        // Variance present → wrap annotations + variance in KT_MODIFIER_LIST
        let mm = p.start();
        while p.at(SyntaxKind::AT) {
            crate::parser::kotlin::declarations::parse_annotation(p);
        }
        while p.at(SyntaxKind::KT_IN_KW) || (p.at(SyntaxKind::IDENT) && p.current_text() == "out") {
            p.bump();
        }
        mm.complete(p, SyntaxKind::KT_MODIFIER_LIST);
        // After variance, `*` is a star projection: `in *`, `out *`.
        if p.at(SyntaxKind::STAR) {
            p.bump();
            m.complete(p, SyntaxKind::KT_TYPE_PROJECTION);
            return;
        }
    } else if p.at(SyntaxKind::AT) {
        // Annotations only (no variance).
        //
        //   Annotations before `(params) -> Ret` or `suspend (...)`: wrap in KT_MODIFIER_LIST.
        //   Annotations before a plain paren type `(T)` (not function, not nullable paren):
        //       let `parse_type` handle annotation + paren as a unit so the annotation
        //       becomes a child of KT_PAREN_TYPE rather than a sibling.
        //   Annotations before plain types: bare KT_ANNOTATION siblings.
        if annotations_followed_by_plain_paren_type(p) {
            // Let parse_type consume annotation + paren as a unit:
            // `@Ann (T)` → KT_PAREN_TYPE(KT_MODIFIER_LIST(@Ann), L_PAREN, T, R_PAREN).
        } else if annotations_followed_by_function_type(p) {
            let mm = p.start();
            while p.at(SyntaxKind::AT) {
                crate::parser::kotlin::declarations::parse_annotation(p);
            }
            mm.complete(p, SyntaxKind::KT_MODIFIER_LIST);
        } else {
            while p.at(SyntaxKind::AT) {
                crate::parser::kotlin::declarations::parse_annotation(p);
            }
        }
    }
    expect_type(p);
    m.complete(p, SyntaxKind::KT_TYPE_PROJECTION);
}
