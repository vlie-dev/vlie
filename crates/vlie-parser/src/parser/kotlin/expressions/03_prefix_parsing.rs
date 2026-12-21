// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Prefix Parsing ===

/// Representative (not exhaustive) set of tokens that can start a Kotlin
/// expression — attached only to give `vlie check`'s AI-agent output mode
/// (issue #318) a non-trivial `expected_tokens` hint at the "missing operand
/// after a prefix operator" recovery points below. Never consulted for actual
/// parsing decisions.
pub(super) const EXPR_START_TOKENS: &[SyntaxKind] = &[
    SyntaxKind::IDENT,
    SyntaxKind::INT_LITERAL,
    SyntaxKind::STRING_LITERAL,
    SyntaxKind::L_PAREN,
    SyntaxKind::KT_THIS_KW,
    SyntaxKind::KT_SUPER_KW,
    SyntaxKind::MINUS,
    SyntaxKind::PLUS,
    SyntaxKind::BANG,
];

/// Parse prefix expression or primary.
pub(crate) fn parse_prefix(p: &mut Parser) -> Option<CompletedMarker> {
    match p.current() {
        // Unary prefix: +, -, !, ++, --
        SyntaxKind::PLUS | SyntaxKind::MINUS | SyntaxKind::BANG => {
            let m = p.start();
            p.bump();
            if expr_bp(p, 29).is_none() {
                // Missing operand — emit diagnostic + empty ERROR node.
                let em = p.start();
                p.error_diagnostic_expecting(
                    DiagnosticKind::KUnexpectedInExpression,
                    EXPR_START_TOKENS,
                );
                em.complete(p, SyntaxKind::ERROR);
            }
            Some(m.complete(p, SyntaxKind::KT_UNARY_EXPR))
        }
        // `!!` in prefix position means two logical NOT operators: `!(!expr)`
        SyntaxKind::BANG_BANG => {
            let m = p.start();
            p.bump_split(SyntaxKind::BANG, SyntaxKind::BANG);
            if expr_bp(p, 29).is_none() {
                let em = p.start();
                p.error_diagnostic_expecting(
                    DiagnosticKind::KUnexpectedInExpression,
                    EXPR_START_TOKENS,
                );
                em.complete(p, SyntaxKind::ERROR);
            }
            Some(m.complete(p, SyntaxKind::KT_UNARY_EXPR))
        }
        SyntaxKind::PLUS_PLUS | SyntaxKind::MINUS_MINUS => {
            let m = p.start();
            p.bump();
            if expr_bp(p, 29).is_none() {
                let em = p.start();
                p.error_diagnostic_expecting(
                    DiagnosticKind::KUnexpectedInExpression,
                    EXPR_START_TOKENS,
                );
                em.complete(p, SyntaxKind::ERROR);
            }
            Some(m.complete(p, SyntaxKind::KT_UNARY_EXPR))
        }
        // Spread: *array (only valid in argument position, but we parse it generally)
        SyntaxKind::STAR => {
            let m = p.start();
            p.bump();
            if parse_expr(p).is_none() {
                let em = p.start();
                p.error_diagnostic_expecting(
                    DiagnosticKind::KUnexpectedInExpression,
                    EXPR_START_TOKENS,
                );
                em.complete(p, SyntaxKind::ERROR);
            }
            Some(m.complete(p, SyntaxKind::KT_SPREAD_EXPR))
        }
        // Labeled expression: label@ expr
        SyntaxKind::IDENT if is_label(p) => {
            let m = p.start();
            crate::parser::kotlin::declarations::kt_parse_name(p); // label name
            p.bump(); // @
            // Labeled element can be a statement (while/for/do), declaration (val/var), or expression
            match p.current() {
                SyntaxKind::KT_FOR_KW => {
                    crate::parser::kotlin::statements::parse_for_stmt(p);
                }
                SyntaxKind::KT_WHILE_KW => {
                    crate::parser::kotlin::statements::parse_while_stmt(p);
                }
                SyntaxKind::KT_DO_KW => {
                    crate::parser::kotlin::statements::parse_do_while_stmt(p);
                }
                // Labeled property declaration: `L@ val fn = expr` — PSI wraps PROPERTY
                SyntaxKind::KT_VAL_KW | SyntaxKind::KT_VAR_KW => {
                    crate::parser::kotlin::declarations::parse_declaration(p);
                }
                _ => {
                    // Label binds to the nearest postfix expression (not full binary expr).
                    // PSI: `foo@ null == x` → BINARY(LABELED(foo, null), ==, x)
                    // NOT: LABELED(foo, BINARY(null, ==, x))
                    // Analogous to annotation prefix binding (D46).
                    // Note: `label@ { ... }` at statement level wraps BLOCK directly (handled
                    // in parse_statement via try_parse_labeled_block). At expression level,
                    // `{ }` is a lambda — handled here via parse_prefix.
                    if let Some(inner) = parse_prefix(p) {
                        parse_postfix_suffixes(p, inner);
                    }
                }
            }
            Some(m.complete(p, SyntaxKind::KT_LABELED_EXPR))
        }
        // Callable reference: ::name or ::class
        SyntaxKind::COLON_COLON => {
            let m = p.start();
            p.bump(); // ::
            if p.at(SyntaxKind::KT_CLASS_KW) {
                p.bump(); // ::class
            } else if p.at(SyntaxKind::IDENT) {
                crate::parser::kotlin::declarations::kt_parse_name_ref(p);
            } else {
                p.error_diagnostic(DiagnosticKind::KUnexpectedAfterCallableRef);
            }
            Some(m.complete(p, SyntaxKind::KT_CALLABLE_REF))
        }
        // Annotation: @Ann expr
        SyntaxKind::AT => {
            let m = p.start();
            // Tentative modifier-list marker: if annotations are followed by `fun`,
            // the result is KT_ANONYMOUS_FUN_EXPR(KT_MODIFIER_LIST(@Ann), fun, ...).
            // If NOT followed by `fun`, mod_m is abandoned and the annotations become
            // direct children of m (the KT_ANNOTATED_EXPR).
            let mod_m = p.start();
            // Parse all consecutive annotations into KT_ANNOTATION children
            while p.at(SyntaxKind::AT) {
                let ann = p.start();
                p.bump(); // @
                // Optional use-site target: `@field:Ann`, `@all:Ann`, `@get:Ann`, etc.
                if p.at(SyntaxKind::IDENT) && p.nth(1) == SyntaxKind::COLON {
                    p.bump(); // target
                    p.bump(); // :
                }
                // annotation name (possibly qualified) + args, wrapped in KT_ANNOTATION_ENTRY;
                // each name segment is a KT_NAME_REF node.
                if p.at(SyntaxKind::IDENT) {
                    let em = p.start();
                    crate::parser::kotlin::declarations::kt_parse_name_ref(p);
                    while p.at(SyntaxKind::DOT) && p.nth(1) == SyntaxKind::IDENT {
                        p.bump(); // .
                        crate::parser::kotlin::declarations::kt_parse_name_ref(p); // name
                    }
                    // optional parens
                    if p.at(SyntaxKind::L_PAREN) {
                        let saved_ann_ctx = p.context_error_code;
                        if p.context_error_code.is_none() {
                            p.context_error_code =
                                Some(DiagnosticKind::KUnexpectedInAnnotationArgument);
                        }
                        crate::parser::kotlin::expressions::parse_value_arg_list_raw(p);
                        p.context_error_code = saved_ann_ctx;
                    }
                    em.complete(p, SyntaxKind::KT_ANNOTATION_ENTRY);
                } else {
                    p.error_diagnostic(DiagnosticKind::KAnnotationWithoutName);
                }
                ann.complete(p, SyntaxKind::KT_ANNOTATION);
            }
            // `@Ann fun() {}` — annotations are modifiers of the anonymous function,
            // not a separate annotated-expression wrapper (PSI: FUN(MODIFIER_LIST(@Ann), fun, ...)).
            if p.at(SyntaxKind::KT_FUN_KW) {
                mod_m.complete(p, SyntaxKind::KT_MODIFIER_LIST);
                p.bump(); // fun
                parse_anon_fun_rest(p);
                return Some(m.complete(p, SyntaxKind::KT_ANONYMOUS_FUN_EXPR));
            }
            // Not an annotated anonymous function — regular KT_ANNOTATED_EXPR.
            // Abandoning mod_m promotes the KT_ANNOTATION nodes to be direct children of m.
            mod_m.abandon(p);
            // Parse the annotated element: could be a statement keyword or expression.
            //
            // PSI has two behaviors depending on whether a newline follows the annotation:
            //
            //   Same line:  `@Ann r = x`   → BINARY_EXPRESSION(ANNOTATED_EXPRESSION(@Ann, r), =, x)
            //                                  annotation wraps only the next postfix expression
            //
            //   After newline: `@Ann\n    i += x` → ANNOTATED_EXPRESSION(@Ann, BINARY_EXPRESSION(i, +=, x))
            //                                         annotation wraps the full expression
            let newline_before_expr = p.at_newline_boundary();
            match p.current() {
                SyntaxKind::KT_FOR_KW => {
                    crate::parser::kotlin::statements::parse_for_stmt(p);
                }
                SyntaxKind::KT_WHILE_KW => {
                    crate::parser::kotlin::statements::parse_while_stmt(p);
                }
                SyntaxKind::KT_DO_KW => {
                    crate::parser::kotlin::statements::parse_do_while_stmt(p);
                }
                _ => {
                    // Annotation with nothing following it (e.g. `@foo` at the end of a
                    // block) — neither branch finds an expression to wrap.
                    let found = if newline_before_expr {
                        // Annotation on a line by itself: wrap the full following expression
                        parse_expr(p).is_some()
                    } else {
                        // Same line: annotation wraps only the next postfix expression;
                        // the outer Pratt loop handles infix operators
                        if let Some(inner) = parse_prefix(p) {
                            parse_postfix_suffixes(p, inner);
                            true
                        } else {
                            false
                        }
                    };
                    if !found {
                        let em = p.start();
                        p.error_diagnostic(DiagnosticKind::KUnexpectedInPrimaryExpression);
                        em.complete(p, SyntaxKind::ERROR);
                    }
                }
            }
            Some(m.complete(p, SyntaxKind::KT_ANNOTATED_EXPR))
        }
        _ => parse_primary(p),
    }
}

/// Parse a primary expression (atom).
pub(crate) fn parse_primary(p: &mut Parser) -> Option<CompletedMarker> {
    match p.current() {
        // Literals
        SyntaxKind::INT_LITERAL
        | SyntaxKind::LONG_LITERAL
        | SyntaxKind::FLOAT_LITERAL
        | SyntaxKind::DOUBLE_LITERAL
        | SyntaxKind::CHAR_LITERAL
        | SyntaxKind::STRING_LITERAL
        | SyntaxKind::TEXT_BLOCK => {
            let m = p.start();
            p.bump();
            Some(m.complete(p, SyntaxKind::KT_LITERAL_EXPR))
        }
        // String template expression
        SyntaxKind::INTERPOLATION_PREFIX => {
            let m = p.start();
            p.bump(); // INTERPOLATION_PREFIX ($+)
            // Followed by STRING_TEMPLATE_START
            parse_string_template_inner(p);
            Some(m.complete(p, SyntaxKind::KT_STRING_TEMPLATE_EXPR))
        }
        SyntaxKind::STRING_TEMPLATE_START => Some(parse_string_template(p)),
        SyntaxKind::KT_TRUE_KW | SyntaxKind::KT_FALSE_KW => {
            let m = p.start();
            p.bump();
            Some(m.complete(p, SyntaxKind::KT_LITERAL_EXPR))
        }
        SyntaxKind::KT_NULL_KW => {
            let m = p.start();
            p.bump();
            Some(m.complete(p, SyntaxKind::KT_LITERAL_EXPR))
        }
        // this
        SyntaxKind::KT_THIS_KW => {
            let m = p.start();
            p.bump();
            // Optional label: `this@label` — `@` must NOT be across a newline boundary.
            // `this\n@Ann` means `@Ann` is the next statement's annotation, not a label.
            if p.at(SyntaxKind::AT) && !p.at_newline_boundary() {
                p.bump();
                if p.at(SyntaxKind::IDENT) {
                    crate::parser::kotlin::declarations::kt_parse_name_ref(p);
                } else {
                    p.error_diagnostic(DiagnosticKind::KExpectedLabelName);
                }
            }
            Some(m.complete(p, SyntaxKind::KT_THIS_EXPR))
        }
        // super
        SyntaxKind::KT_SUPER_KW => {
            let m = p.start();
            p.bump();
            // Optional type: super<Type>
            if p.at(SyntaxKind::LT) {
                p.with_disabled_newlines(|p| {
                    p.bump(); // <
                    types::parse_type(p);
                    p.kt_expect_in(SyntaxKind::GT, DiagnosticKind::KExpectedGt);
                });
            }
            // Optional label: super@label
            if p.at(SyntaxKind::AT) {
                p.bump();
                if p.at(SyntaxKind::IDENT) {
                    crate::parser::kotlin::declarations::kt_parse_name_ref(p);
                } else {
                    p.error_diagnostic(DiagnosticKind::KExpectedLabelName);
                }
            }
            Some(m.complete(p, SyntaxKind::KT_SUPER_EXPR))
        }
        // Parenthesized expression
        SyntaxKind::L_PAREN => {
            let m = p.start();
            p.with_disabled_newlines(|p| {
                p.bump(); // (
                if parse_expr(p).is_none() {
                    let em = p.start();
                    p.error_diagnostic(DiagnosticKind::KEmptyParenthesizedExpression);
                    em.complete(p, SyntaxKind::ERROR);
                }
                p.kt_expect_in(SyntaxKind::R_PAREN, DiagnosticKind::KExpectedRParen);
            });
            Some(m.complete(p, SyntaxKind::KT_PAREN_EXPR))
        }
        // Collection literal: [a, b, c]
        SyntaxKind::L_BRACKET => {
            let m = p.start();
            p.with_disabled_newlines(|p| {
                p.bump(); // [
                let saved = p.context_error_code;
                p.context_error_code = Some(DiagnosticKind::KUnexpectedInCollectionLiteral);
                if !p.at(SyntaxKind::R_BRACKET) {
                    if parse_expr(p).is_none() {
                        p.error_diagnostic(DiagnosticKind::KUnexpectedInCollectionLiteral);
                        while !p.at(SyntaxKind::R_BRACKET) && !p.at_end() {
                            p.bump();
                        }
                    } else {
                        while p.eat(SyntaxKind::COMMA) {
                            if p.at(SyntaxKind::R_BRACKET) {
                                break; // trailing comma
                            }
                            if parse_expr(p).is_none() {
                                p.error_diagnostic(DiagnosticKind::KUnexpectedInCollectionLiteral);
                                while !p.at(SyntaxKind::R_BRACKET) && !p.at_end() {
                                    p.bump();
                                }
                                break;
                            }
                        }
                    }
                }
                p.context_error_code = saved;
                p.kt_expect_in(SyntaxKind::R_BRACKET, DiagnosticKind::KExpectedRBracket);
            });
            Some(m.complete(p, SyntaxKind::KT_COLLECTION_LITERAL_EXPR))
        }
        // Lambda expression: { ... }
        SyntaxKind::L_BRACE => Some(parse_lambda(p)),
        // if expression
        SyntaxKind::KT_IF_KW => {
            let m = p.start();
            p.bump(); // if
            // condition
            if p.at(SyntaxKind::L_PAREN) {
                p.with_disabled_newlines(|p| {
                    p.bump();
                    parse_expr(p);
                    p.kt_expect_in(SyntaxKind::R_PAREN, DiagnosticKind::KExpectedRParen);
                });
            } else {
                p.error_diagnostic(DiagnosticKind::KExpectedLParen);
            }
            // then branch (may be empty).
            // `;` is the then-body ONLY when `else` immediately follows (e.g. `if (x) ; else y`).
            // For `if (cond);` with no else, `;` is a block-level separator — leave it for
            // parse_statements. PSI: THEN(<empty list>), SEMICOLON as sibling of IF in BLOCK.
            let semicolon_then_body =
                p.at(SyntaxKind::SEMICOLON) && p.nth(1) == SyntaxKind::KT_ELSE_KW;
            if !p.at(SyntaxKind::KT_ELSE_KW)
                && !p.at_end()
                && !p.at(SyntaxKind::R_BRACE)
                && (semicolon_then_body || !p.at(SyntaxKind::SEMICOLON))
            {
                let saved = p.context_error_code;
                p.context_error_code = Some(DiagnosticKind::KUnexpectedInIfBody);
                parse_control_structure_body(p);
                p.context_error_code = saved;
            }
            // optional else
            // When `else ->` follows on a new line, it's a when entry, not the if's else.
            if p.at(SyntaxKind::KT_ELSE_KW)
                && !(p.at_newline_boundary() && p.nth(1) == SyntaxKind::ARROW)
            {
                p.bump();
                // else branch may also be empty (e.g. `if (x) true else;`).
                // When followed by `;`, the semicolon is a block-level statement separator —
                // it is NOT consumed here. PSI: ELSE(<empty list>), SEMICOLON as sibling.
                if !p.at(SyntaxKind::SEMICOLON) && !p.at_end() && !p.at(SyntaxKind::R_BRACE) {
                    let saved = p.context_error_code;
                    p.context_error_code = Some(DiagnosticKind::KUnexpectedInIfBody);
                    parse_control_structure_body(p);
                    p.context_error_code = saved;
                }
            }
            Some(m.complete(p, SyntaxKind::KT_IF_EXPR))
        }
        // when expression
        SyntaxKind::KT_WHEN_KW => Some(parse_when_expr(p)),
        // try expression
        SyntaxKind::KT_TRY_KW => Some(parse_try_expr(p)),
        // loop statements used as expression bodies (e.g. `fun f() = while(...){}`)
        SyntaxKind::KT_WHILE_KW => Some(crate::parser::kotlin::statements::parse_while_stmt(p)),
        SyntaxKind::KT_FOR_KW => Some(crate::parser::kotlin::statements::parse_for_stmt(p)),
        SyntaxKind::KT_DO_KW => Some(crate::parser::kotlin::statements::parse_do_while_stmt(p)),
        // return, throw, break, continue — jump expressions
        SyntaxKind::KT_RETURN_KW
        | SyntaxKind::KT_THROW_KW
        | SyntaxKind::KT_BREAK_KW
        | SyntaxKind::KT_CONTINUE_KW => {
            let m = p.start();
            let kind = p.current();
            p.bump();
            // Optional label: return@label, break@label
            if p.at(SyntaxKind::AT) {
                parse_label_ref(p);
            }
            // return and throw can have an expression value
            if kind == SyntaxKind::KT_THROW_KW {
                // throw always requires an expression; emit a diagnostic if absent
                // so HIR-level Throw(Missing) is classified as expected error recovery.
                if !p.at_end() && !p.at_newline_boundary() && is_expr_start(p.current()) {
                    parse_expr(p);
                } else {
                    let em = p.start();
                    p.error_diagnostic(DiagnosticKind::KThrowRequiresExpression);
                    em.complete(p, SyntaxKind::ERROR);
                }
            } else if kind == SyntaxKind::KT_RETURN_KW
                && !p.at_end()
                && !p.at_newline_boundary()
                && is_expr_start(p.current())
            {
                parse_expr(p);
            }
            Some(m.complete(p, SyntaxKind::KT_JUMP_EXPR))
        }
        // object literal
        SyntaxKind::KT_OBJECT_KW => {
            let m = p.start();
            p.bump(); // object
            // Optional supertype delegation: `: SuperType(args), SuperType2`
            if p.at(SyntaxKind::COLON) {
                crate::parser::kotlin::declarations::parse_super_type_list_public(p);
            }
            // body (class body, not block)
            if p.at(SyntaxKind::L_BRACE) {
                if p.context_error_code.is_none() {
                    p.context_error_code = Some(DiagnosticKind::KUnexpectedInObjectLiteral);
                }
                crate::parser::kotlin::declarations::parse_class_body_public(p);
            } else {
                p.error_diagnostic(DiagnosticKind::KUnexpectedInObjectLiteral);
            }
            Some(m.complete(p, SyntaxKind::KT_OBJECT_LITERAL))
        }
        // Identifier — name reference
        SyntaxKind::IDENT => {
            // `suspend fun(...)` — suspend is a modifier on the anonymous function, not an expression
            if p.current_text() == "suspend" && p.nth(1) == SyntaxKind::KT_FUN_KW {
                let m = p.start();
                let mod_m = p.start();
                p.bump(); // suspend (as IDENT modifier)
                mod_m.complete(p, SyntaxKind::KT_MODIFIER_LIST);
                p.bump(); // fun
                parse_anon_fun_rest(p);
                Some(m.complete(p, SyntaxKind::KT_ANONYMOUS_FUN_EXPR))
            } else if p.current_text() == "context"
                && p.nth(1) == SyntaxKind::L_PAREN
                && crate::parser::kotlin::declarations::looks_like_context_lambda(p)
            {
                // `context(a: T) fun () = body` or `context(a: T) { body }` — context lambda
                let m = p.start();
                crate::parser::kotlin::declarations::parse_context_receiver_list(p);
                if p.at(SyntaxKind::KT_FUN_KW) {
                    p.bump(); // fun
                    parse_anon_fun_rest(p);
                    Some(m.complete(p, SyntaxKind::KT_ANONYMOUS_FUN_EXPR))
                } else if p.at(SyntaxKind::L_BRACE) {
                    crate::parser::kotlin::expressions::parse_lambda(p);
                    Some(m.complete(p, SyntaxKind::KT_ANONYMOUS_FUN_EXPR))
                } else {
                    Some(m.complete(p, SyntaxKind::KT_NAME_EXPR))
                }
            } else {
                let m = p.start();
                crate::parser::kotlin::declarations::kt_parse_name_ref(p);
                Some(m.complete(p, SyntaxKind::KT_NAME_EXPR))
            }
        }
        // Anonymous function: `fun(params): RetType { body }`
        // Named function expression: `fun name(params) { body }` or `fun Recv.name(...) {}`
        // Named variants produce KT_FUN_DECL (like a local function declaration).
        SyntaxKind::KT_FUN_KW => {
            let m = p.start();
            p.bump(); // fun
            let has_name = parse_anon_fun_rest(p);
            let kind = if has_name {
                SyntaxKind::KT_FUN_DECL
            } else {
                SyntaxKind::KT_ANONYMOUS_FUN_EXPR
            };
            Some(m.complete(p, kind))
        }
        _ => None,
    }
}

/// Parse everything after the `fun` keyword in an anonymous/named function expression.
/// The caller has already started the outer marker and bumped `fun`.
/// Returns `true` if a name was found (caller should complete as `KT_FUN_DECL`).
pub(crate) fn parse_anon_fun_rest(p: &mut Parser<'_>) -> bool {
    // Optional annotations before receiver/params (e.g. `fun @Ann Recv.()`)
    while p.at(SyntaxKind::AT) {
        crate::parser::kotlin::declarations::parse_annotation(p);
    }
    // Optional type parameters
    if p.at(SyntaxKind::LT) {
        types::parse_type_param_list(p);
    }
    let mut has_name = false;
    // Optional receiver type + optional name, then params.
    // Detect: [Type.][name](params) using speculative scan.
    if p.at(SyntaxKind::IDENT) && speculate_anon_fun_has_receiver(p) {
        parse_receiver_type_for_anon_fun(p);
        if p.at(SyntaxKind::LT) {
            types::parse_type_param_list(p);
        }
        if p.at(SyntaxKind::IDENT) && p.nth(1) != SyntaxKind::COLON {
            p.bump(); // name
            has_name = true;
        }
    } else if p.at(SyntaxKind::IDENT)
        && p.nth(1) != SyntaxKind::COLON
        && p.nth(1) != SyntaxKind::DOT
    {
        p.bump(); // name
        has_name = true;
    }
    if p.at(SyntaxKind::L_PAREN) {
        crate::parser::kotlin::declarations::parse_fun_param_list(p);
    } else {
        p.error_diagnostic(DiagnosticKind::KExpectedLParen);
    }
    if p.eat(SyntaxKind::COLON) {
        types::parse_type(p);
    }
    if p.at(SyntaxKind::IDENT) && p.current_text() == "where" {
        types::parse_type_constraint_list(p);
    }
    if p.at(SyntaxKind::L_BRACE) {
        crate::parser::kotlin::statements::parse_block(p);
    } else if p.eat(SyntaxKind::EQ) {
        parse_required_expr(p);
    }
    has_name
}

#[cfg(test)]
mod tests {
    use vlie_common::DiagnosticKind;

    use crate::parser::parse_kotlin_expr;

    #[test]
    fn missing_unary_operand_records_expected_tokens_for_agent_mode() {
        // `-` with nothing after it hits the `expr_bp(p, 29).is_none()` branch
        // in `parse_prefix`'s PLUS/MINUS/BANG arm, which now records
        // EXPR_START_TOKENS via `error_diagnostic_expecting` (issue #318).
        let parsed = parse_kotlin_expr("-");
        let errors = parsed.errors();
        let err = errors
            .iter()
            .find(|d| d.kind == DiagnosticKind::KUnexpectedInExpression)
            .unwrap_or_else(|| panic!("expected KUnexpectedInExpression, got {errors:?}"));
        let context = err
            .context
            .as_ref()
            .expect("missing-operand diagnostic should carry expected-token context");
        assert!(
            context.expected_tokens.len() > 1,
            "expected a non-trivial (>1) expected-token set, got {:?}",
            context.expected_tokens
        );
    }
}
