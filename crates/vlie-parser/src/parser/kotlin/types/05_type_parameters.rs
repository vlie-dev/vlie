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
    let mut faulty = false;
    if !p.at(SyntaxKind::GT) {
        parse_type_param(p);
        faulty |= TYPE_LIST.recover(p, skip_to_type_list_recovery);
        while p.eat(SyntaxKind::COMMA) {
            if p.at(SyntaxKind::GT) {
                break;
            }
            parse_type_param(p);
            faulty |= TYPE_LIST.recover(p, skip_to_type_list_recovery);
        }
    }
    TYPE_LIST.close(p, faulty);
    let cm = m.complete(p, SyntaxKind::KT_TYPE_PARAM_LIST);
    p.context_error_code = saved_ctx;
    cm
}

/// The modifiers of a type parameter that are names too.
const SOFT_TYPE_PARAM_MODIFIERS: &[&str] = &["out", "reified"];

pub(crate) fn is_type_param_modifier(p: &Parser) -> bool {
    is_modifier_before_type_name(p, 0, SOFT_TYPE_PARAM_MODIFIERS)
}

/// Parse a single type parameter: `T`, `T : Bound`, `out T : Bound`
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
            _ => return is_modifier_before_type_name(p, offset, SOFT_TYPE_PARAM_MODIFIERS),
        }
    }
}

/// Skip tokens that are stuck after a failed type-param or type-arg parse, up to
/// the next `,` or `>` (the list recovery set). Tokens are silently wrapped in ERROR
/// (no new diagnostic — the parse failure above already emitted one).
fn skip_to_type_list_recovery(p: &mut Parser) {
    p.skip_to_recovery_point(|p| {
        matches!(
            p.current(),
            SyntaxKind::GT
                | SyntaxKind::COMMA
                | SyntaxKind::L_BRACE
                | SyntaxKind::R_BRACE
                | SyntaxKind::SEMICOLON
        )
    });
}

/// After a constraint: reports a token that neither goes on with the list nor
/// ends it, unless the constraint has an error there, and skips to one that
/// does.
fn recover_in_constraint_list(p: &mut Parser) {
    if !at_constraint_end(p) {
        p.error_diagnostic(DiagnosticKind::KUnexpectedInTypeConstraintList);
        p.skip_to_recovery_point(at_constraint_end);
    }
}

/// Whether a constraint ends here: at a `,`, a line break, the declaration's
/// body, initializer, delegate, `contract` clause or accessor, the next
/// declaration, or the end of what holds the declaration.
fn at_constraint_end(p: &Parser) -> bool {
    use crate::parser::kotlin::{declarations, statements};
    matches!(
        p.current(),
        SyntaxKind::COMMA
            | SyntaxKind::L_BRACE
            | SyntaxKind::R_BRACE
            | SyntaxKind::R_PAREN
            | SyntaxKind::R_BRACKET
            | SyntaxKind::EQ
            | SyntaxKind::SEMICOLON
    ) || p.at_newline_boundary()
        || p.at_end()
        || (p.at(SyntaxKind::IDENT)
            && matches!(
                p.current_text(),
                "by" | "contract" | "field" | "get" | "set"
            ))
        || declarations::is_modifier_start(p)
        || statements::starts_declaration(p)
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
    recover_in_constraint_list(p);
    while p.eat(SyntaxKind::COMMA) {
        parse_type_constraint(p);
        recover_in_constraint_list(p);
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
