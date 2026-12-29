// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

use crate::parser::diagnostic::DiagnosticKind;

// === Public API ===

/// Parse a block: `{ stmt* }`.
pub(crate) fn parse_block(p: &mut Parser) -> CompletedMarker {
    parse_statements_in_braces(p, false)
}

/// Parse or stub a Java method, constructor, or initializer body.
pub(crate) fn parse_body(p: &mut Parser) -> CompletedMarker {
    if !p.at(SyntaxKind::L_BRACE) {
        return if p.is_diet() {
            stub_body_without_brace(p)
        } else {
            parse_block(p)
        };
    }
    let end = recovery::member_body_end(p);
    let body = if p.is_diet() {
        let marker = p.start();
        while p.current_pos() < end.position {
            p.bump();
        }
        marker.complete(p, SyntaxKind::BLOCK_STUB)
    } else if let Some(modifier) = &end.stray_modifier {
        p.with_token_limit(end.position, modifier.annotations, |p| {
            parse_statements_in_braces(p, true)
        })
    } else {
        parse_block(p)
    };
    if let Some(modifier) = end.stray_modifier {
        p.error_over(modifier.error, modifier.start, modifier.end);
    }
    body
}

/// Stub a body whose `{` is missing, which ends where its statements do. Only
/// reading them finds that end, because no brace opens the body.
fn stub_body_without_brace(p: &mut Parser) -> CompletedMarker {
    let checkpoint = p.checkpoint();
    // A body in full reads each body nested in it once.
    p.with_full_bodies(parse_block);
    let end = p.current_pos();
    p.rollback(checkpoint);
    let stub = p.start();
    while p.current_pos() < end {
        p.bump();
    }
    stub.complete(p, SyntaxKind::BLOCK_STUB)
}

/// Parse statements inside braces or up to the scanner's recovery boundary.
fn parse_statements_in_braces(p: &mut Parser, recovering: bool) -> CompletedMarker {
    let marker = p.start();
    p.expect_diagnostic(SyntaxKind::L_BRACE, DiagnosticKind::JExpectedLBrace);
    while !p.at_end() && (recovering || !p.at(SyntaxKind::R_BRACE)) {
        if matches!(p.current(), SyntaxKind::CASE_KW | SyntaxKind::DEFAULT_KW) {
            parse_orphaned_switch_groups(p);
        } else {
            parse_statement(p);
            recovery::resync_after_fault(p, recovery::ResyncStops::STATEMENTS);
        }
    }
    if recovering {
        // Fuel exhaustion can leave input inside the fenced body.
        if p.has_remaining_tokens() {
            let tail = p.start();
            while p.has_remaining_tokens() {
                p.bump();
            }
            tail.complete(p, SyntaxKind::ERROR);
        }
    } else if !p.eat(SyntaxKind::R_BRACE) {
        p.missing_token_diagnostic(DiagnosticKind::JExpectedRBrace);
    }
    marker.complete(p, SyntaxKind::BLOCK)
}

/// Parse a single statement, taking one level of the thread's recursion
/// budget for it, since blocks and unbraced bodies nest statements (REQ-9889).
pub(crate) fn parse_statement(p: &mut Parser) {
    let Some(_depth) = vlie_common::depth::enter() else {
        p.depth_exceeded(DiagnosticKind::JInternalLimit);
        return;
    };
    match p.current() {
        SyntaxKind::L_BRACE => {
            parse_block(p);
        }
        SyntaxKind::IF_KW => parse_if_stmt(p),
        SyntaxKind::FOR_KW => parse_for_stmt(p),
        SyntaxKind::WHILE_KW => parse_while_stmt(p),
        SyntaxKind::DO_KW => parse_do_while_stmt(p),
        SyntaxKind::SWITCH_KW => parse_switch_stmt(p),
        SyntaxKind::TRY_KW => parse_try_stmt(p),
        SyntaxKind::RETURN_KW => parse_return_stmt(p),
        SyntaxKind::THROW_KW => parse_throw_stmt(p),
        SyntaxKind::BREAK_KW => parse_break_stmt(p),
        SyntaxKind::CONTINUE_KW => parse_continue_stmt(p),
        SyntaxKind::ASSERT_KW => parse_assert_stmt(p),
        SyntaxKind::SYNCHRONIZED_KW => parse_synchronized_stmt(p),
        SyntaxKind::ELSE_KW
        | SyntaxKind::CATCH_KW
        | SyntaxKind::FINALLY_KW
        | SyntaxKind::DEFAULT_KW
        | SyntaxKind::CASE_KW => parse_orphaned_clause(p),
        SyntaxKind::SEMICOLON => {
            let m = p.start();
            p.bump();
            m.complete(p, SyntaxKind::EMPTY_STMT);
        }
        SyntaxKind::IDENT if p.current_text() == "yield" && looks_like_yield_stmt(p) => {
            parse_yield_stmt(p);
        }
        // Labeled statement: IDENT `:` stmt
        SyntaxKind::IDENT if p.nth(1) == SyntaxKind::COLON => parse_labeled_stmt(p),
        // Local type declarations: class, interface, enum, record (possibly with modifiers)
        SyntaxKind::CLASS_KW | SyntaxKind::INTERFACE_KW | SyntaxKind::ENUM_KW => {
            declarations::parse_type_declaration_stmt(p);
        }
        SyntaxKind::AT if p.nth(1) == SyntaxKind::INTERFACE_KW => {
            declarations::parse_type_declaration_stmt(p);
        }
        SyntaxKind::IDENT
            if p.current_text() == "record"
                && (p.nth(1) == SyntaxKind::IDENT || p.nth(1) == SyntaxKind::LT) =>
        {
            declarations::parse_type_declaration_stmt(p);
        }
        _ => {
            // `@` followed by a non-IDENT, non-@interface token cannot start a valid annotation
            // and would catastrophically mis-parse (e.g. `@ int x` or `@ }` in do-body).
            // Emit J01028 and consume only the `@`, leaving the following token for the caller.
            if p.at(SyntaxKind::AT)
                && !matches!(p.nth(1), SyntaxKind::IDENT | SyntaxKind::INTERFACE_KW)
            {
                // javac finds the annotation's name missing at the end of
                // the `@`.
                let (at_start, at_end) = (p.current_token_start(), p.current_token_end());
                p.error_over_found_at(
                    DiagnosticKind::JUnexpectedInStatement,
                    at_start,
                    at_end,
                    at_end,
                );
                p.bump(); // consume @
                return;
            }
            // Could be local variable declaration or expression statement.
            // Local var: `final? Type name ...` or `var name = ...`
            // Also handle modifier + type declaration (e.g. `final class X {}`, `abstract class Y {}`)
            if looks_like_local_type_decl(p) {
                // A block statement can't start with `static` (JLS 14.3): a
                // local class is never static, so javac rejects the token as
                // no start of a statement. The declaration is still parsed.
                if p.at(SyntaxKind::STATIC_KW) {
                    p.error_diagnostic(DiagnosticKind::JUnexpectedInStatement);
                }
                declarations::parse_type_declaration_stmt(p);
            } else if p.at(SyntaxKind::PUBLIC_KW)
                || p.at(SyntaxKind::PRIVATE_KW)
                || p.at(SyntaxKind::PROTECTED_KW)
            {
                // Visibility modifiers on local variable - parse as local var, error will be emitted
                parse_local_var_decl(p);
            } else if looks_like_type_without_name(p) {
                let m = p.start();
                parse_type_as_expression(p);
                p.expect_diagnostic(SyntaxKind::SEMICOLON, DiagnosticKind::JExpectedSemicolon);
                m.complete(p, SyntaxKind::EXPR_STMT);
            } else if looks_like_local_var(p) {
                parse_local_var_decl(p);
            } else if expressions::is_expr_start(p.current())
                || is_primitive_type_kw(p.current())
                || p.at(SyntaxKind::VOID_KW)
            {
                // A primitive type that `looks_like_local_var` rejected, or
                // `void`, starts a class literal such as `int[].class.getName()`.
                parse_expr_stmt(p);
            } else if p.at(SyntaxKind::LT) && types::try_type_arguments(p) {
                // Explicit type arguments: `<T>super(...)` or `<T>this(...)` constructor call.
                parse_expr_stmt(p);
            } else if is_stray_operator_statement(p) {
                // `= expr;` reads as a local variable's initializer with its
                // type and name missing, and `>> x;` as an operation with its
                // left operand missing: one fault each, at the operator.
                let kind = if p.at(SyntaxKind::EQ) {
                    DiagnosticKind::JExpectedType
                } else {
                    DiagnosticKind::JUnexpectedInStatement
                };
                let m = p.start();
                expressions::parse_operand_of_stray_operator(p, kind);
                p.expect_diagnostic(SyntaxKind::SEMICOLON, DiagnosticKind::JExpectedSemicolon);
                m.complete(p, SyntaxKind::EXPR_STMT);
            } else {
                // Unexpected token at statement level - E1101
                p.error_diagnostic(DiagnosticKind::JUnexpectedInStatement);
                if !p.at_end() {
                    p.bump_any();
                }
            }
        }
    }
}

/// A `case` or `default` label among a block's statements. javac's `block()`
/// reports it once and reads switch block statement groups up to the closing
/// brace, so the labels and statements after it are no fault of their own.
/// The groups belong to no switch, so they stand in one `ERROR` node.
fn parse_orphaned_switch_groups(p: &mut Parser) {
    // A rule's block reads its own orphaned groups, without passing through
    // `parse_statement`, so this level counts against the budget here.
    let Some(_depth) = vlie_common::depth::enter() else {
        p.depth_exceeded(DiagnosticKind::JInternalLimit);
        return;
    };
    let m = p.start();
    p.error_diagnostic(DiagnosticKind::JOrphanedCaseOrDefault);
    while !p.at(SyntaxKind::R_BRACE) && !p.at_end() {
        parse_switch_case(p);
    }
    m.complete(p, SyntaxKind::ERROR);
}

/// A clause with no statement to belong to: `else` with no `if`, `catch` or
/// `finally` with no `try`, and a `case` or `default` label outside a switch.
/// The clause is reported at its keyword and read whole, as javac's parser
/// reads it, so its parts report no fault of their own: `else` takes the
/// statement after it, `catch` its parameter and block, `finally` its block,
/// and a label its constants and the `:` or `->` after them.
fn parse_orphaned_clause(p: &mut Parser) {
    let kind = match p.current() {
        SyntaxKind::ELSE_KW => DiagnosticKind::JElseWithoutIf,
        SyntaxKind::CATCH_KW => DiagnosticKind::JCatchWithoutTry,
        SyntaxKind::FINALLY_KW => DiagnosticKind::JFinallyWithoutTry,
        _ => DiagnosticKind::JOrphanedCaseOrDefault,
    };
    let m = p.start();
    p.error_diagnostic(kind);
    match p.current() {
        SyntaxKind::CATCH_KW => {
            parse_catch_clause(p);
            m.complete(p, SyntaxKind::ERROR);
        }
        SyntaxKind::CASE_KW => {
            p.bump();
            expressions::parse_expr(p);
            while p.eat(SyntaxKind::COMMA) {
                expressions::parse_expr(p);
            }
            if p.at(SyntaxKind::COLON) || p.at(SyntaxKind::ARROW) {
                p.bump();
            }
            m.complete(p, SyntaxKind::ERROR);
        }
        SyntaxKind::DEFAULT_KW => {
            p.bump();
            if p.at(SyntaxKind::COLON) || p.at(SyntaxKind::ARROW) {
                p.bump();
            }
            m.complete(p, SyntaxKind::ERROR);
        }
        _ => {
            p.bump();
            m.complete(p, SyntaxKind::ERROR);
            if !p.at(SyntaxKind::R_BRACE) && !p.at_end() {
                parse_statement(p);
            }
        }
    }
}

/// Whether `yield (` starts a `yield` statement whose value is parenthesized
/// or a lambda, as javac's parser decides it: a `->` after the matching `)`
/// makes the value a lambda, `yield (a, b) -> a` among them, and otherwise
/// parentheses that hold nothing, or a comma outside any nested parentheses
/// or type arguments, are a call's arguments, so the statement is a call of a
/// method named `yield`.
fn parenthesized_yield_value(p: &Parser) -> bool {
    let mut n = 2;
    let mut depth = 1u32;
    let mut in_type_args = false;
    let mut has_comma = false;
    while depth > 0 {
        match p.nth(n) {
            SyntaxKind::EOF => return true,
            SyntaxKind::L_PAREN => depth += 1,
            SyntaxKind::R_PAREN => depth -= 1,
            SyntaxKind::COMMA if depth == 1 && !in_type_args => has_comma = true,
            SyntaxKind::LT => in_type_args = true,
            SyntaxKind::GT => in_type_args = false,
            _ => {}
        }
        n += 1;
    }
    let empty = n == 3;
    (!has_comma && !empty) || p.nth(n) == SyntaxKind::ARROW
}

/// Whether the statement starts with an infix or assignment operator, which
/// no expression starts with.
fn is_stray_operator_statement(p: &Parser) -> bool {
    (expressions::is_infix_op(p.current()) || expressions::is_assignment_op(p.current()))
        && !expressions::is_expr_start(p.current())
}

fn looks_like_yield_stmt(p: &Parser) -> bool {
    if p.nth(1) == SyntaxKind::SEMICOLON {
        return true;
    }
    if p.nth(1) == SyntaxKind::L_PAREN {
        return parenthesized_yield_value(p);
    }

    // `yield ++x;` yields a pre-increment, while `yield++;` increments a
    // variable named `yield`: only a `;` after the operator decides.
    if matches!(p.nth(1), SyntaxKind::PLUS_PLUS | SyntaxKind::MINUS_MINUS) {
        return p.nth(2) != SyntaxKind::SEMICOLON;
    }

    !matches!(
        p.nth(1),
        SyntaxKind::DOT
            | SyntaxKind::L_BRACKET
            | SyntaxKind::EQ
            | SyntaxKind::PLUS_EQ
            | SyntaxKind::MINUS_EQ
            | SyntaxKind::STAR_EQ
            | SyntaxKind::SLASH_EQ
            | SyntaxKind::PERCENT_EQ
            | SyntaxKind::AMP_EQ
            | SyntaxKind::PIPE_EQ
            | SyntaxKind::CARET_EQ
            | SyntaxKind::LT_LT_EQ
            | SyntaxKind::GT_GT_EQ
            | SyntaxKind::GT_GT_GT_EQ
    )
}
