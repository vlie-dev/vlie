// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;
use crate::parser::diagnostic::DiagnosticKind;

// === Helpers ===

/// Parse a binding-site name: the current IDENT wrapped in a NAME node.
///
/// Mirrors `expect_diagnostic(IDENT, diag)` recovery — when the identifier is absent it emits
/// `diag` (or a premature-EOF diagnostic) and produces no NAME node, consuming nothing.
pub(crate) fn parse_name(p: &mut Parser, diag: DiagnosticKind) -> bool {
    if p.at(SyntaxKind::IDENT) {
        let m = p.start();
        p.bump();
        m.complete(p, SyntaxKind::NAME);
        true
    } else if let Some(kind) = keyword_as_name(p.current()) {
        // A keyword where a name belongs is reported and read as the name,
        // so the declaration around it parses as written.
        p.error_beside_frontier(kind);
        let m = p.start();
        p.bump();
        m.complete(p, SyntaxKind::NAME);
        true
    } else {
        p.expect_diagnostic(SyntaxKind::IDENT, diag);
        false
    }
}

/// The code for a keyword written where a name belongs, for the keywords
/// javac reads as a misplaced name: `assert` (a keyword from Java 1.4), `enum`
/// (from Java 5) and `this`, which names only a receiver parameter.
pub(crate) fn keyword_as_name(kind: SyntaxKind) -> Option<DiagnosticKind> {
    match kind {
        SyntaxKind::ASSERT_KW => Some(DiagnosticKind::JAssertAsIdentifier),
        SyntaxKind::ENUM_KW => Some(DiagnosticKind::JEnumAsIdentifier),
        SyntaxKind::THIS_KW => Some(DiagnosticKind::JThisAsIdentifier),
        _ => None,
    }
}

/// Parse a type declaration's name. When the identifier is missing, a lone
/// token standing where it belongs, such as the `42` of `interface 42 {}`, is
/// taken as an ERROR in the name's place when the `{` follows it, so the `{`
/// still opens the body and the body's members parse as written. A token that
/// can follow the name, such as `{`, `<` or a clause keyword, stays for the
/// declaration to read. A contextual keyword such as `permits` lexes as an
/// identifier, so it never reaches this.
pub(crate) fn parse_type_decl_name(p: &mut Parser, diag: DiagnosticKind) -> bool {
    if p.at(SyntaxKind::IDENT) {
        return parse_name(p, diag);
    }
    let follows_name = matches!(
        p.current(),
        SyntaxKind::L_BRACE
            | SyntaxKind::LT
            | SyntaxKind::L_PAREN
            | SyntaxKind::EXTENDS_KW
            | SyntaxKind::IMPLEMENTS_KW
            | SyntaxKind::SEMICOLON
            | SyntaxKind::R_BRACE
    );
    if p.at_end() || follows_name || p.nth(1) != SyntaxKind::L_BRACE {
        p.expect_diagnostic(SyntaxKind::IDENT, diag);
        return false;
    }
    // javac reports the identifier it expected at the end of the keyword.
    p.error_and_bump_after_previous(diag);
    false
}

/// Parse a reference-site name: the current IDENT wrapped in a NAME_REF node.
///
/// Mirrors `expect_diagnostic(IDENT, diag)` recovery — when the identifier is absent it emits
/// `diag` (or a premature-EOF diagnostic) and produces no NAME_REF node, consuming nothing.
pub(crate) fn parse_name_ref(p: &mut Parser, diag: DiagnosticKind) -> bool {
    if p.at(SyntaxKind::IDENT) {
        let m = p.start();
        p.bump();
        m.complete(p, SyntaxKind::NAME_REF);
        true
    } else {
        p.expect_diagnostic(SyntaxKind::IDENT, diag);
        false
    }
}

/// Parse a comma-separated list of types, wrapping in the given node kind.
pub(crate) fn parse_type_list(p: &mut Parser, kind: SyntaxKind, missing_type_diag: DiagnosticKind) {
    let m = p.start();
    if types::parse_type(p).is_none() {
        // javac reports the type it expected at the end of the token before.
        p.error_after_previous(missing_type_diag);
    }
    while p.eat(SyntaxKind::COMMA) {
        types::parse_type(p);
    }
    m.complete(p, kind);
}

/// Parse a method, constructor or initializer body.
pub(crate) fn parse_body(p: &mut Parser) {
    crate::parser::java::statements::parse_body(p);
}

/// Parse optional C-style array dimensions after a name, including annotations:
/// `name[]`, `name @A []`, `name @A [] @B []`
pub(crate) fn parse_extra_dims_public(p: &mut Parser) {
    parse_extra_dims(p);
}

pub(crate) fn parse_extra_dims(p: &mut Parser) {
    // Only start a DIMENSIONS node when at least one `[]` (or annotated `[]`) follows,
    // matching `Dimensions = ('[' ']')*` — all the bracket pairs share one node.
    let starts = (p.at(SyntaxKind::L_BRACKET) && p.nth(1) == SyntaxKind::R_BRACKET)
        || (p.at(SyntaxKind::AT) && looks_like_annotated_bracket(p));
    if !starts {
        return;
    }
    let m = p.start();
    loop {
        if p.at(SyntaxKind::L_BRACKET) && p.nth(1) == SyntaxKind::R_BRACKET {
            p.bump();
            p.bump();
        } else if p.at(SyntaxKind::AT) && looks_like_annotated_bracket(p) {
            // Annotations before `[]`
            while p.at(SyntaxKind::AT) {
                parse_annotation(p);
            }
            if p.at(SyntaxKind::L_BRACKET) && p.nth(1) == SyntaxKind::R_BRACKET {
                p.bump();
                p.bump();
            } else {
                break;
            }
        } else {
            break;
        }
    }
    m.complete(p, SyntaxKind::DIMENSIONS);
}

/// Check if `@...` is followed by `[]` (skipping annotation tokens speculatively).
pub(crate) fn looks_like_annotated_bracket(p: &mut Parser) -> bool {
    // Simple heuristic: scan forward with nth() past `@ IDENT` patterns
    let mut i = 0usize;
    loop {
        let tok = p.nth(i);
        if tok == SyntaxKind::AT {
            i += 1;
            // skip qualified name: IDENT (DOT IDENT)*
            if p.nth(i) == SyntaxKind::IDENT {
                i += 1;
                while p.nth(i) == SyntaxKind::DOT && p.nth(i + 1) == SyntaxKind::IDENT {
                    i += 2;
                }
            }
            // skip optional parens (annotation arguments) — just skip balanced parens
            if p.nth(i) == SyntaxKind::L_PAREN {
                let mut depth = 1u32;
                i += 1;
                while depth > 0 && i < 100 {
                    match p.nth(i) {
                        SyntaxKind::L_PAREN => depth += 1,
                        SyntaxKind::R_PAREN => depth -= 1,
                        SyntaxKind::EOF => return false,
                        _ => {}
                    }
                    i += 1;
                }
            }
        } else if tok == SyntaxKind::L_BRACKET {
            return p.nth(i + 1) == SyntaxKind::R_BRACKET;
        } else {
            return false;
        }
    }
}
