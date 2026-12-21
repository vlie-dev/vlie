// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Helpers ===

/// ALLOW_NEWLINE_OPS: operators that continue an expression across newlines.
pub(crate) fn is_allow_newline_op(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::DOT
            | SyntaxKind::SAFE_DOT
            | SyntaxKind::COLON
            | SyntaxKind::KT_AS_KW
            | SyntaxKind::KT_AS_SAFE_KW
            | SyntaxKind::ELVIS
            | SyntaxKind::AMP_AMP
            | SyntaxKind::PIPE_PIPE
    )
}

/// Is the given kind a valid expression start token?
pub(crate) fn is_expr_start(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        // Literals
        SyntaxKind::INT_LITERAL
            | SyntaxKind::LONG_LITERAL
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
        let a = p.start();
        p.bump(); // @
        if p.at(SyntaxKind::L_BRACKET) {
            // @[Ann, Ann2] bracket annotation
            p.bump(); // [
            while !p.at(SyntaxKind::R_BRACKET) && !p.at_end() {
                if p.at(SyntaxKind::IDENT) {
                    p.bump();
                    while p.at(SyntaxKind::DOT) && p.nth(1) == SyntaxKind::IDENT {
                        p.bump();
                        p.bump();
                    }
                    if p.at(SyntaxKind::L_PAREN) {
                        parse_value_arg_list(p);
                    }
                }
                if p.at(SyntaxKind::COMMA) {
                    p.bump();
                } else {
                    break;
                }
            }
            p.kt_expect(SyntaxKind::R_BRACKET);
        } else if p.at(SyntaxKind::IDENT) {
            p.bump();
            while p.at(SyntaxKind::DOT) && p.nth(1) == SyntaxKind::IDENT {
                p.bump();
                p.bump();
            }
            if p.at(SyntaxKind::L_PAREN) {
                parse_value_arg_list(p);
            }
        }
        a.complete(p, SyntaxKind::KT_ANNOTATION);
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
    let mut i = 0usize;
    // Must start with @
    if p.nth(i) != SyntaxKind::AT {
        return false;
    }
    loop {
        if p.nth(i) != SyntaxKind::AT {
            break;
        }
        i += 1; // skip @
        if p.nth(i) == SyntaxKind::L_BRACKET {
            // @[Ann, Ann2] bracket annotation syntax — skip to matching ]
            i += 1; // skip [
            let mut depth = 1u32;
            while !matches!(p.nth(i), SyntaxKind::EOF) && depth > 0 {
                match p.nth(i) {
                    SyntaxKind::L_BRACKET => depth += 1,
                    SyntaxKind::R_BRACKET => depth -= 1,
                    _ => {}
                }
                i += 1;
            }
        } else if p.nth(i) == SyntaxKind::IDENT {
            i += 1; // skip annotation name
            // optional qualified tail .Name
            while p.nth(i) == SyntaxKind::DOT && p.nth(i + 1) == SyntaxKind::IDENT {
                i += 2;
            }
            // optional (args)
            if p.nth(i) == SyntaxKind::L_PAREN {
                i += 1;
                let mut depth = 1u32;
                while !matches!(p.nth(i), SyntaxKind::EOF) && depth > 0 {
                    match p.nth(i) {
                        SyntaxKind::L_PAREN => depth += 1,
                        SyntaxKind::R_PAREN => depth -= 1,
                        _ => {}
                    }
                    i += 1;
                }
            }
        } else {
            return false;
        }
    }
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
        while !p.at(SyntaxKind::R_PAREN) && !p.at_end() {
            let before = p.current_pos();
            parse_value_arg(p);
            if !p.at(SyntaxKind::R_PAREN) && !p.eat(SyntaxKind::COMMA) && p.current_pos() == before
            {
                // Recovery: if we didn't advance and no comma, skip the stuck token
                p.error_context_diagnostic(DiagnosticKind::KUnexpectedInCallArguments);
                p.bump_any();
            }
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
                p.with_disabled_newlines(|p| {
                    if !p.at(SyntaxKind::TEMPLATE_ENTRY_END) {
                        parse_expr(p);
                    }
                });
                if p.context_error_code.is_none() {
                    p.context_error_code = Some(DiagnosticKind::KUnexpectedInStringTemplate);
                }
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
    if has_lambda_params(p) {
        parse_lambda_param_list(p);
        p.bump(); // ->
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
        p.with_newlines_reset(|p| crate::parser::kotlin::statements::parse_statements(p));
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

/// Scan ahead to detect lambda parameters (look for `->` without nested braces).
pub(crate) fn has_lambda_params(p: &mut Parser) -> bool {
    let cp = p.checkpoint();
    let mut depth = 0u32;
    let mut tokens = 0u32;
    while !p.at_end() && tokens < 200 {
        match p.current() {
            SyntaxKind::ARROW if depth == 0 => {
                p.rollback(cp);
                return true;
            }
            SyntaxKind::L_PAREN | SyntaxKind::L_BRACKET | SyntaxKind::LT => depth += 1,
            SyntaxKind::R_PAREN | SyntaxKind::R_BRACKET | SyntaxKind::GT => {
                depth = depth.saturating_sub(1);
            }
            SyntaxKind::L_BRACE | SyntaxKind::R_BRACE => {
                // Nested brace means no params at this level
                p.rollback(cp);
                return false;
            }
            // Declaration keywords can only appear in statements, not lambda parameters.
            // If we see these at depth 0, we're past the parameter section.
            SyntaxKind::KT_VAL_KW
            | SyntaxKind::KT_VAR_KW
            | SyntaxKind::KT_FUN_KW
            | SyntaxKind::KT_CLASS_KW
            | SyntaxKind::KT_INTERFACE_KW
            | SyntaxKind::KT_OBJECT_KW
            | SyntaxKind::KT_TYPEALIAS_KW
            | SyntaxKind::KT_FOR_KW
            | SyntaxKind::KT_WHILE_KW
            | SyntaxKind::KT_DO_KW
            | SyntaxKind::KT_IF_KW
            | SyntaxKind::KT_WHEN_KW
            | SyntaxKind::KT_RETURN_KW
            | SyntaxKind::KT_THROW_KW
            | SyntaxKind::KT_TRY_KW
                if depth == 0 =>
            {
                p.rollback(cp);
                return false;
            }
            _ => {}
        }
        p.bump_any();
        tokens += 1;
    }
    p.rollback(cp);
    false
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
    if p.at(SyntaxKind::ARROW)
        || p.at(SyntaxKind::COMMA)
        || p.at_end()
        || matches!(p.current(), SyntaxKind::L_BRACE | SyntaxKind::R_BRACE)
    {
        return;
    }
    let rec = p.start();
    while !p.at(SyntaxKind::ARROW)
        && !p.at(SyntaxKind::COMMA)
        && !p.at_end()
        && !matches!(p.current(), SyntaxKind::L_BRACE | SyntaxKind::R_BRACE)
    {
        p.bump_any();
    }
    rec.complete(p, SyntaxKind::ERROR);
}

/// Parse a single lambda parameter: `x`, `x: Type`, `(a, b): Type`, or `[a, b]: Type`.
pub(crate) fn parse_lambda_param(p: &mut Parser) {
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
}
