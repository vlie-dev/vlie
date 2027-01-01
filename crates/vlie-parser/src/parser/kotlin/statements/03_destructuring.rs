// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

/// The keyword each entry of a destructuring declaration starts with.
#[derive(Clone, Copy)]
pub(crate) enum EntryKeyword {
    /// None: a `val` or `var` stands before the pattern, or nothing does.
    None,
    /// `val`, in a loop or a lambda, which declares no variable.
    Val,
    /// `val` or `var`, in a full-form declaration.
    ValOrVar,
}

impl EntryKeyword {
    /// The keyword in the pattern of a loop or a lambda that opens at the
    /// current token: a `val` on the first entry calls for one on the others.
    pub(crate) fn in_header(p: &Parser) -> Self {
        if p.nth(1) == SyntaxKind::KT_VAL_KW {
            Self::Val
        } else {
            Self::None
        }
    }

    /// Whether the keyword of an entry is at the current token.
    fn at(self, p: &Parser) -> bool {
        match self {
            Self::None => false,
            Self::Val => p.at(SyntaxKind::KT_VAL_KW),
            Self::ValOrVar => p.at(SyntaxKind::KT_VAL_KW) || p.at(SyntaxKind::KT_VAR_KW),
        }
    }
}

/// Parse a destructuring declaration: `(a, b)`, `[a, b]`, or `(@Ann private a, _)`.
/// Each component is wrapped in KT_DESTRUCTURING_COMPONENT per kotlin.ungram.
///
/// A declaration, a `for` header and a lambda parameter share this rule. An
/// open pattern also ends at the `->` it leaves to its lambda.
pub(crate) fn parse_destructuring_decl(p: &mut Parser, keyword: EntryKeyword) {
    let m = p.start();
    let (close, expected_close) = if p.at(SyntaxKind::L_BRACKET) {
        (SyntaxKind::R_BRACKET, DiagnosticKind::KExpectedRBracket)
    } else {
        (SyntaxKind::R_PAREN, DiagnosticKind::KExpectedRParen)
    };
    // Newlines inside the delimiters never end an entry.
    p.with_disabled_newlines(|p| {
        p.bump(); // ( or [
        if p.at(close) {
            p.error_diagnostic(DiagnosticKind::KUnexpectedInDestructuringPattern);
        }
        declarations::parse_comma_list(
            p,
            close,
            DiagnosticKind::KUnexpectedInDestructuringPattern,
            |p| p.at(SyntaxKind::ARROW) || at_unclosed_parameter_list_end(p),
            |p| parse_destructuring_entry(p, keyword),
        );
        p.kt_expect_in(close, expected_close);
    });
    m.complete(p, SyntaxKind::KT_DESTRUCTURING_DECL);
}

/// Parse one entry: `val local: Type = selectedProperty`.
fn parse_destructuring_entry(p: &mut Parser, keyword: EntryKeyword) {
    let m = p.start();
    let before = p.current_pos();
    parse_entry_start(p, keyword);
    if p.at(SyntaxKind::IDENT) {
        declarations::kt_parse_name(p);
        crate::parser::kotlin::types::parse_type_clause(p);
        // Name-based destructuring renames a selected property.
        if p.eat(SyntaxKind::EQ) {
            let saved = p
                .context_error_code
                .replace(DiagnosticKind::KExpectedIdentifier);
            declarations::kt_parse_name_ref(p);
            p.context_error_code = saved;
        }
    } else if p.current_pos() != before {
        p.error_diagnostic(DiagnosticKind::KUnexpectedInDestructuringPattern);
    }
    m.complete_unless_empty(p, before, SyntaxKind::KT_DESTRUCTURING_COMPONENT);
}

/// Parse what stands before the name of an entry: exactly its `keyword`, or
/// annotations and modifiers in any order where it has none. The first token
/// out of place is reported, and the entry keeps it and those after it.
fn parse_entry_start(p: &mut Parser, keyword: EntryKeyword) {
    let modifiers = p.start();
    let before = p.current_pos();
    let mut needs_keyword = !matches!(keyword, EntryKeyword::None);
    let mut faulty = false;
    loop {
        let at_modifier = at_entry_modifier(p);
        let fits = if needs_keyword {
            keyword.at(p)
        } else {
            // The identifier after the keyword is the name, `private` too.
            matches!(keyword, EntryKeyword::None) && (p.at(SyntaxKind::AT) || at_modifier)
        };
        let at_keyword = p.at(SyntaxKind::KT_VAL_KW) || p.at(SyntaxKind::KT_VAR_KW);
        let out_of_place = p.at(SyntaxKind::AT) || at_keyword || (needs_keyword && at_modifier);
        if !fits && !out_of_place {
            break;
        }
        if !fits && !faulty {
            p.error_diagnostic(DiagnosticKind::KUnexpectedInDestructuringPattern);
            faulty = true;
        }
        if p.at(SyntaxKind::AT) {
            declarations::parse_annotation(p);
        } else {
            p.bump();
        }
        needs_keyword &= !at_keyword;
    }
    if needs_keyword && !faulty && p.at(SyntaxKind::IDENT) {
        p.error_diagnostic(DiagnosticKind::KUnexpectedInDestructuringPattern);
    }
    modifiers.complete_unless_empty(p, before, SyntaxKind::KT_MODIFIER_LIST);
}

/// True at a modifier keyword before another modifier, `val`, `var` or the
/// name. Before `,`, `)`, `]`, `:` or `=` the keyword is itself the name.
fn at_entry_modifier(p: &Parser) -> bool {
    p.at(SyntaxKind::IDENT)
        && declarations::is_modifier_keyword(p.current_text())
        && matches!(
            p.nth(1),
            SyntaxKind::IDENT | SyntaxKind::KT_VAL_KW | SyntaxKind::KT_VAR_KW | SyntaxKind::AT
        )
}
