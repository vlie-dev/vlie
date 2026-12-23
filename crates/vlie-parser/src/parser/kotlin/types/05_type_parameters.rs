// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Type Parameters ===

/// Parse a type parameter list: `<T : Comparable<T>, U>`
pub(crate) fn parse_type_param_list(p: &mut Parser) -> CompletedMarker {
    let saved_ctx = p.context_error_code;
    if p.context_error_code.is_none() {
        p.context_error_code = Some(DiagnosticKind::KUnexpectedInTypeParameterList);
    }
    let m = p.start();
    p.kt_expect(SyntaxKind::LT);
    if !p.at(SyntaxKind::GT) {
        parse_type_param(p);
        skip_to_type_list_recovery(p);
        while p.eat(SyntaxKind::COMMA) {
            if p.at(SyntaxKind::GT) {
                break;
            }
            parse_type_param(p);
            skip_to_type_list_recovery(p);
        }
    }
    p.kt_expect(SyntaxKind::GT);
    let cm = m.complete(p, SyntaxKind::KT_TYPE_PARAM_LIST);
    p.context_error_code = saved_ctx;
    cm
}

/// Parse a single type parameter: `T`, `T : Bound`, `out T : Bound`
pub(crate) fn is_type_param_modifier(p: &Parser) -> bool {
    p.at(SyntaxKind::KT_IN_KW)
        || (p.at(SyntaxKind::IDENT) && matches!(p.current_text(), "out" | "reified"))
}

pub(crate) fn parse_type_param(p: &mut Parser) {
    let saved_ctx = p.context_error_code;
    if p.context_error_code.is_none() {
        p.context_error_code = Some(DiagnosticKind::KUnexpectedInTypeParameterList);
    }
    let m = p.start();
    // When both modifier keywords and annotations are present (in any order), wrap them all
    // together in a KT_MODIFIER_LIST. When only annotations are present (no modifier keywords),
    // emit annotations as direct children of KT_TYPE_PARAM — the normalizer flattens
    // annotation-only MODIFIER_LIST nodes in TYPE_PARAMETER context.
    let has_modifier_kw = is_type_param_modifier(p) || speculate_type_param_has_modifier_keyword(p);
    if has_modifier_kw {
        // Mixed modifier+annotation list — wrap everything in KT_MODIFIER_LIST
        let mm = p.start();
        loop {
            if p.at(SyntaxKind::AT) {
                crate::parser::kotlin::declarations::parse_annotation(p);
            } else if is_type_param_modifier(p) {
                p.bump();
            } else {
                break;
            }
        }
        mm.complete(p, SyntaxKind::KT_MODIFIER_LIST);
    } else {
        // Emit annotation-only lists as bare children.
        while p.at(SyntaxKind::AT) {
            crate::parser::kotlin::declarations::parse_annotation(p);
        }
    }
    // Name
    crate::parser::kotlin::declarations::kt_parse_name(p);
    // Optional upper bound: `: Type`
    if p.eat(SyntaxKind::COLON) {
        expect_type(p);
    }
    m.complete(p, SyntaxKind::KT_TYPE_PARAM);
    p.context_error_code = saved_ctx;
}

/// Speculatively scan ahead to check if a modifier keyword appears before the type param name.
/// This handles `@Ann reified T` where annotations come first but a modifier follows.
pub(crate) fn speculate_type_param_has_modifier_keyword(p: &Parser) -> bool {
    if !p.at(SyntaxKind::AT) {
        return false; // already handled by is_type_param_modifier
    }
    let mut offset = 0;
    loop {
        match p.nth(offset) {
            SyntaxKind::AT => {
                offset += 1; // skip @
                if p.nth(offset) == SyntaxKind::L_BRACKET {
                    // Bracket annotation: scan to ]
                    offset += 1;
                    let mut depth = 1;
                    while depth > 0 && p.nth(offset) != SyntaxKind::EOF {
                        if p.nth(offset) == SyntaxKind::L_BRACKET {
                            depth += 1;
                        } else if p.nth(offset) == SyntaxKind::R_BRACKET {
                            depth -= 1;
                        }
                        offset += 1;
                    }
                } else {
                    // Simple annotation: @ IDENT optional(...)
                    if p.nth(offset) == SyntaxKind::IDENT {
                        offset += 1;
                    }
                    if p.nth(offset) == SyntaxKind::L_PAREN {
                        offset += 1;
                        let mut depth = 1;
                        while depth > 0 && p.nth(offset) != SyntaxKind::EOF {
                            if p.nth(offset) == SyntaxKind::L_PAREN {
                                depth += 1;
                            } else if p.nth(offset) == SyntaxKind::R_PAREN {
                                depth -= 1;
                            }
                            offset += 1;
                        }
                    }
                }
            }
            SyntaxKind::KT_IN_KW => return true,
            k if k == SyntaxKind::IDENT && matches!(p.nth_text(offset), "out" | "reified") => {
                return true;
            }
            _ => return false,
        }
    }
}

/// Skip tokens that are stuck after a failed type-param or type-arg parse, up to
/// the next `,` or `>` (the list recovery set). Tokens are silently wrapped in ERROR
/// (no new diagnostic — the parse failure above already emitted one).
fn skip_to_type_list_recovery(p: &mut Parser) {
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

/// Skip stuck tokens in a type constraint list up to the next `,`, `{`, `}`, `=`, `;`, or EOF.
/// Also stops at a newline boundary — Kotlin's virtual-semicolon rule means a newline after
/// the last constraint signals end of the `where` clause (e.g. before a following declaration).
fn skip_to_constraint_recovery(p: &mut Parser) {
    if at_constraint_list_end(p) {
        return;
    }
    let rec = p.start();
    while !at_constraint_list_end(p) {
        p.bump_any();
    }
    rec.complete(p, SyntaxKind::ERROR);
}

/// Whether the constraint list cannot continue: a `,`, a body or initializer,
/// a newline, or an accessor (`get`/`set`) that follows the list on its line
/// (`val <T> T.p: String where T : A get() = ...`).
fn at_constraint_list_end(p: &Parser) -> bool {
    p.at(SyntaxKind::COMMA)
        || p.at(SyntaxKind::L_BRACE)
        || p.at(SyntaxKind::R_BRACE)
        || p.at(SyntaxKind::EQ)
        || p.at(SyntaxKind::SEMICOLON)
        || p.at_newline_boundary()
        || p.at_end()
        || (p.at(SyntaxKind::IDENT) && matches!(p.current_text(), "get" | "set"))
}

/// Parse type constraint list: `where T : A, T : B`
/// The `where` keyword is emitted as a sibling before this node (matches PSI).
pub(crate) fn parse_type_constraint_list(p: &mut Parser) -> CompletedMarker {
    // Consume `where` (soft keyword) — emitted BEFORE the list node
    debug_assert!(p.at(SyntaxKind::IDENT) && p.current_text() == "where");
    p.bump(); // where — goes to parent
    let saved_ctx = p.context_error_code;
    let m = p.start();
    p.context_error_code = Some(DiagnosticKind::KUnexpectedInTypeConstraintList);
    parse_type_constraint(p);
    skip_to_constraint_recovery(p);
    while p.eat(SyntaxKind::COMMA) {
        parse_type_constraint(p);
        skip_to_constraint_recovery(p);
    }
    let cm = m.complete(p, SyntaxKind::KT_TYPE_CONSTRAINT_LIST);
    p.context_error_code = saved_ctx;
    cm
}

/// Parse a single type constraint: `[@Ann] T : Bound`
pub(crate) fn parse_type_constraint(p: &mut Parser) {
    let m = p.start();
    // Optional annotations before the type parameter name
    while p.at(SyntaxKind::AT) {
        crate::parser::kotlin::declarations::parse_annotation(p);
    }
    // The constrained name references a type parameter declared earlier → KT_NAME_REF.
    crate::parser::kotlin::declarations::kt_parse_name_ref(p);
    p.kt_expect(SyntaxKind::COLON);
    expect_type(p);
    m.complete(p, SyntaxKind::KT_TYPE_CONSTRAINT);
}
