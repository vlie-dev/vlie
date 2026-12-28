// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;
use crate::parser::core::SkipEnd;

// === Helpers ===

/// Is the given kind a valid expression start token?
pub(crate) fn is_expr_start(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        // Literals
        SyntaxKind::INT_LITERAL
            | SyntaxKind::LONG_LITERAL
            | SyntaxKind::UINT_LITERAL
            | SyntaxKind::ULONG_LITERAL
            | SyntaxKind::FLOAT_LITERAL
            | SyntaxKind::DOUBLE_LITERAL
            | SyntaxKind::CHAR_LITERAL
            | SyntaxKind::STRING_LITERAL
            | SyntaxKind::TEXT_BLOCK
            // Identifiers
            | SyntaxKind::IDENT
            // Prefix operators
            | SyntaxKind::PLUS
            | SyntaxKind::MINUS
            | SyntaxKind::BANG
            | SyntaxKind::BANG_BANG
            | SyntaxKind::PLUS_PLUS
            | SyntaxKind::MINUS_MINUS
            // Parenthesized
            | SyntaxKind::L_PAREN
            // Collection literal
            | SyntaxKind::L_BRACKET
            // Lambda
            | SyntaxKind::L_BRACE
            // Keywords that start expressions
            | SyntaxKind::KT_IF_KW
            | SyntaxKind::KT_WHEN_KW
            | SyntaxKind::KT_TRY_KW
            | SyntaxKind::KT_OBJECT_KW
            | SyntaxKind::KT_FUN_KW
            | SyntaxKind::KT_THIS_KW
            | SyntaxKind::KT_SUPER_KW
            | SyntaxKind::KT_RETURN_KW
            | SyntaxKind::KT_THROW_KW
            | SyntaxKind::KT_BREAK_KW
            | SyntaxKind::KT_CONTINUE_KW
            | SyntaxKind::KT_TRUE_KW
            | SyntaxKind::KT_FALSE_KW
            | SyntaxKind::KT_NULL_KW
            // Callable reference
            | SyntaxKind::COLON_COLON
            // Annotation
            | SyntaxKind::AT
            // Spread
            | SyntaxKind::STAR
            // String template
            | SyntaxKind::STRING_TEMPLATE_START
            | SyntaxKind::INTERPOLATION_PREFIX
    )
}

/// Check if current IDENT is a label (followed by @ with no space).
pub(crate) fn is_label(p: &Parser) -> bool {
    // A label is `name@` with NO whitespace between the identifier and `@`.
    // `suspend @Ann { }` must NOT be treated as a label — the space means
    // `suspend` is a function call with `@Ann { }` as a trailing annotated lambda.
    p.at(SyntaxKind::IDENT) && p.nth(1) == SyntaxKind::AT && p.current_and_next_adjacent()
}

pub(crate) fn is_trailing_labeled_lambda_start(p: &Parser) -> bool {
    p.at(SyntaxKind::IDENT) && p.nth(1) == SyntaxKind::AT && p.nth(2) == SyntaxKind::L_BRACE
}

pub(crate) fn parse_trailing_labeled_lambda(p: &mut Parser) {
    let lbl = p.start();
    crate::parser::kotlin::declarations::kt_parse_name(p); // label name
    p.bump(); // @
    parse_lambda(p);
    lbl.complete(p, SyntaxKind::KT_LABELED_EXPR);
}

pub(crate) fn parse_annotated_trailing_lambda(p: &mut Parser) {
    let saved_ctx = p.context_error_code;
    if p.context_error_code.is_none() {
        p.context_error_code = Some(DiagnosticKind::KUnexpectedInAnnotationArgument);
    }
    let ann_m = p.start();
    while p.at(SyntaxKind::AT) {
        crate::parser::kotlin::declarations::parse_annotation(p);
    }
    if is_trailing_labeled_lambda_start(p) {
        parse_trailing_labeled_lambda(p);
    } else {
        parse_lambda(p);
    }
    ann_m.complete(p, SyntaxKind::KT_ANNOTATED_EXPR);
    p.context_error_code = saved_ctx;
}

/// Returns `true` when `@` (current token) introduces an annotated trailing lambda:
/// `@Ann { }`, `@Ann(args) { }`, `@[Ann] { }`, or any combo, optionally followed
/// by a label (`label@{ }`).
pub(crate) fn is_annotated_trailing_lambda(p: &Parser) -> bool {
    if !p.at(SyntaxKind::AT) || !matches!(p.nth(1), SyntaxKind::IDENT | SyntaxKind::L_BRACKET) {
        return false;
    }
    let i = crate::parser::kotlin::statements::skip_annotations(p, 0);
    // After all annotations, either `{` (plain lambda) or `label @ {` (labeled lambda)
    if p.nth(i) == SyntaxKind::L_BRACE {
        return true;
    }
    // labeled lambda: IDENT @ {
    p.nth(i) == SyntaxKind::IDENT
        && p.nth(i + 1) == SyntaxKind::AT
        && p.nth(i + 2) == SyntaxKind::L_BRACE
}

/// Parse an expression right after the `(`, the `[` or the `,` of the list it
/// stands in. There is none where a declaration shows the list was never
/// closed.
pub(crate) fn parse_enclosed_expr(p: &mut Parser) -> Option<CompletedMarker> {
    if crate::parser::kotlin::statements::at_declaration_after_unclosed_list(p) {
        return None;
    }
    parse_expr(p)
}

/// Parse value argument list: `(a, b, name = c)` — public for use by declarations.
pub(crate) fn parse_value_arg_list_raw(p: &mut Parser) {
    parse_value_arg_list(p);
}

/// Parse value argument list: `(a, b, name = c)`
pub(crate) fn parse_value_arg_list(p: &mut Parser) {
    let saved_ctx = p.context_error_code;
    let m = p.start();
    p.with_disabled_newlines(|p| {
        if p.context_error_code.is_none() {
            p.context_error_code = Some(DiagnosticKind::KUnexpectedInCallArguments);
        }
        p.kt_expect(SyntaxKind::L_PAREN);
        // Whether the last token read, the `(` or a `,`, opens the place of
        // one more argument.
        let mut in_argument_place = true;
        // A declaration in the place of an argument, the first one included,
        // ends a list that was never closed.
        while !p.at(SyntaxKind::R_PAREN)
            && !p.at_end()
            && !crate::parser::kotlin::statements::at_declaration_after_unclosed_list(p)
        {
            let before = p.current_pos();
            parse_value_arg(p);
            in_argument_place = p.eat(SyntaxKind::COMMA);
            if in_argument_place || p.at(SyntaxKind::R_PAREN) {
                continue;
            }
            // The list was never closed: what follows is not an argument.
            if matches!(
                p.current(),
                SyntaxKind::SEMICOLON
                    | SyntaxKind::R_BRACE
                    | SyntaxKind::TEMPLATE_ENTRY_END
                    | SyntaxKind::STRING_TEMPLATE_END
            ) {
                break;
            }
            if p.current_pos() == before {
                // Recovery: if we didn't advance and no comma, skip the stuck token
                p.error_and_bump_context_diagnostic(DiagnosticKind::KUnexpectedInCallArguments);
            }
        }
        // kotlinc counts an argument in that place, whatever ends the list.
        // The missing `)` reports the error.
        if in_argument_place && !p.at(SyntaxKind::R_PAREN) {
            let argument = p.start();
            let absent = p.start();
            absent.complete(p, SyntaxKind::ERROR);
            argument.complete(p, SyntaxKind::KT_VALUE_ARG);
        }
        if p.context_error_code.is_none() {
            p.context_error_code = Some(DiagnosticKind::KUnexpectedInCallArguments);
        }
        p.kt_expect(SyntaxKind::R_PAREN);
    });
    m.complete(p, SyntaxKind::KT_VALUE_ARG_LIST);
    p.context_error_code = saved_ctx;
}

/// Parse a single value argument: `name = expr` or just `expr`
pub(crate) fn parse_value_arg(p: &mut Parser) {
    let m = p.start();
    // Check for named argument: `name = `
    if p.at(SyntaxKind::IDENT) && p.nth(1) == SyntaxKind::EQ {
        // The argument label references a parameter name → KT_NAME_REF.
        crate::parser::kotlin::declarations::kt_parse_name_ref(p);
        p.bump(); // =
    }
    // Emit a diagnostic when the argument expression is absent (e.g. `f(, 2)` or `f(name =, 2)`).
    // Insert a zero-width ERROR node so HIR maps the Missing argument expression directly to
    // it instead of `@None` — without one, HIR has nothing to point Missing at.
    if parse_expr(p).is_none() {
        p.error_diagnostic(DiagnosticKind::KEmptyCallArgument);
        let err = p.start();
        err.complete(p, SyntaxKind::ERROR);
    }
    m.complete(p, SyntaxKind::KT_VALUE_ARG);
}

/// Parse a string template expression.
///
/// The lexer emits: STRING_TEMPLATE_START (STRING_TEMPLATE_PART | STRING_REF |
/// TEMPLATE_ENTRY_START expr TEMPLATE_ENTRY_END)* STRING_TEMPLATE_END
pub(crate) fn parse_string_template(p: &mut Parser) -> CompletedMarker {
    let m = p.start();
    p.bump(); // STRING_TEMPLATE_START
    parse_string_template_body(p);
    m.complete(p, SyntaxKind::KT_STRING_TEMPLATE_EXPR)
}

/// Parse string template body (everything after STRING_TEMPLATE_START).
pub(crate) fn parse_string_template_inner(p: &mut Parser) {
    let saved_ctx = p.context_error_code;
    if p.context_error_code.is_none() {
        p.context_error_code = Some(DiagnosticKind::KUnexpectedInStringTemplate);
    }
    p.kt_expect(SyntaxKind::STRING_TEMPLATE_START);
    parse_string_template_body(p);
    p.context_error_code = saved_ctx;
}

/// Parse string template content: parts, refs, interpolations, until end.
pub(crate) fn parse_string_template_body(p: &mut Parser) {
    let saved_ctx = p.context_error_code;
    if p.context_error_code.is_none() {
        p.context_error_code = Some(DiagnosticKind::KUnexpectedInStringTemplate);
    }
    loop {
        match p.current() {
            SyntaxKind::STRING_TEMPLATE_PART | SyntaxKind::STRING_REF => {
                p.bump();
            }
            SyntaxKind::TEMPLATE_ENTRY_START => {
                p.bump(); // ${
                // A newline counts as it does in the code around the string.
                if !p.at(SyntaxKind::TEMPLATE_ENTRY_END) {
                    parse_expr(p);
                }
                if p.context_error_code.is_none() {
                    p.context_error_code = Some(DiagnosticKind::KUnexpectedInStringTemplate);
                }
                skip_rest_of_interpolation(p);
                p.kt_expect(SyntaxKind::TEMPLATE_ENTRY_END);
            }
            SyntaxKind::TEMPLATE_ENTRY_END => {
                p.error_diagnostic(DiagnosticKind::KUnexpectedInStringTemplate);
                p.bump();
            }
            SyntaxKind::STRING_TEMPLATE_END => {
                p.bump();
                break;
            }
            SyntaxKind::EOF => break,
            _ => {
                // Unexpected token inside string template — error recovery
                p.error_and_bump_diagnostic(DiagnosticKind::KUnexpectedInStringTemplate);
            }
        }
    }
    p.context_error_code = saved_ctx;
}

/// Reports what follows the expression of a `${ }` interpolation once and
/// skips it up to the closing `}`, the strings in it included. Without that
/// brace nothing is skipped, and the caller reports it as missing. The brace is
/// known to be there, so a skip that stops at its token budget goes on in the
/// next `ERROR` node: resuming inside a nested string would end the outer one.
fn skip_rest_of_interpolation(p: &mut Parser) {
    let mut strings = 0usize;
    let mut rest = 0;
    loop {
        match p.nth(rest) {
            SyntaxKind::TEMPLATE_ENTRY_END if strings == 0 => break,
            SyntaxKind::STRING_TEMPLATE_START => strings += 1,
            SyntaxKind::STRING_TEMPLATE_END if strings == 0 => return,
            SyntaxKind::STRING_TEMPLATE_END => strings -= 1,
            SyntaxKind::EOF => return,
            _ => {}
        }
        rest += 1;
    }
    if rest == 0 {
        return;
    }
    p.error_diagnostic(DiagnosticKind::KUnexpectedInStringTemplate);
    let mut at_closing_brace = |_: &Parser| {
        let done = rest == 0;
        rest = rest.saturating_sub(1);
        done
    };
    while p.skip_to_recovery_point(&mut at_closing_brace) == SkipEnd::Budget {}
}

/// Parse a lambda expression: `{ [params ->] body }`
///
/// Parameter detection: scan ahead for `->` to determine if `{ x, y -> ... }` or `{ expr }`.
pub(crate) fn parse_lambda(p: &mut Parser) -> CompletedMarker {
    let saved_ctx = p.context_error_code;
    if p.context_error_code.is_none() {
        p.context_error_code = Some(DiagnosticKind::KUnexpectedInLambdaBody);
    }
    let m = p.start();
    p.kt_expect(SyntaxKind::L_BRACE);

    // Check if this lambda has parameters (look for `->` before any `{` or `}`)
    if has_lambda_params(p, 0) {
        parse_lambda_param_list(p);
        p.kt_expect_in(SyntaxKind::ARROW, DiagnosticKind::KExpectedArrow);
        p.context_error_code = None;
    }

    // Body: parse statements wrapped in KT_BLOCK.
    // Reset no_trailing_lambda: trailing lambdas inside a nested lambda body are always
    // allowed, regardless of whether the outer expression suppressed them (e.g. delegation).
    {
        let bm = p.start();
        let saved = p.no_trailing_lambda;
        p.no_trailing_lambda = false;
        if p.context_error_code.is_none() {
            p.context_error_code = Some(DiagnosticKind::KUnexpectedInLambdaBody);
        }
        p.with_local_body(|p| {
            p.with_newlines_reset(crate::parser::kotlin::statements::parse_statements);
        });
        p.no_trailing_lambda = saved;
        bm.complete(p, SyntaxKind::KT_BLOCK);
    }
    p.context_error_code = Some(DiagnosticKind::KExpectedRBrace);
    p.kt_expect(SyntaxKind::R_BRACE);
    p.context_error_code = None;
    let cm = m.complete(p, SyntaxKind::KT_LAMBDA_EXPR);
    p.context_error_code = saved_ctx;
    cm
}

/// Whether a lambda's `{` is followed by a parameter list: comma-separated
/// names or destructuring patterns, each with an optional type, then `->`.
///
/// Reading the list's shape, and not just looking for an `->`, keeps the arrow
/// of a function type out of it: `{ check(a < b); a as? (Int) -> Int }` has
/// none. No expression has a comma after its first name, so a list that is
/// malformed after a comma only needs an `->` further on.
pub(crate) fn has_lambda_params(p: &Parser, mut offset: usize) -> bool {
    let mut after_comma = false;
    loop {
        offset = crate::parser::kotlin::statements::skip_annotations(p, offset);
        match p.nth(offset) {
            SyntaxKind::ARROW => return true,
            SyntaxKind::IDENT => offset += 1,
            SyntaxKind::L_PAREN | SyntaxKind::L_BRACKET => {
                let Some(end) = skip_brackets(p, offset) else {
                    return false;
                };
                offset = end;
            }
            _ => return after_comma && arrow_follows(p, offset),
        }
        match p.nth(offset) {
            SyntaxKind::ARROW => return true,
            SyntaxKind::COMMA => {
                offset += 1;
                after_comma = true;
            }
            SyntaxKind::COLON => return type_list_ends_with_arrow(p, offset + 1),
            _ => return after_comma && arrow_follows(p, offset),
        }
    }
}

/// Whether an `->` outside every bracket comes before the next brace or `;`.
fn arrow_follows(p: &Parser, mut offset: usize) -> bool {
    loop {
        match p.nth(offset) {
            SyntaxKind::ARROW => return true,
            SyntaxKind::L_PAREN | SyntaxKind::L_BRACKET => {
                let Some(end) = skip_brackets(p, offset) else {
                    return false;
                };
                offset = end;
            }
            SyntaxKind::L_BRACE | SyntaxKind::R_BRACE | SyntaxKind::SEMICOLON | SyntaxKind::EOF => {
                return false;
            }
            _ => offset += 1,
        }
    }
}

/// Whether an `->` outside every bracket follows a parameter's type, which
/// starts at `offset`. A type holds no statement and no brace. The arrow of a
/// function type counts too: `{ a: (Int) -> Unit }` lacks the lambda's own,
/// as kotlinc reads it.
fn type_list_ends_with_arrow(p: &Parser, mut offset: usize) -> bool {
    let mut angles = 0u32;
    loop {
        match p.nth(offset) {
            SyntaxKind::ARROW if angles == 0 => return true,
            SyntaxKind::LT => angles += 1,
            SyntaxKind::GT => angles = angles.saturating_sub(1),
            SyntaxKind::L_PAREN | SyntaxKind::L_BRACKET => {
                let Some(end) = skip_brackets(p, offset) else {
                    return false;
                };
                offset = end;
                continue;
            }
            SyntaxKind::IDENT
            | SyntaxKind::DOT
            | SyntaxKind::SAFE_DOT
            | SyntaxKind::QUESTION
            | SyntaxKind::COMMA
            | SyntaxKind::COLON
            | SyntaxKind::STAR
            | SyntaxKind::AMP
            | SyntaxKind::AT
            | SyntaxKind::KT_IN_KW
            | SyntaxKind::ARROW => {}
            _ => return false,
        }
        offset += 1;
    }
}

/// The offset after the bracketed group opening at `offset`, or `None` when
/// nothing closes it.
fn skip_brackets(p: &Parser, mut offset: usize) -> Option<usize> {
    let mut depth = 0u32;
    loop {
        match p.nth(offset) {
            SyntaxKind::L_PAREN | SyntaxKind::L_BRACKET => depth += 1,
            SyntaxKind::R_PAREN | SyntaxKind::R_BRACKET => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(offset + 1);
                }
            }
            SyntaxKind::EOF => return None,
            _ => {}
        }
        offset += 1;
    }
}

/// Parse lambda parameter list: `x, y: Int, (a, b)` or empty (for `{ -> body }`)
pub(crate) fn parse_lambda_param_list(p: &mut Parser) {
    let m = p.start();
    let saved_ctx = p.context_error_code;
    p.context_error_code = Some(DiagnosticKind::KUnexpectedInLambdaParameters);
    // Empty param list: `{ -> ... }`
    if !p.at(SyntaxKind::ARROW) {
        let before = p.current_pos();
        parse_lambda_param(p);
        if p.current_pos() == before {
            // Param made no progress — skip stuck tokens to reach `->` or `,`
            skip_to_lambda_param_recovery(p);
        }
        while p.eat(SyntaxKind::COMMA) {
            // Trailing comma: if next is `->`, stop
            if p.at(SyntaxKind::ARROW) {
                break;
            }
            let before = p.current_pos();
            parse_lambda_param(p);
            if p.current_pos() == before {
                skip_to_lambda_param_recovery(p);
            }
        }
    }
    p.context_error_code = saved_ctx;
    m.complete(p, SyntaxKind::KT_LAMBDA_PARAM_LIST);
}

/// Skip stuck tokens after a failed lambda param up to `->` or `,`.
fn skip_to_lambda_param_recovery(p: &mut Parser) {
    p.skip_to_recovery_point(|p| {
        matches!(
            p.current(),
            SyntaxKind::ARROW | SyntaxKind::COMMA | SyntaxKind::L_BRACE | SyntaxKind::R_BRACE
        )
    });
}

/// Parse a single lambda parameter: `x`, `x: Type`, `(a, b): Type`, or `[a, b]: Type`.
pub(crate) fn parse_lambda_param(p: &mut Parser) {
    let saved_ctx = p.context_error_code;
    let m = p.start();
    if matches!(p.current(), SyntaxKind::L_PAREN | SyntaxKind::L_BRACKET) {
        // Destructuring: (a, b), [a, b], or (val a, val b).
        let (close, expected_close) = if p.at(SyntaxKind::L_BRACKET) {
            (SyntaxKind::R_BRACKET, DiagnosticKind::KExpectedRBracket)
        } else {
            (SyntaxKind::R_PAREN, DiagnosticKind::KExpectedRParen)
        };
        let destr = p.start();
        p.with_disabled_newlines(|p| {
            p.bump();
            // Recovery stops at `->` so an unclosed pattern never swallows the lambda arrow
            // the caller expects next.
            while !p.at(close) && !p.at(SyntaxKind::ARROW) && !p.at_end() {
                let before = p.current_pos();
                let component = p.start();
                // Optional modifiers/annotations before the entry name (e.g. `private inline a`).
                // PSI: VALUE_PARAMETER(MODIFIER_LIST(private, inline), IDENTIFIER(a))
                // Guard: a modifier keyword is only a modifier here if it is followed by ANOTHER
                // modifier/annotation OR by a non-modifier IDENT (the actual entry name).
                // If the modifier keyword is followed by `,`, `)`, `]`, `->`, `=` or `:`, it IS
                // the entry name.
                let has_leading_modifier = p.at(SyntaxKind::AT)
                    || (p.at(SyntaxKind::IDENT)
                        && crate::parser::kotlin::declarations::is_modifier_keyword_pub(
                            p.current_text(),
                        )
                        && !matches!(
                            p.nth(1),
                            SyntaxKind::COMMA
                                | SyntaxKind::R_PAREN
                                | SyntaxKind::R_BRACKET
                                | SyntaxKind::ARROW
                                | SyntaxKind::EQ
                                | SyntaxKind::COLON
                        ));
                if has_leading_modifier {
                    let mod_m = p.start();
                    loop {
                        if p.at(SyntaxKind::AT) {
                            crate::parser::kotlin::declarations::parse_annotation(p);
                        } else if p.at(SyntaxKind::IDENT)
                            && crate::parser::kotlin::declarations::is_modifier_keyword_pub(
                                p.current_text(),
                            )
                            && !matches!(
                                p.nth(1),
                                SyntaxKind::COMMA
                                    | SyntaxKind::R_PAREN
                                    | SyntaxKind::R_BRACKET
                                    | SyntaxKind::ARROW
                                    | SyntaxKind::EQ
                                    | SyntaxKind::COLON
                            )
                        {
                            p.bump(); // modifier keyword
                        } else {
                            break;
                        }
                    }
                    mod_m.complete(p, SyntaxKind::KT_MODIFIER_LIST);
                }
                // Optional val/var (name-based destructuring)
                if p.at(SyntaxKind::KT_VAL_KW) || p.at(SyntaxKind::KT_VAR_KW) {
                    p.bump();
                }
                if p.at(SyntaxKind::IDENT) {
                    crate::parser::kotlin::declarations::kt_parse_name(p);
                }
                // Optional type: `: Type`
                if p.eat(SyntaxKind::COLON) {
                    types::parse_type(p);
                }
                // Optional selected property for name-based destructuring:
                // `local: Type = selectedProperty`.
                if p.eat(SyntaxKind::EQ) {
                    p.context_error_code = Some(DiagnosticKind::KExpectedIdentifier);
                    crate::parser::kotlin::declarations::kt_parse_name_ref(p);
                    p.context_error_code = Some(DiagnosticKind::KUnexpectedInLambdaParameters);
                }
                if p.current_pos() == before {
                    component.abandon(p);
                } else {
                    component.complete(p, SyntaxKind::KT_DESTRUCTURING_COMPONENT);
                }
                if !p.at(close) && !p.eat(SyntaxKind::COMMA) && p.current_pos() == before {
                    p.error_diagnostic(DiagnosticKind::KUnexpectedInDestructuringPattern);
                    p.bump_any();
                }
            }
            p.kt_expect_in(close, expected_close);
        });
        destr.complete(p, SyntaxKind::KT_DESTRUCTURING_DECL);
    } else {
        if p.context_error_code.is_none() {
            p.context_error_code = Some(DiagnosticKind::KExpectedIdentifier);
        }
        crate::parser::kotlin::declarations::kt_parse_name(p);
        if p.context_error_code.is_none() {
            p.context_error_code = Some(DiagnosticKind::KExpectedIdentifier);
        }
    }
    // Optional type annotation
    if p.eat(SyntaxKind::COLON) {
        types::parse_type(p);
    }
    m.complete(p, SyntaxKind::KT_LAMBDA_PARAM);
    p.context_error_code = saved_ctx;
}
