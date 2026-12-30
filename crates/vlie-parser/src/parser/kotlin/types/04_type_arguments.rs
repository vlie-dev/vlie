// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Type Arguments ===

/// Parse a type argument list: `<in T, out U, *>`
pub(crate) fn parse_type_arg_list(p: &mut Parser) -> CompletedMarker {
    let saved_ctx = p.context_error_code;
    if matches!(
        p.context_error_code,
        None | Some(DiagnosticKind::KExpectedType)
    ) {
        p.context_error_code = Some(DiagnosticKind::KUnexpectedInTypeArgumentList);
    }
    let m = p.start();
    p.kt_expect(SyntaxKind::LT);
    let mut faulty = false;
    if !p.at(SyntaxKind::GT) {
        parse_type_projection(p);
        faulty |= recover_in_type_list(p, skip_to_type_arg_recovery);
        while p.eat(SyntaxKind::COMMA) {
            if p.at(SyntaxKind::GT) {
                break;
            }
            parse_type_projection(p);
            faulty |= recover_in_type_list(p, skip_to_type_arg_recovery);
        }
    }
    close_type_list(p, faulty);
    let cm = m.complete(p, SyntaxKind::KT_TYPE_ARG_LIST);
    p.context_error_code = saved_ctx;
    cm
}

/// After an entry of a type argument or type parameter list: when neither `,`
/// nor `>` follows, reports the missing `>`, unless the entry has an error at
/// that token, and lets `skip` pass what doesn't belong to the list. Returns
/// whether it had to.
pub(super) fn recover_in_type_list(p: &mut Parser, skip: fn(&mut Parser)) -> bool {
    let faulty = !matches!(p.current(), SyntaxKind::COMMA | SyntaxKind::GT);
    if faulty {
        p.missing_token_diagnostic(DiagnosticKind::KExpectedGt);
        skip(p);
    }
    faulty
}

/// Closes a type argument or type parameter list. A `>` missing from a
/// `faulty` one has its error already.
pub(super) fn close_type_list(p: &mut Parser, faulty: bool) {
    if !p.eat(SyntaxKind::GT) && !faulty {
        p.missing_token_diagnostic(DiagnosticKind::KExpectedGt);
    }
}

/// Skip stuck tokens in a type argument list up to the next `,` or `>`.
fn skip_to_type_arg_recovery(p: &mut Parser) {
    p.skip_to_recovery_point(|p| {
        matches!(
            p.current(),
            SyntaxKind::GT
                | SyntaxKind::COMMA
                | SyntaxKind::EQ
                | SyntaxKind::R_PAREN
                | SyntaxKind::L_BRACE
                | SyntaxKind::R_BRACE
                | SyntaxKind::SEMICOLON
        )
    });
}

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

/// Whether the token at `offset` of a type argument or type parameter is a
/// modifier. `out` and `reified` are names too, and what ends a name can't
/// follow a modifier: `List<out>` names a class.
pub(super) fn is_modifier_before_type_name(p: &Parser, offset: usize, soft: &[&str]) -> bool {
    let keyword = match p.nth(offset) {
        SyntaxKind::KT_IN_KW => true,
        SyntaxKind::IDENT => soft.contains(&p.nth_text(offset)),
        _ => false,
    };
    keyword
        && !matches!(
            p.nth(offset + 1),
            SyntaxKind::COMMA | SyntaxKind::COLON | SyntaxKind::GT | SyntaxKind::EOF
        )
}

/// Parse a single type projection: `in T`, `out T`, `*`, or plain `T`.
///
/// The variance comes first. An annotation belongs to the type, so `out` after
/// one is the name of that type, and a star projection takes none.
pub(crate) fn parse_type_projection(p: &mut Parser) {
    let m = p.start();
    if p.at(SyntaxKind::STAR) {
        // Star projection
        p.bump();
        m.complete(p, SyntaxKind::KT_TYPE_PROJECTION);
        return;
    }
    if is_modifier_before_type_name(p, 0, &["out"]) {
        let mm = p.start();
        while is_modifier_before_type_name(p, 0, &["out"]) {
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
