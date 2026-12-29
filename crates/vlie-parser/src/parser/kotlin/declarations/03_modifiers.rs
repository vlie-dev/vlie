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
    let mut consumed = ConsumedModifiers::default();
    if !is_modifier_start(p) {
        return consumed;
    }
    let m = p.start();
    while is_modifier_start(p) {
        if p.at(SyntaxKind::AT) {
            parse_annotation(p);
            continue;
        }
        match p.current_text() {
            "abstract" => consumed.is_abstract = true,
            "external" | "expect" => consumed.is_bodiless = true,
            "const" => consumed.is_const = true,
            "inline" => consumed.is_inline = true,
            "enum" => consumed.is_enum = true,
            _ => {}
        }
        p.bump();
    }
    m.complete(p, SyntaxKind::KT_MODIFIER_LIST);
    consumed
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

/// Like [`skip_annotations`], before a type: a `(...)` that starts a function
/// type is the type's, and not an annotation's arguments.
pub(crate) fn skip_type_annotations(p: &Parser, offset: usize) -> usize {
    skip_annotations_with(p, offset, |p, at| !types::looks_like_function_type(p, at))
}

fn skip_annotations_with(
    p: &Parser,
    mut offset: usize,
    are_args: impl Fn(&Parser, usize) -> bool,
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
        if p.nth(offset) == SyntaxKind::L_PAREN && are_args(p, offset) {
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
/// name (or after a type written alone) is not a modifier.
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

/// Parse a declaration's or an expression's annotation: `@Name(...)`,
/// `@target:Name(...)` or `@[A B(...)]`. Each annotation it names is a
/// `KT_ANNOTATION_ENTRY`.
pub(crate) fn parse_annotation(p: &mut Parser) {
    parse_entry_annotation(p, |_| true);
}

/// Parse the annotation of a type argument, whose names are entries as in a
/// declaration's. A `(...)` that starts a function type is the type's.
pub(crate) fn parse_projection_annotation(p: &mut Parser) {
    parse_entry_annotation(p, |p| !types::looks_like_function_type(p, 0));
}

fn parse_entry_annotation(p: &mut Parser, at_args: impl Fn(&Parser) -> bool) {
    parse_annotation_of(p, |p| {
        let m = p.start();
        parse_annotation_name(p, |p| {
            kt_parse_name_ref(p);
        });
        if p.at(SyntaxKind::L_PAREN) && at_args(p) {
            parse_annotation_args(p);
        }
        m.complete(p, SyntaxKind::KT_ANNOTATION_ENTRY);
    });
}

/// Parse a type's annotation, whose names stay bare tokens of its
/// `KT_ANNOTATION`. A `(...)` that starts a function type is the type's, and
/// not the annotation's arguments: `@Foo () -> Unit`.
pub(crate) fn parse_type_annotation(p: &mut Parser) {
    parse_annotation_of(p, |p| {
        parse_annotation_name(p, |p| p.bump());
        if p.at(SyntaxKind::L_PAREN) && !types::looks_like_function_type(p, 0) {
            parse_annotation_args(p);
        }
    });
}

/// Parse `@`, an optional use-site target, and either one `entry` or a
/// bracketed list of them, which has no commas and holds at least one.
fn parse_annotation_of(p: &mut Parser, entry: impl Fn(&mut Parser)) {
    let m = p.start();
    p.bump(); // @
    if p.at(SyntaxKind::IDENT) && p.nth(1) == SyntaxKind::COLON {
        p.bump(); // target
        p.bump(); // :
    }
    if p.eat(SyntaxKind::L_BRACKET) {
        if !p.at(SyntaxKind::IDENT) {
            p.error_diagnostic(DiagnosticKind::KAnnotationWithoutName);
        }
        while p.at(SyntaxKind::IDENT) {
            entry(p);
            if p.at(SyntaxKind::COMMA) {
                p.error_and_bump_diagnostic(DiagnosticKind::KExpectedRBracket);
            }
        }
        p.kt_expect_in(SyntaxKind::R_BRACKET, DiagnosticKind::KExpectedRBracket);
    } else if p.at(SyntaxKind::IDENT) {
        entry(p);
    } else {
        p.error_diagnostic(DiagnosticKind::KAnnotationWithoutName);
    }
    m.complete(p, SyntaxKind::KT_ANNOTATION);
}

/// Parse the qualified name of an annotation, each `segment` with its type
/// arguments.
fn parse_annotation_name(p: &mut Parser, segment: impl Fn(&mut Parser)) {
    loop {
        segment(p);
        if p.at(SyntaxKind::LT) {
            types::parse_type_arg_list(p);
        }
        if !(p.at(SyntaxKind::DOT) && p.nth(1) == SyntaxKind::IDENT) {
            return;
        }
        p.bump(); // .
    }
}

fn parse_annotation_args(p: &mut Parser) {
    let saved = p.context_error_code;
    if saved.is_none() {
        p.context_error_code = Some(DiagnosticKind::KUnexpectedInAnnotationArgument);
    }
    expressions::parse_value_arg_list_raw(p);
    p.context_error_code = saved;
}
