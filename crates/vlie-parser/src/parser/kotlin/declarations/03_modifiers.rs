// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Modifiers ===

/// Modifiers a declaration parser reads from the lists it consumed.
#[derive(Clone, Copy, Default)]
pub(crate) struct ConsumedModifiers {
    /// `const`
    pub(crate) is_const: bool,
    /// `inline`
    pub(crate) is_inline: bool,
    /// `enum`
    pub(crate) is_enum: bool,
    /// `abstract`
    pub(crate) is_abstract: bool,
    /// `expect` or `external`, which has no body, and neither have its members.
    pub(crate) is_bodiless: bool,
}

impl ConsumedModifiers {
    /// Record the modifier keyword `text`.
    pub(crate) fn insert(&mut self, text: &str) {
        match text {
            "abstract" => self.is_abstract = true,
            "external" | "expect" => self.is_bodiless = true,
            "const" => self.is_const = true,
            "inline" => self.is_inline = true,
            "enum" => self.is_enum = true,
            _ => {}
        }
    }

    /// Modifiers present in either `self` or `other`.
    pub(crate) fn union(self, other: Self) -> Self {
        Self {
            is_const: self.is_const || other.is_const,
            is_inline: self.is_inline || other.is_inline,
            is_enum: self.is_enum || other.is_enum,
            is_abstract: self.is_abstract || other.is_abstract,
            is_bodiless: self.is_bodiless || other.is_bodiless,
        }
    }
}

/// Parse the annotations and modifier keywords at the current token into one
/// `KT_MODIFIER_LIST`, if there are any, and report which modifiers it took.
///
/// Reading the flags from the tokens the parser takes, rather than from a second
/// lookahead scan, keeps them in step with every annotation form `parse_annotation`
/// accepts.
pub(crate) fn parse_modifiers(p: &mut Parser) -> ConsumedModifiers {
    crate::parser::kotlin::driver::run_parse_modifiers(p)
}

/// Whether the current token is an annotation or a modifier.
pub(crate) fn is_modifier_start(p: &Parser) -> bool {
    p.at(SyntaxKind::AT) || is_modifier_at(p, 0)
}

/// Whether the token at `offset` is a modifier keyword, among them the `fun`
/// of a `fun interface`.
fn is_modifier_at(p: &Parser, offset: usize) -> bool {
    match p.nth(offset) {
        SyntaxKind::IDENT => is_modifier_keyword(p.nth_text(offset)),
        SyntaxKind::KT_FUN_KW => p.nth(offset + 1) == SyntaxKind::KT_INTERFACE_KW,
        _ => false,
    }
}

/// How many modifier keywords stand in a row from the current token.
pub(crate) fn modifier_keyword_run(p: &Parser) -> usize {
    let mut run = 0;
    while is_modifier_at(p, run) {
        run += 1;
    }
    run
}

/// The lookahead offset after the annotations and modifiers that start at
/// `offset`, which [`parse_modifiers`] would take.
pub(crate) fn skip_modifiers(p: &Parser, offset: usize) -> usize {
    skip_modifiers_while(p, offset, is_modifier_at)
}

/// The lookahead offset after the annotations and the keywords for which
/// `is_keyword` holds that start at `offset`, which [`parse_modifiers_while`]
/// would take.
pub(crate) fn skip_modifiers_while(
    p: &Parser,
    mut offset: usize,
    is_keyword: impl Fn(&Parser, usize) -> bool,
) -> usize {
    loop {
        offset = skip_annotations(p, offset);
        if !is_keyword(p, offset) {
            return offset;
        }
        offset += 1;
    }
}

/// The lookahead offset after the annotations that start at `offset`. Each is
/// `@ [target:] ([...] | Name[<...>](.Name[<...>])* [(...)])`.
pub(crate) fn skip_annotations(p: &Parser, offset: usize) -> usize {
    skip_annotations_with(p, offset, |_, _| true)
}

/// Like [`skip_annotations`], before a type. Parentheses adjoining an
/// annotation name belong to its arguments. A trivia-separated parenthesis
/// needs the type parser's speculative argument parse, so no offset is known.
pub(crate) fn skip_type_annotations(p: &Parser, offset: usize) -> Option<usize> {
    let mut ambiguous = false;
    let after = skip_annotations_with(p, offset, |p, at| {
        let adjoining = p.nth_token_end(at - 1) == p.nth_token_start(at);
        ambiguous |= !adjoining;
        adjoining
    });
    (!ambiguous).then_some(after)
}

/// Whether the token at `offset`, after an annotation's name, opens its
/// arguments. A `(` before `val` or `var` opens a destructuring declaration:
/// `@A (val a, val b) = pair`.
pub(crate) fn annotation_arguments_at(p: &Parser, offset: usize) -> bool {
    p.nth(offset) == SyntaxKind::L_PAREN
        && !matches!(
            p.nth(offset + 1),
            SyntaxKind::KT_VAL_KW | SyntaxKind::KT_VAR_KW
        )
}

fn skip_annotations_with(
    p: &Parser,
    mut offset: usize,
    mut are_args: impl FnMut(&Parser, usize) -> bool,
) -> usize {
    while p.nth(offset) == SyntaxKind::AT {
        offset += 1;
        if p.nth(offset) == SyntaxKind::IDENT && p.nth(offset + 1) == SyntaxKind::COLON {
            offset += 2;
        }
        if p.nth(offset) == SyntaxKind::L_BRACKET {
            offset = p.skip_group(offset);
            continue;
        }
        if p.nth(offset) != SyntaxKind::IDENT {
            continue;
        }
        offset = skip_balanced_angles(p, offset + 1);
        while p.nth(offset) == SyntaxKind::DOT && p.nth(offset + 1) == SyntaxKind::IDENT {
            offset = skip_balanced_angles(p, offset + 2);
        }
        if annotation_arguments_at(p, offset) && are_args(p, offset) {
            offset = p.skip_group(offset);
        }
    }
    offset
}

/// Skip balanced `<...>` type arguments starting at `offset`, if present.
pub(crate) fn skip_balanced_angles(p: &Parser, mut offset: usize) -> usize {
    if p.nth(offset) != SyntaxKind::LT {
        return offset;
    }
    let mut depth = 0usize;
    loop {
        match p.nth(offset) {
            SyntaxKind::LT => depth += 1,
            SyntaxKind::GT => depth -= 1,
            SyntaxKind::L_PAREN | SyntaxKind::L_BRACKET => {
                offset = p.skip_group(offset);
                continue;
            }
            SyntaxKind::EOF | SyntaxKind::SEMICOLON | SyntaxKind::L_BRACE | SyntaxKind::R_BRACE => {
                return offset;
            }
            _ => {}
        }
        offset += 1;
        if depth == 0 {
            return offset;
        }
    }
}

/// Parse the modifiers of a parameter: annotations and
/// the soft keywords that [`is_param_modifier_at`] accepts.
pub(crate) fn parse_param_modifiers(p: &mut Parser) {
    parse_modifiers_while(p, |p| is_param_modifier_at(p, 0));
}

/// Parse annotations and the keywords for which `at_keyword` holds into one
/// `KT_MODIFIER_LIST`, if there are any.
pub(crate) fn parse_modifiers_while(p: &mut Parser, at_keyword: impl Fn(&Parser) -> bool) {
    if !(p.at(SyntaxKind::AT) || at_keyword(p)) {
        return;
    }
    let m = p.start();
    loop {
        if p.at(SyntaxKind::AT) {
            parse_annotation(p);
        } else if at_keyword(p) {
            p.bump();
        } else {
            break;
        }
    }
    m.complete(p, SyntaxKind::KT_MODIFIER_LIST);
}

/// Is the soft keyword at `offset` a modifier of a parameter, rather than its
/// name?
///
/// As in kotlinc, a keyword followed by a token that can only come after the
/// name (or after a type written alone) is not a modifier. Neither is one before
/// a `{`, which starts the body after a list with no `)`.
pub(crate) fn is_param_modifier_at(p: &Parser, offset: usize) -> bool {
    p.nth(offset) == SyntaxKind::IDENT
        && is_modifier_keyword(p.nth_text(offset))
        && !matches!(
            p.nth(offset + 1),
            SyntaxKind::COLON
                | SyntaxKind::COMMA
                | SyntaxKind::EQ
                | SyntaxKind::R_PAREN
                | SyntaxKind::R_BRACKET
                | SyntaxKind::ARROW
                | SyntaxKind::KT_IN_KW
                | SyntaxKind::L_BRACE
        )
}

/// Is the soft keyword at `offset` a modifier in a function-type or a context
/// parameter, where a type may stand without a name? A `suspend` there belongs
/// to the type.
///
/// As in kotlinc, it is one only if a name or another type starts after it;
/// otherwise it begins a type, as in `(value?) -> Unit` or
/// `(value<Int>) -> Unit`.
pub(crate) fn is_typed_param_modifier_at(p: &Parser, offset: usize) -> bool {
    is_param_modifier_at(p, offset)
        && p.nth_text(offset) != "suspend"
        && matches!(
            p.nth(offset + 1),
            SyntaxKind::IDENT
                | SyntaxKind::AT
                | SyntaxKind::L_PAREN
                | SyntaxKind::KT_VAL_KW
                | SyntaxKind::KT_VAR_KW
        )
}

/// Is this identifier a Kotlin soft keyword modifier?
pub(crate) fn is_modifier_keyword(text: &str) -> bool {
    matches!(
        text,
        "public"
            | "private"
            | "protected"
            | "internal"
            | "open"
            | "abstract"
            | "final"
            | "override"
            | "lateinit"
            | "tailrec"
            | "inline"
            | "noinline"
            | "crossinline"
            | "reified"
            | "suspend"
            | "external"
            | "actual"
            | "expect"
            | "inner"
            | "const"
            | "vararg"
            | "operator"
            | "infix"
            | "data"
            | "sealed"
            | "value"
            | "annotation"
            | "enum"
            | "companion"
            | "out"
    )
}

/// Which rule an annotation follows.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum AnnotationKind {
    /// A declaration's or an expression's: `@Name(...)`, `@target:Name(...)` or
    /// `@[A B(...)]`. Each annotation it names is a `KT_ANNOTATION_ENTRY`.
    Declaration,
    /// A type argument's unambiguous annotation, whose names are entries as
    /// in a declaration's.
    Projection,
    /// A type's, whose names stay bare tokens of its `KT_ANNOTATION`.
    /// Trivia-separated parentheses can require speculative argument parsing.
    Type,
}

/// Parse a declaration's or an expression's annotation.
pub(crate) fn parse_annotation(p: &mut Parser) {
    crate::parser::kotlin::driver::run_parse_annotation(p);
}
