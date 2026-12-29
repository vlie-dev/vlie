// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

use crate::parser::diagnostic::DiagnosticKind;

// === Statement Parsers ===

pub(crate) fn parse_if_stmt(p: &mut Parser) {
    let m = p.start();
    p.bump(); // if
    p.expect_diagnostic(SyntaxKind::L_PAREN, DiagnosticKind::JExpectedLParen);
    expressions::parse_expr(p);
    p.expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
    parse_body_stmt(p, DiagnosticKind::JUnexpectedInIfBody);
    if p.eat(SyntaxKind::ELSE_KW) {
        parse_body_stmt(p, DiagnosticKind::JUnexpectedInIfBody);
    }
    m.complete(p, SyntaxKind::IF_STMT);
}

pub(crate) fn parse_for_stmt(p: &mut Parser) {
    let m = p.start();
    p.bump(); // for
    p.expect_diagnostic(SyntaxKind::L_PAREN, DiagnosticKind::JExpectedLParen);

    // Distinguish for-each vs traditional for:
    // for-each: `for (Type name : expr)`
    // traditional: `for (init; cond; update)`
    if looks_like_foreach(p) {
        // Enhanced for (for-each)
        // Optional modifiers: annotations and `final` only
        let has_invalid_modifier = matches!(
            p.current(),
            SyntaxKind::PUBLIC_KW
                | SyntaxKind::PRIVATE_KW
                | SyntaxKind::PROTECTED_KW
                | SyntaxKind::STATIC_KW
                | SyntaxKind::ABSTRACT_KW
                | SyntaxKind::NATIVE_KW
                | SyntaxKind::SYNCHRONIZED_KW
                | SyntaxKind::TRANSIENT_KW
                | SyntaxKind::VOLATILE_KW
                | SyntaxKind::STRICTFP_KW
                | SyntaxKind::DEFAULT_KW
        );
        if has_invalid_modifier {
            // Syntax analysis handles EJ2xxx (ModifierNotAllowed)
            p.bump(); // consume the invalid modifier
        }
        if p.at(SyntaxKind::AT) || p.at(SyntaxKind::FINAL_KW) {
            crate::parser::java::declarations::parse_modifiers(p);
        }
        // A bare name before the `:` declares no variable (JLS 14.14.2).
        if p.at(SyntaxKind::IDENT) && p.nth(1) == SyntaxKind::COLON {
            p.error_diagnostic(DiagnosticKind::BadForEachVariable);
        } else {
            // var is valid in for-each since Java 11 (JEP 323)
            types::parse_type(p);
        }
        crate::parser::java::declarations::parse_name(p, DiagnosticKind::JExpectedIdent);
        // Array brackets after the variable's name, annotated or not:
        // `for (Type name[] : expr)`, `for (Type name @A [] : expr)`.
        if p.at(SyntaxKind::AT) {
            crate::parser::java::declarations::parse_extra_dims_public(p);
        }
        while p.at(SyntaxKind::L_BRACKET) {
            p.bump();
            p.expect_diagnostic(SyntaxKind::R_BRACKET, DiagnosticKind::JExpectedRBracket);
        }
        p.expect_diagnostic(SyntaxKind::COLON, DiagnosticKind::JExpectedIn);
        expressions::parse_expr(p);
        p.expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
        parse_body_stmt(p, DiagnosticKind::JUnexpectedInForBody);
        m.complete(p, SyntaxKind::FOR_EACH_STMT);
    } else {
        // Traditional for
        // Init: could be var decl or expression list or empty
        let mut separator = DiagnosticKind::JExpectedSemicolon;
        if !p.at(SyntaxKind::SEMICOLON) {
            if looks_like_type_without_name(p) {
                parse_type_as_expression(p);
                while p.eat(SyntaxKind::COMMA) {
                    expressions::parse_expr(p);
                }
            } else if looks_like_local_var(p) {
                parse_local_var_decl_no_semi(p);
                // `for (T x xs)`: a variable with no initializer before a
                // name most likely misses the `:` of a for-each loop. javac
                // reads a basic `for` and finds its `;` missing there.
                if p.at(SyntaxKind::IDENT) && p.nth_back(1) == SyntaxKind::IDENT {
                    separator = DiagnosticKind::JExpectedIn;
                }
            } else {
                expressions::parse_expr(p);
                while p.eat(SyntaxKind::COMMA) {
                    expressions::parse_expr(p);
                }
            }
        }
        p.expect_diagnostic(SyntaxKind::SEMICOLON, separator);
        // Condition
        if !p.at(SyntaxKind::SEMICOLON) {
            if p.at(SyntaxKind::COLON) {
                // Stray colon before condition — J01032; skip to ).
                p.error_diagnostic(DiagnosticKind::JUnexpectedColonInForEach);
                let em = p.start();
                p.skip_into_error(em, |p| p.at(SyntaxKind::R_PAREN));
                p.expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
                parse_statement(p);
                m.complete(p, SyntaxKind::FOR_STMT);
                return;
            } else {
                expressions::parse_expr(p);
                if p.at(SyntaxKind::COLON) {
                    // A `:` where the second `;` belongs. javac reports the
                    // `;` missing before it and the `:` as no start of the
                    // update, and ends the loop there, so what follows the
                    // `:` reads as statements after the loop.
                    p.missing_token_diagnostic(DiagnosticKind::JExpectedSemicolon);
                    let missing_body = p.start();
                    p.error_at_token(DiagnosticKind::JUnexpectedColonInForEach);
                    missing_body.complete(p, SyntaxKind::ERROR);
                    m.complete(p, SyntaxKind::FOR_STMT);
                    return;
                }
            }
        }
        p.expect_diagnostic(SyntaxKind::SEMICOLON, DiagnosticKind::JExpectedSemicolon);
        // Update
        if !p.at(SyntaxKind::R_PAREN) {
            if p.at(SyntaxKind::COLON) {
                p.error_and_bump_diagnostic(DiagnosticKind::JUnexpectedColonInForEach);
            } else {
                expressions::parse_expr(p);
                while p.eat(SyntaxKind::COMMA) {
                    expressions::parse_expr(p);
                }
            }
        }
        p.expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
        parse_body_stmt(p, DiagnosticKind::JUnexpectedInForBody);
        m.complete(p, SyntaxKind::FOR_STMT);
    }
}

pub(crate) fn parse_while_stmt(p: &mut Parser) {
    let m = p.start();
    p.bump(); // while
    p.expect_diagnostic(SyntaxKind::L_PAREN, DiagnosticKind::JExpectedLParen);
    expressions::parse_expr(p);
    p.expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
    parse_body_stmt(p, DiagnosticKind::JUnexpectedInWhileBody);
    m.complete(p, SyntaxKind::WHILE_STMT);
}

pub(crate) fn parse_do_while_stmt(p: &mut Parser) {
    let m = p.start();
    p.bump(); // do
    parse_statement(p);
    p.expect_diagnostic(SyntaxKind::WHILE_KW, DiagnosticKind::JExpectedWhileKeyword);
    p.expect_diagnostic(SyntaxKind::L_PAREN, DiagnosticKind::JExpectedLParen);
    expressions::parse_expr(p);
    p.expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
    p.expect_diagnostic(SyntaxKind::SEMICOLON, DiagnosticKind::JExpectedSemicolon);
    m.complete(p, SyntaxKind::DO_WHILE_STMT);
}

pub(crate) fn parse_switch_stmt(p: &mut Parser) {
    let m = p.start();
    p.bump(); // switch
    p.expect_diagnostic(SyntaxKind::L_PAREN, DiagnosticKind::JExpectedLParen);
    expressions::parse_expr(p);
    p.expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
    parse_switch_body(p);
    m.complete(p, SyntaxKind::SWITCH_STMT);
}

pub(crate) fn parse_switch_body(p: &mut Parser) {
    let m = p.start();
    p.expect_diagnostic(SyntaxKind::L_BRACE, DiagnosticKind::JExpectedLBrace);
    while !p.at(SyntaxKind::R_BRACE) && !p.at_end() {
        parse_switch_case(p);
    }
    if !p.eat(SyntaxKind::R_BRACE) {
        p.missing_token_diagnostic(DiagnosticKind::JExpectedRBrace);
    }
    m.complete(p, SyntaxKind::SWITCH_BODY);
}

pub(crate) fn parse_switch_case(p: &mut Parser) {
    let m = p.start();
    if p.eat(SyntaxKind::CASE_KW) {
        // Case labels (comma-separated in Java 14+)
        parse_case_label(p);
        while p.eat(SyntaxKind::COMMA) {
            parse_case_label(p);
        }
        // A statement right after the labels: the `:` or `->` is missing,
        // and the statements belong to the label, as javac reads them.
        if !p.at(SyntaxKind::ARROW)
            && !p.at(SyntaxKind::COLON)
            && !p.at(SyntaxKind::AT)
            && !p.at_ident("when")
            && !p.at(SyntaxKind::R_BRACE)
            && !p.at_end()
            && starts_statement(p)
        {
            p.missing_token_diagnostic(DiagnosticKind::JExpectedArrow);
            parse_case_group_statements(p);
            m.complete(p, SyntaxKind::SWITCH_CASE);
            return;
        }
        // Recovery: unexpected tokens between case labels and : or -> (J01031)
        if !p.at(SyntaxKind::ARROW)
            && !p.at(SyntaxKind::COLON)
            && !p.at_ident("when")
            && !p.at(SyntaxKind::R_BRACE)
            && !p.at_end()
        {
            let em = p.start();
            p.error_diagnostic(DiagnosticKind::JUnexpectedAfterCaseLabel);
            p.skip_into_error(em, |p| {
                p.at(SyntaxKind::ARROW)
                    || p.at(SyntaxKind::COLON)
                    || p.at_ident("when")
                    || p.at(SyntaxKind::CASE_KW)
                    || p.at(SyntaxKind::DEFAULT_KW)
                    || p.at(SyntaxKind::R_BRACE)
            });
        }
    } else if p.eat(SyntaxKind::DEFAULT_KW) {
        // default
    } else {
        let em = p.start();
        p.error_diagnostic(DiagnosticKind::JUnexpectedInSwitchBody);
        if p.at(SyntaxKind::AT) && p.nth(1) == SyntaxKind::IDENT {
            declarations::parse_annotation(p);
        } else if !p.at_end() {
            p.bump_any();
        }
        em.complete(p, SyntaxKind::ERROR);
        m.abandon(p);
        return;
    }

    // Optional guard: `when <expr>` (Java 21+, contextual keyword)
    if p.at_ident("when") {
        p.bump(); // 'when'
        p.at_guard_level(expressions::parse_expr);
    }

    if p.eat(SyntaxKind::ARROW) {
        // Arrow case: `case x -> stmt` or `case x -> { ... }`
        if p.at(SyntaxKind::L_BRACE) {
            parse_block(p);
        } else if p.at(SyntaxKind::THROW_KW) {
            parse_throw_stmt(p);
        } else if p.at(SyntaxKind::R_BRACE) {
            // A rule's body is a statement, so no expression is missing.
            p.error_diagnostic(DiagnosticKind::JUnexpectedInSwitchBody);
        } else if is_disallowed_switch_rule_statement_start(p) {
            p.error_diagnostic(DiagnosticKind::JUnexpectedInSwitchBody);
            parse_statement(p);
        } else {
            expressions::parse_expr(p);
            p.eat(SyntaxKind::SEMICOLON);
        }
        m.complete(p, SyntaxKind::SWITCH_RULE);
    } else if p.eat(SyntaxKind::COLON) {
        parse_case_group_statements(p);
        m.complete(p, SyntaxKind::SWITCH_CASE);
    } else {
        // Neither arrow nor colon after case label — expected `->` (J01010)
        p.error_diagnostic(DiagnosticKind::JExpectedArrow);
        m.complete(p, SyntaxKind::SWITCH_CASE);
    }
}

/// The statements of a `case L:` group, up to the next label or the end of
/// the switch body.
fn parse_case_group_statements(p: &mut Parser) {
    while !p.at(SyntaxKind::CASE_KW)
        && !p.at(SyntaxKind::DEFAULT_KW)
        && !p.at(SyntaxKind::R_BRACE)
        && !p.at_end()
    {
        parse_statement(p);
        recovery::resync_after_fault(p, recovery::ResyncStops::STATEMENTS);
    }
}

/// Whether the current token starts a statement: a statement keyword, a
/// block, or a token that starts an expression or a declaration.
fn starts_statement(p: &Parser) -> bool {
    matches!(
        p.current(),
        SyntaxKind::L_BRACE
            | SyntaxKind::SEMICOLON
            | SyntaxKind::IF_KW
            | SyntaxKind::FOR_KW
            | SyntaxKind::WHILE_KW
            | SyntaxKind::DO_KW
            | SyntaxKind::SWITCH_KW
            | SyntaxKind::TRY_KW
            | SyntaxKind::RETURN_KW
            | SyntaxKind::THROW_KW
            | SyntaxKind::BREAK_KW
            | SyntaxKind::CONTINUE_KW
            | SyntaxKind::ASSERT_KW
            | SyntaxKind::SYNCHRONIZED_KW
            | SyntaxKind::FINAL_KW
            | SyntaxKind::CLASS_KW
    ) || types::is_primitive_type(p.current())
        || expressions::is_expr_start(p.current())
}

pub(crate) fn parse_case_label_public(p: &mut Parser) {
    parse_case_label(p);
}

pub(crate) fn parse_case_label(p: &mut Parser) {
    // null literal in case labels
    if p.at(SyntaxKind::NULL_LITERAL) {
        expressions::parse_expr(p);
        return;
    }
    // default in combined `case null, default`
    if p.at(SyntaxKind::DEFAULT_KW) {
        p.bump();
        return;
    }
    // Unnamed pattern: `_`
    if p.at_ident("_") {
        crate::parser::java::patterns::parse_pattern(p);
        return;
    }
    // `final` modifier before a pattern (Java 21+): `case final Integer i`
    if p.at(SyntaxKind::FINAL_KW) {
        crate::parser::java::patterns::parse_pattern(p);
        return;
    }
    // Annotation before a pattern type (Java 21+): `case @Deprecated CharSequence s`
    if p.at(SyntaxKind::AT) {
        crate::parser::java::patterns::parse_pattern(p);
        return;
    }
    // Parenthesized pattern: `case (String s) when ...`. A pattern starts
    // with a type, so parentheses around a literal, as in `case (4):` or
    // `case ('s'):`, hold a constant expression, which javac's
    // `JavacParser.analyzePattern` decides from the first token inside them.
    if p.at(SyntaxKind::L_PAREN) && parenthesized_type_ahead(p) && try_parse_case_pattern(p) {
        return;
    }
    // Try to detect pattern vs expression:
    // A pattern starts with a type name (IDENT) potentially followed by:
    //   - another IDENT (type pattern: `String s`)
    //   - `(` (record pattern: `Point(int x, int y)`)
    // An expression is a literal, qualified name, or method call.
    // Heuristic: if IDENT followed by IDENT (and second is not an operator), it's a pattern.
    // If IDENT followed by `(`, could be record pattern or method call — check if it looks like a type.
    // For simplicity: parse as expression first. The instanceof integration handles patterns there.
    // In switch context, patterns only appear in Java 21+ enhanced switches.
    // We use a simple heuristic: if it starts with a primitive type keyword, it's a pattern.
    if types::is_primitive_type(p.current()) {
        crate::parser::java::patterns::parse_pattern(p);
        return;
    }
    // A bare IDENT immediately followed by a case terminator is always an enum constant
    // or simple name reference — not a type pattern (which requires a binding variable).
    // This check MUST precede try_parse_case_pattern because the pattern parser would
    // greedily accept `EXPIRED:` as a bare TYPE_PATTERN without a binding variable.
    if p.at(SyntaxKind::IDENT)
        && (p.nth(1) == SyntaxKind::ARROW
            || p.nth(1) == SyntaxKind::COLON
            || p.nth(1) == SyntaxKind::COMMA)
    {
        let m = p.start();
        p.bump();
        m.complete(p, SyntaxKind::NAME_EXPR);
        return;
    }
    // IDENT that looks like a type pattern: `String s`, `var x`
    if p.at(SyntaxKind::IDENT) && try_parse_case_pattern(p) {
        return;
    }
    p.at_guard_level(|p| {
        expressions::require_expr_or_skip(p, DiagnosticKind::JUnexpectedAfterCaseLabel);
    });
}

fn is_disallowed_switch_rule_statement_start(p: &mut Parser) -> bool {
    matches!(
        p.current(),
        SyntaxKind::SEMICOLON
            | SyntaxKind::IF_KW
            | SyntaxKind::WHILE_KW
            | SyntaxKind::DO_KW
            | SyntaxKind::FOR_KW
            | SyntaxKind::SWITCH_KW
            | SyntaxKind::TRY_KW
            | SyntaxKind::RETURN_KW
            | SyntaxKind::BREAK_KW
            | SyntaxKind::CONTINUE_KW
    ) || looks_like_local_var(p)
}

/// Whether the first token inside the parentheses the parser is at, past any
/// nested `(`, can start a pattern: a type name, a primitive type, `final`
/// or an annotation. A literal there starts a constant expression.
fn parenthesized_type_ahead(p: &mut Parser) -> bool {
    let mut n = 0;
    while p.nth(n) == SyntaxKind::L_PAREN {
        n += 1;
    }
    let first = p.nth(n);
    matches!(
        first,
        SyntaxKind::IDENT | SyntaxKind::FINAL_KW | SyntaxKind::AT
    ) || types::is_primitive_type(first)
}

/// Attempt to parse a case pattern speculatively and commit only when the pattern
/// is followed by a legal case-label boundary.
pub(crate) fn try_parse_case_pattern(p: &mut Parser) -> bool {
    let cp = p.checkpoint();
    let bare_type = crate::parser::java::patterns::parse_pattern_is_bare_type(p);
    // A bare type before the label's end is a constant such as `Ids.A`,
    // because a type pattern declares a variable (JLS 14.30.1).
    let is_valid_boundary = !bare_type
        && (matches!(
            p.current(),
            SyntaxKind::COMMA | SyntaxKind::ARROW | SyntaxKind::COLON
        ) || p.at_ident("when"));
    p.rollback(cp);

    if !is_valid_boundary {
        return false;
    }
    crate::parser::java::patterns::parse_pattern(p);
    true
}

pub(crate) fn parse_try_stmt(p: &mut Parser) {
    let m = p.start();
    p.bump(); // try

    // Try-with-resources: `try (resource; resource) { ... }`
    if p.at(SyntaxKind::L_PAREN) {
        parse_resource_list(p);
    } else if !p.at(SyntaxKind::L_BRACE) {
        p.error_diagnostic(DiagnosticKind::JUnexpectedInTryBlock);
        if !p.at_end() {
            p.bump_any();
        }
    }

    parse_try_body_block(p);

    // Catch clauses
    while p.at(SyntaxKind::CATCH_KW) {
        parse_catch_clause(p);
    }

    // Finally
    if p.at(SyntaxKind::FINALLY_KW) {
        parse_finally_clause(p);
    }

    // Syntax analysis handles try without catch/finally (J01068)
    m.complete(p, SyntaxKind::TRY_STMT);
}

pub(crate) fn parse_resource_list(p: &mut Parser) {
    let m = p.start();
    p.expect_diagnostic(SyntaxKind::L_PAREN, DiagnosticKind::JExpectedLParen);
    // The list holds a resource at least (JLS 14.20.3).
    parse_resource(p);
    while p.eat(SyntaxKind::SEMICOLON) {
        if p.at(SyntaxKind::R_PAREN) {
            break;
        }
        parse_resource(p);
    }
    p.expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
    m.complete(p, SyntaxKind::RESOURCE_LIST);
}

pub(crate) fn parse_resource(p: &mut Parser) {
    // Resource: `Type name = expr` or just `name` (effectively-final variable)
    if looks_like_local_var(p) {
        parse_resource_var_decl(p);
    } else {
        expressions::parse_expr(p);
    }
}

pub(crate) fn parse_catch_clause(p: &mut Parser) {
    let m = p.start();
    p.bump(); // catch
    p.expect_diagnostic(SyntaxKind::L_PAREN, DiagnosticKind::JExpectedLParen);
    // Catch parameter: `final? Type1 | Type2 name`
    // Parse all modifier keywords into a MODIFIER_LIST for error recovery.
    // Syntax analysis reports J02015 for any modifier other than `final`.
    crate::parser::java::declarations::parse_modifiers(p);
    if types::parse_type(p).is_none() {
        p.error_diagnostic(DiagnosticKind::JExpectedType);
    }
    // Multi-catch: `Type1 | Type2`
    while p.eat(SyntaxKind::PIPE) {
        if types::parse_type(p).is_none() {
            p.error_diagnostic(DiagnosticKind::JExpectedType);
        }
    }
    crate::parser::java::declarations::parse_name(p, DiagnosticKind::JExpectedIdent); // catch param name
    p.expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
    parse_block(p);
    m.complete(p, SyntaxKind::CATCH_CLAUSE);
}

pub(crate) fn parse_finally_clause(p: &mut Parser) {
    let m = p.start();
    p.bump(); // finally
    parse_block(p);
    m.complete(p, SyntaxKind::FINALLY_CLAUSE);
}

pub(crate) fn parse_return_stmt(p: &mut Parser) {
    let m = p.start();
    p.bump(); // return
    // Syntax analysis handles return outside method (J19006)
    if !p.at(SyntaxKind::SEMICOLON) {
        if p.at(SyntaxKind::AT) && !expressions::starts_annotated_method_ref(p) {
            let em = p.start();
            p.error_diagnostic(DiagnosticKind::JUnexpectedInReturnStatement);
            declarations::parse_annotation(p);
            em.complete(p, SyntaxKind::ERROR);
        }
        expressions::parse_expr(p);
    }
    p.expect_diagnostic(SyntaxKind::SEMICOLON, DiagnosticKind::JExpectedSemicolon);
    m.complete(p, SyntaxKind::RETURN_STMT);
}

pub(crate) fn parse_throw_stmt(p: &mut Parser) {
    let m = p.start();
    p.bump(); // throw
    // `@Annotation` cannot start a throw expression (J01044)
    if p.at(SyntaxKind::AT) && p.nth(1) == SyntaxKind::IDENT {
        let em = p.start();
        p.error_diagnostic(DiagnosticKind::JUnexpectedInThrowStatement);
        declarations::parse_annotation(p);
        em.complete(p, SyntaxKind::ERROR);
    }
    expressions::parse_expr(p);
    p.expect_diagnostic(SyntaxKind::SEMICOLON, DiagnosticKind::JExpectedSemicolon);
    m.complete(p, SyntaxKind::THROW_STMT);
}

pub(crate) fn parse_break_stmt(p: &mut Parser) {
    let m = p.start();
    p.bump(); // break
    // Syntax analysis handles break outside switch/loop (J19001/J19002)
    // Optional label reference
    if p.at(SyntaxKind::IDENT) {
        crate::parser::java::declarations::parse_name_ref(p, DiagnosticKind::JExpectedIdent);
    }
    p.expect_diagnostic(SyntaxKind::SEMICOLON, DiagnosticKind::JExpectedSemicolon);
    m.complete(p, SyntaxKind::BREAK_STMT);
}

pub(crate) fn parse_continue_stmt(p: &mut Parser) {
    let m = p.start();
    p.bump(); // continue
    // Syntax analysis handles continue outside loop (J19003/J19004)
    // Optional label reference
    if p.at(SyntaxKind::IDENT) {
        crate::parser::java::declarations::parse_name_ref(p, DiagnosticKind::JExpectedIdent);
    }
    p.expect_diagnostic(SyntaxKind::SEMICOLON, DiagnosticKind::JExpectedSemicolon);
    m.complete(p, SyntaxKind::CONTINUE_STMT);
}

pub(crate) fn parse_assert_stmt(p: &mut Parser) {
    let m = p.start();
    p.bump(); // assert
    if p.at(SyntaxKind::AT) {
        if p.nth(1) == SyntaxKind::IDENT {
            let em = p.start();
            p.error_diagnostic(DiagnosticKind::JUnexpectedInAssertStatement);
            declarations::parse_annotation(p);
            em.complete(p, SyntaxKind::ERROR);
        } else {
            // `@non-IDENT` — annotation name is missing (J01018), which
            // javac finds at the end of the `@`.
            let (at_start, at_end) = (p.current_token_start(), p.current_token_end());
            p.error_over_found_at(
                DiagnosticKind::JExpectedAnnotationName,
                at_start,
                at_end,
                at_end,
            );
            p.bump(); // consume @
        }
    }
    expressions::parse_expr(p);
    // Optional message: `assert cond : msg;`
    if p.eat(SyntaxKind::COLON) {
        expressions::parse_expr(p);
    }
    p.expect_diagnostic(SyntaxKind::SEMICOLON, DiagnosticKind::JExpectedSemicolon);
    m.complete(p, SyntaxKind::ASSERT_STMT);
}

pub(crate) fn parse_synchronized_stmt(p: &mut Parser) {
    let m = p.start();
    p.bump(); // synchronized
    p.expect_diagnostic(SyntaxKind::L_PAREN, DiagnosticKind::JExpectedLParen);
    expressions::parse_expr(p);
    p.expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
    parse_block(p);
    m.complete(p, SyntaxKind::SYNCHRONIZED_STMT);
}

pub(crate) fn parse_labeled_stmt(p: &mut Parser) {
    let m = p.start();
    crate::parser::java::declarations::parse_name(p, DiagnosticKind::JExpectedIdent); // label name
    p.bump(); // :
    parse_statement(p);
    m.complete(p, SyntaxKind::LABELED_STMT);
}

pub(crate) fn parse_yield_stmt(p: &mut Parser) {
    let m = p.start();
    p.bump(); // yield (contextual keyword, lexed as IDENT)
    if expressions::expr_bp(p, 0).is_none() {
        let em = p.start();
        p.error_diagnostic(DiagnosticKind::JYieldMissingValue);
        em.complete(p, SyntaxKind::ERROR);
    }
    p.expect_diagnostic(SyntaxKind::SEMICOLON, DiagnosticKind::JExpectedSemicolon);
    m.complete(p, SyntaxKind::YIELD_STMT);
}

/// Parse a single-statement body (if/while/for body) with a guard for dangling annotations.
/// If the body position contains a dangling annotation (not followed by a type/name before `}`),
/// emits the context-specific diagnostic and consumes the annotation into an ERROR node.
fn parse_body_stmt(p: &mut Parser, diag: DiagnosticKind) {
    if p.at(SyntaxKind::R_BRACE) || p.at(SyntaxKind::ELSE_KW) || p.at_end() {
        let em = p.start();
        p.error_diagnostic(diag);
        em.complete(p, SyntaxKind::ERROR);
    } else if p.at(SyntaxKind::AT)
        && p.nth(1) == SyntaxKind::IDENT
        && declarations::looks_like_dangling_modifiers_before_rbrace(p)
    {
        parse_annotations_without_declaration(p, diag);
    } else {
        parse_statement(p);
    }
}

/// Parse annotations with no declaration after them as a local variable
/// declaration whose type is missing, the way javac's parser reads them: it
/// attributes the annotations, and reports the type it expected after them,
/// as `diag`, at the token that follows.
fn parse_annotations_without_declaration(p: &mut Parser, diag: DiagnosticKind) {
    let start = p.current_token_start();
    let m = p.start();
    declarations::parse_modifiers(p);
    let missing_type = p.start();
    p.error_before_current(diag, start);
    missing_type.complete(p, SyntaxKind::ERROR);
    m.complete(p, SyntaxKind::LOCAL_VAR_DECL);
}

/// Parse a try block body with a guard for dangling annotations (J01047).
fn parse_try_body_block(p: &mut Parser) {
    let m = p.start();
    p.expect_diagnostic(SyntaxKind::L_BRACE, DiagnosticKind::JExpectedLBrace);
    while !p.at(SyntaxKind::R_BRACE) && !p.at_end() {
        if p.at(SyntaxKind::AT)
            && p.nth(1) == SyntaxKind::IDENT
            && declarations::looks_like_dangling_modifiers_before_rbrace(p)
        {
            parse_annotations_without_declaration(p, DiagnosticKind::JUnexpectedInTryBlock);
        } else {
            parse_statement(p);
        }
        recovery::resync_after_fault(p, recovery::ResyncStops::STATEMENTS);
    }
    if !p.eat(SyntaxKind::R_BRACE) {
        p.missing_token_diagnostic(DiagnosticKind::JExpectedRBrace);
    }
    m.complete(p, SyntaxKind::BLOCK);
}

/// Parse a type where a statement's expression belongs, as an `ERROR` that
/// holds it: javac reads a type with no name after it as an expression, which
/// is no statement (JLS 14.8), and declares nothing.
pub(super) fn parse_type_as_expression(p: &mut Parser) {
    let m = p.start();
    let start = p.current_token_start();
    types::parse_type(p);
    p.error_over(
        DiagnosticKind::JNotAStatement,
        start,
        p.previous_token_text_end(),
    );
    m.complete(p, SyntaxKind::ERROR);
}

pub(crate) fn parse_expr_stmt(p: &mut Parser) {
    let m = p.start();
    let start = p.current_token_start();
    let first = p.nth(0);

    let Some(expr) = expressions::expr_bp(p, 0) else {
        // Failed to parse expression — no valid expression start
        p.error_diagnostic(DiagnosticKind::JExpectedExpr);
        p.bump_any();
        m.complete(p, SyntaxKind::EXPR_STMT);
        return;
    };

    // JLS 14.8: only an assignment, an increment or decrement, a method call
    // or an instance creation is a statement. javac's parser reports any
    // other expression before it looks for the `;`.
    if !is_statement_expression(expr.kind(), first) {
        let end = p.previous_token_text_end();
        p.error_over(DiagnosticKind::JNotAStatement, start, end);
    }
    p.expect_diagnostic(SyntaxKind::SEMICOLON, DiagnosticKind::JExpectedSemicolon);
    m.complete(p, SyntaxKind::EXPR_STMT);
}

/// Whether an expression of `kind` that starts with a token of kind `first`
/// may stand as a statement (JLS 14.8): an assignment, a method call, a class
/// instance creation, and an increment or decrement, which as a prefix
/// operator is the only unary expression that is one. javac's
/// `TreeInfo.isExpressionStatement` lists no array creation.
fn is_statement_expression(kind: SyntaxKind, first: SyntaxKind) -> bool {
    match kind {
        SyntaxKind::UNARY_EXPR => matches!(first, SyntaxKind::PLUS_PLUS | SyntaxKind::MINUS_MINUS),
        SyntaxKind::ASSIGN_EXPR
        | SyntaxKind::CALL_EXPR
        | SyntaxKind::NEW_EXPR
        | SyntaxKind::POSTFIX_EXPR => true,
        _ => false,
    }
}
