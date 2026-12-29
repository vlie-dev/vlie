// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Helpers ===

/// Whether a token of this kind starts an expression. A `*` starts none: only
/// an argument can be spread. Neither does a loop, which has no value.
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

/// Returns `true` when `@` (current token) introduces an annotated trailing lambda:
/// `@Ann { }`, `@Ann(args) { }`, `@[Ann] { }`, or any combo, optionally followed
/// by a label (`label@{ }`).
pub(crate) fn is_annotated_trailing_lambda(p: &Parser) -> bool {
    if !p.at(SyntaxKind::AT) || !matches!(p.nth(1), SyntaxKind::IDENT | SyntaxKind::L_BRACKET) {
        return false;
    }
    let i = crate::parser::kotlin::declarations::skip_annotations(p, 0);
    // After all annotations, either `{` (plain lambda) or `label @ {` (labeled lambda)
    if p.nth(i) == SyntaxKind::L_BRACE {
        return true;
    }
    // labeled lambda: IDENT @ {
    p.nth(i) == SyntaxKind::IDENT
        && p.nth(i + 1) == SyntaxKind::AT
        && p.nth(i + 2) == SyntaxKind::L_BRACE
}

/// Parse value argument list: `(a, b, name = c)` — public for use by declarations.
pub(crate) fn parse_value_arg_list_raw(p: &mut Parser) {
    crate::parser::kotlin::driver::run_parse_value_arg_list(p);
}

/// Reports what follows the expression of a `${ }` interpolation once and
/// skips it up to the closing `}`, the strings in it included. Without that
/// brace nothing is skipped, and the caller reports it as missing. The brace is
/// known to be there, so a skip that stops at its token budget goes on in the
/// next `ERROR` node: resuming inside a nested string would end the outer one.
pub(crate) fn skip_rest_of_interpolation(p: &mut Parser) {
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
    p.skip_fault(|_| {
        let done = rest == 0;
        rest = rest.saturating_sub(1);
        done
    });
}

/// The offset of the `{` of the block that the current token starts as a body,
/// past annotations and one label: `{`, `@Ann {`, `label@ {`.
///
/// A body's braces are a block, and a lambda only when a parameter list with an
/// `->` follows them.
pub(crate) fn body_block_brace(p: &Parser) -> Option<usize> {
    let mut at = crate::parser::kotlin::declarations::skip_annotations(p, 0);
    if p.nth(at) == SyntaxKind::IDENT && p.nth(at + 1) == SyntaxKind::AT {
        at += 2;
    }
    (p.nth(at) == SyntaxKind::L_BRACE && !has_lambda_params(p, at + 1)).then_some(at)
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
        offset = crate::parser::kotlin::declarations::skip_annotations(p, offset);
        match p.nth(offset) {
            SyntaxKind::ARROW => return true,
            SyntaxKind::IDENT => offset += 1,
            SyntaxKind::L_PAREN | SyntaxKind::L_BRACKET => {
                let Some(end) = p.group_end(offset) else {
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
                let Some(end) = p.group_end(offset) else {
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
                let Some(end) = p.group_end(offset) else {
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

/// Parse lambda parameter list: `x, y: Int, (a, b)` or empty (for `{ -> body }`)
pub(crate) fn parse_lambda_param_list(p: &mut Parser) {
    let m = p.start();
    let saved_ctx = p.context_error_code;
    p.context_error_code = Some(DiagnosticKind::KUnexpectedInLambdaParameters);
    crate::parser::kotlin::declarations::parse_comma_list(
        p,
        SyntaxKind::ARROW,
        DiagnosticKind::KUnexpectedInLambdaParameters,
        |p| matches!(p.current(), SyntaxKind::L_BRACE | SyntaxKind::R_BRACE),
        parse_lambda_param,
    );
    p.context_error_code = saved_ctx;
    m.complete(p, SyntaxKind::KT_LAMBDA_PARAM_LIST);
}

/// Parse a single lambda parameter: `x`, `x: Type`, `(a, b): Type`, or `[a, b]: Type`.
fn parse_lambda_param(p: &mut Parser) {
    let m = p.start();
    let before = p.current_pos();
    if p.at(SyntaxKind::AT) {
        // Only a declaration's parameter can have annotations.
        p.error_diagnostic(DiagnosticKind::KUnexpectedInLambdaParameters);
        crate::parser::kotlin::declarations::parse_modifiers_while(p, |_| false);
    }
    if matches!(p.current(), SyntaxKind::L_PAREN | SyntaxKind::L_BRACKET) {
        crate::parser::kotlin::statements::parse_destructuring_decl(p);
    } else if p.at(SyntaxKind::IDENT) || p.current_pos() != before {
        crate::parser::kotlin::declarations::kt_parse_name(p);
    }
    types::parse_type_clause(p);
    m.complete_unless_empty(p, before, SyntaxKind::KT_LAMBDA_PARAM);
}
