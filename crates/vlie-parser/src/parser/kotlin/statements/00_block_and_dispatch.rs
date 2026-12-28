// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// Kotlin statement parsing: blocks, loops, assignments, expression statements.

pub(super) use crate::parser::core::Parser;
pub(super) use crate::parser::kotlin::{declarations, expressions};
pub(super) use vlie_common::SyntaxKind;

/// Parse a block: `{ statement* }`
/// Wraps content in `KT_BLOCK`.
pub(crate) fn parse_block(p: &mut Parser) {
    let m = p.start();
    // Track function body depth so property accessor loop knows not to run for local props.
    // Reset newline depth so statement-separating newlines remain significant.
    let saved_ctx = p.context_error_code;
    p.context_error_code = Some(DiagnosticKind::KExpectedLBrace);
    p.with_function_body(|p| {
        p.with_newlines_reset(|p| {
            p.kt_expect(SyntaxKind::L_BRACE);
            // Restore caller context if one was set, otherwise use KtExpectedRBrace.
            // This lets callers like parse_try_expr cascade their context into body errors.
            p.context_error_code = saved_ctx.or(Some(DiagnosticKind::KExpectedRBrace));
            let had_content = parse_statements(p);
            p.context_error_code = Some(DiagnosticKind::KExpectedRBrace);
            p.kt_expect_block_close(had_content);
        });
    });
    p.context_error_code = saved_ctx;
    m.complete(p, SyntaxKind::KT_BLOCK);
}

/// Parse a declaration's body block: a function's, an accessor's, a
/// constructor's or an `init` block's. A body starts with no context code
/// of its own, as an incremental reparse of the body does (REQ-9883), so a
/// full parse and a reparse report the same errors in it; the enclosing
/// class body's code comes back once the body ends.
pub(crate) fn parse_body_block(p: &mut Parser) {
    let saved = p.context_error_code.take();
    parse_block(p);
    p.context_error_code = saved;
}

/// Parse statements until `}` or EOF. Returns true if any content was parsed.
pub(crate) fn parse_statements(p: &mut Parser) -> bool {
    let mut had_content = false;
    // PSI accepts `{ -> ... }` as a lambda-style block body (e.g., in do-while).
    // Keep parsing but mark it as invalid in a statement block.
    if p.at(SyntaxKind::ARROW) {
        p.error_and_bump_diagnostic(p.context_kind_or(DiagnosticKind::KUnexpectedInStatement));
        had_content = true;
    }
    while !p.at(SyntaxKind::R_BRACE) && !p.at_end() {
        // Skip optional semicolons
        if p.at(SyntaxKind::SEMICOLON) {
            p.bump();
            continue;
        }
        parse_statement(p);
        had_content = true;
        recover_missing_separator(p);
    }
    had_content
}

/// Report a statement that starts on the line where the one before it ends,
/// with no `;` between them. As in kotlinc, a keyword starts the next
/// statement, and anything else is skipped up to the end of the line.
/// A token that starts no statement is left to the statement's own error.
fn recover_missing_separator(p: &mut Parser) {
    if p.has_newline_before_nth(0) || !(starts_declaration(p) || starts_expression_statement(p)) {
        return;
    }
    p.error_diagnostic(DiagnosticKind::KMissingStatementSeparator);
    if !(p.at(SyntaxKind::AT) || starts_operand(p)) {
        return;
    }
    let start = p.current_pos();
    p.skip_to_recovery_point(|p| {
        p.current_pos() != start
            && (p.has_newline_before_nth(0)
                || matches!(
                    p.current(),
                    SyntaxKind::SEMICOLON | SyntaxKind::L_BRACE | SyntaxKind::R_BRACE
                ))
    });
}

/// Whether the current token is a keyword that starts a declaration, or the
/// `@` of an annotation before one.
pub(crate) fn starts_declaration(p: &Parser) -> bool {
    matches!(
        p.current(),
        SyntaxKind::KT_VAL_KW
            | SyntaxKind::KT_VAR_KW
            | SyntaxKind::KT_FUN_KW
            | SyntaxKind::KT_CLASS_KW
            | SyntaxKind::KT_INTERFACE_KW
            | SyntaxKind::KT_OBJECT_KW
            | SyntaxKind::KT_TYPEALIAS_KW
            | SyntaxKind::AT
    )
}

/// The keyword of the declaration that starts at the current token, on a line
/// of its own and past its annotations and modifiers. No open parenthesis
/// holds a declaration, so one that the keyword interrupts was never closed.
/// A function with no name is an expression, which gives `None`.
pub(crate) fn declaration_on_new_line(p: &Parser) -> Option<SyntaxKind> {
    if !p.has_newline_before_nth(0) {
        return None;
    }
    let mut at = skip_annotations(p, 0);
    while p.nth(at) == SyntaxKind::IDENT && declarations::is_modifier_keyword(p.nth_text(at)) {
        at = skip_annotations(p, at + 1);
    }
    let keyword = p.nth(at);
    let next = p.nth(at + 1);
    let declares = match keyword {
        SyntaxKind::KT_VAL_KW
        | SyntaxKind::KT_VAR_KW
        | SyntaxKind::KT_CLASS_KW
        | SyntaxKind::KT_INTERFACE_KW
        | SyntaxKind::KT_TYPEALIAS_KW => true,
        SyntaxKind::KT_OBJECT_KW => next == SyntaxKind::IDENT,
        // `fun Type.(` is an anonymous function with a receiver.
        SyntaxKind::KT_FUN_KW => {
            next == SyntaxKind::LT
                || (next == SyntaxKind::IDENT
                    && !(p.nth(at + 2) == SyntaxKind::DOT && p.nth(at + 3) == SyntaxKind::L_PAREN))
        }
        _ => false,
    };
    declares.then_some(keyword)
}

/// Whether the declaration that starts at the current token follows an
/// argument list whose `)` is missing. A named function can also be an
/// argument, one kotlinc rejects for its name alone, so it is a declaration
/// only when no `,` or `)` of the list comes after it.
pub(crate) fn at_declaration_after_unclosed_list(p: &Parser) -> bool {
    match declaration_on_new_line(p) {
        Some(SyntaxKind::KT_FUN_KW) => !list_goes_on_after_function(p),
        Some(_) => true,
        None => false,
    }
}

/// Whether the function at the current token is followed by the `,` or the
/// `)` of the list around it, and not by the end of the block or the file or
/// by another declaration.
fn list_goes_on_after_function(p: &Parser) -> bool {
    let mut depth = 0usize;
    let mut offset = 0;
    // Until the body, a `<` opens type parameters or arguments, whose commas
    // are not the list's.
    let mut in_signature = true;
    let mut past_keyword = false;
    loop {
        match p.nth(offset) {
            SyntaxKind::EOF => return false,
            SyntaxKind::LT if in_signature => {
                offset = skip_balanced_angles(p, offset);
                continue;
            }
            SyntaxKind::COMMA | SyntaxKind::R_PAREN if depth == 0 => return true,
            SyntaxKind::R_BRACE if depth == 0 => return false,
            SyntaxKind::EQ if depth == 0 => in_signature = false,
            SyntaxKind::L_BRACE => {
                in_signature = false;
                depth += 1;
            }
            SyntaxKind::L_PAREN | SyntaxKind::L_BRACKET => depth += 1,
            SyntaxKind::R_PAREN | SyntaxKind::R_BRACE | SyntaxKind::R_BRACKET => {
                depth = depth.saturating_sub(1);
            }
            SyntaxKind::KT_FUN_KW if !past_keyword => past_keyword = true,
            SyntaxKind::KT_FUN_KW
            | SyntaxKind::KT_VAL_KW
            | SyntaxKind::KT_VAR_KW
            | SyntaxKind::KT_CLASS_KW
            | SyntaxKind::KT_INTERFACE_KW
            | SyntaxKind::KT_OBJECT_KW
            | SyntaxKind::KT_TYPEALIAS_KW
                if depth == 0 && p.has_newline_before_nth(offset) =>
            {
                return false;
            }
            _ => {}
        }
        offset += 1;
    }
}

/// Whether a parameter list ends at the current token with its `)` missing:
/// at a `;`, a brace or a declaration on its own line. A `val` or a `var`
/// there is a parameter's.
pub(crate) fn at_unclosed_parameter_list_end(p: &Parser) -> bool {
    matches!(
        p.current(),
        SyntaxKind::SEMICOLON | SyntaxKind::L_BRACE | SyntaxKind::R_BRACE
    ) || declaration_on_new_line(p)
        .is_some_and(|keyword| !matches!(keyword, SyntaxKind::KT_VAL_KW | SyntaxKind::KT_VAR_KW))
}

/// Whether the current token can start an expression that no expression before
/// it takes in: a name, a literal, a parenthesis, or an expression's keyword.
fn starts_expression_statement(p: &Parser) -> bool {
    starts_operand(p)
        || matches!(
            p.current(),
            SyntaxKind::KT_IF_KW
                | SyntaxKind::KT_WHEN_KW
                | SyntaxKind::KT_TRY_KW
                | SyntaxKind::KT_FOR_KW
                | SyntaxKind::KT_WHILE_KW
                | SyntaxKind::KT_DO_KW
                | SyntaxKind::KT_RETURN_KW
                | SyntaxKind::KT_THROW_KW
                | SyntaxKind::KT_BREAK_KW
                | SyntaxKind::KT_CONTINUE_KW
                | SyntaxKind::KT_THIS_KW
                | SyntaxKind::KT_SUPER_KW
                | SyntaxKind::KT_NULL_KW
                | SyntaxKind::KT_TRUE_KW
                | SyntaxKind::KT_FALSE_KW
        )
}

/// Whether the current token starts an operand with no keyword: a name, a
/// literal or a parenthesis.
fn starts_operand(p: &Parser) -> bool {
    matches!(
        p.current(),
        SyntaxKind::IDENT
            | SyntaxKind::INT_LITERAL
            | SyntaxKind::LONG_LITERAL
            | SyntaxKind::UINT_LITERAL
            | SyntaxKind::ULONG_LITERAL
            | SyntaxKind::FLOAT_LITERAL
            | SyntaxKind::DOUBLE_LITERAL
            | SyntaxKind::CHAR_LITERAL
            | SyntaxKind::STRING_LITERAL
            | SyntaxKind::STRING_TEMPLATE_START
            | SyntaxKind::L_PAREN
    )
}

/// Parse a single statement.
/// Dispatch order: loop keywords, declaration keywords, then expression (possibly assignment).
pub(crate) fn parse_statement(p: &mut Parser) {
    match p.current() {
        SyntaxKind::KT_FOR_KW => {
            parse_for_stmt(p);
        }
        SyntaxKind::KT_WHILE_KW => {
            parse_while_stmt(p);
        }
        SyntaxKind::KT_DO_KW => {
            parse_do_while_stmt(p);
        }
        SyntaxKind::KT_PACKAGE_KW => {
            // A package directive is only valid at file scope. Keep its tail in
            // the error node so its name never becomes a separate statement.
            let m = p.start();
            p.error_context_diagnostic(DiagnosticKind::KUnexpectedInStatement);
            p.bump();
            p.skip_into_error(m, |p| {
                matches!(p.current(), SyntaxKind::SEMICOLON | SyntaxKind::R_BRACE)
                    || p.has_newline_before_nth(0)
            });
        }
        // Declarations: val, var, fun, class, interface, object, typealias
        SyntaxKind::KT_VAL_KW
        | SyntaxKind::KT_VAR_KW
        | SyntaxKind::KT_CLASS_KW
        | SyntaxKind::KT_INTERFACE_KW
        | SyntaxKind::KT_TYPEALIAS_KW => {
            declarations::parse_declaration(p);
        }
        SyntaxKind::KT_FUN_KW => {
            let paren_start = p.nth(1) == SyntaxKind::L_PAREN;
            let named_receiver = paren_start
                && declarations::parenthesized_receiver_end(p, 1).is_some_and(|end| {
                    matches!(p.nth(end), SyntaxKind::DOT | SyntaxKind::SAFE_DOT)
                        && p.nth(end + 1) == SyntaxKind::IDENT
                });
            let anonymous_receiver = p.nth(1) == SyntaxKind::IDENT
                && matches!(p.nth(2), SyntaxKind::DOT | SyntaxKind::SAFE_DOT)
                && p.nth(3) == SyntaxKind::L_PAREN;
            if (paren_start && !named_receiver) || anonymous_receiver {
                expressions::parse_expr(p);
            } else {
                declarations::parse_declaration(p);
            }
        }
        SyntaxKind::KT_OBJECT_KW => {
            // `object Name` = declaration; `object :` / `object {` = expression (object literal)
            if p.nth(1) == SyntaxKind::IDENT {
                declarations::parse_declaration(p);
            } else {
                expressions::parse_expr(p);
            }
        }
        SyntaxKind::L_PAREN | SyntaxKind::L_BRACKET if is_full_form_destructuring_start(p) => {
            declarations::parse_full_form_destructuring_property(p);
        }
        SyntaxKind::AT => {
            // Could be annotation before declaration or annotated expression.
            // Exception: `@Ann object: Any() {}` is an annotated object literal, not a declaration.
            // Declaration would be `@Ann object Name { }` (object followed by an IDENT name).
            if annotations_followed_by_unnamed_object(p) {
                expressions::parse_expr(p);
            } else {
                // Try as declaration first.
                let cp = p.checkpoint();
                if !declarations::parse_declaration(p) {
                    p.rollback(cp);
                    expressions::parse_expr(p);
                }
            }
        }
        SyntaxKind::IDENT => {
            // Could be a modifier-prefixed declaration or expression/assignment.
            // Use checkpoint to rollback if modifiers are consumed but no declaration follows.
            if is_declaration_start(p) {
                let cp = p.checkpoint();
                if !declarations::parse_declaration(p) {
                    p.rollback(cp);
                    expressions::parse_expr(p);
                }
            } else {
                expressions::parse_expr(p);
            }
        }
        _ => {
            if expressions::is_expr_start(p.current()) {
                expressions::parse_expr(p);
            } else {
                // Error recovery: skip token. Use context_error_code if set (e.g. K01039 for if body).
                p.error_and_bump_context_diagnostic(DiagnosticKind::KUnexpectedInStatement);
            }
        }
    }
}

/// Returns true when `@annotations object` is followed by `:` or `{` (object literal),
/// not by an IDENT name (object declaration). In this case the annotation must wrap the
/// object literal in KT_ANNOTATED_EXPR rather than being absorbed into a declaration's
/// KT_MODIFIER_LIST.
pub(crate) fn annotations_followed_by_unnamed_object(p: &Parser) -> bool {
    let offset = skip_annotations(p, 0);
    // Now check: is the next token `object` NOT followed by an IDENT name?
    if p.nth(offset) == SyntaxKind::KT_OBJECT_KW {
        let after_object = p.nth(offset + 1);
        // Object literal: object : ... or object { ... }
        // Object declaration: object Name
        return after_object != SyntaxKind::IDENT;
    }
    false
}

/// Returns the lookahead offset just past the annotations that start at `offset`.
/// Each is `@ [target:] ([...] | Name[<...>](.Name[<...>])* [(balanced)])`.
pub(crate) fn skip_annotations(p: &Parser, mut offset: usize) -> usize {
    while p.nth(offset) == SyntaxKind::AT {
        offset += 1; // skip @
        // Optional use-site target: `@property:Name` or `@property:[A B]`
        if p.nth(offset) == SyntaxKind::IDENT && p.nth(offset + 1) == SyntaxKind::COLON {
            offset += 2;
        }
        if p.nth(offset) == SyntaxKind::L_BRACKET {
            // Bracket annotation: skip to ]
            offset += 1;
            let mut depth = 1;
            while depth > 0 && p.nth(offset) != SyntaxKind::EOF {
                if p.nth(offset) == SyntaxKind::L_BRACKET {
                    depth += 1;
                } else if p.nth(offset) == SyntaxKind::R_BRACKET {
                    depth -= 1;
                }
                offset += 1;
            }
        } else {
            // Simple: skip qualified name with optional per-segment type arguments
            if p.nth(offset) == SyntaxKind::IDENT {
                offset += 1;
                offset = skip_balanced_angles(p, offset);
                while p.nth(offset) == SyntaxKind::DOT && p.nth(offset + 1) == SyntaxKind::IDENT {
                    offset += 2;
                    offset = skip_balanced_angles(p, offset);
                }
            }
            // Optional arg list
            if p.nth(offset) == SyntaxKind::L_PAREN {
                offset += 1;
                let mut depth = 1;
                while depth > 0 && p.nth(offset) != SyntaxKind::EOF {
                    if p.nth(offset) == SyntaxKind::L_PAREN {
                        depth += 1;
                    } else if p.nth(offset) == SyntaxKind::R_PAREN {
                        depth -= 1;
                    }
                    offset += 1;
                }
            }
        }
    }
    offset
}

/// Skip balanced `<...>` type arguments starting at `offset`, if present.
fn skip_balanced_angles(p: &Parser, mut offset: usize) -> usize {
    if p.nth(offset) != SyntaxKind::LT {
        return offset;
    }
    offset += 1;
    let mut depth = 1usize;
    while depth > 0 && p.nth(offset) != SyntaxKind::EOF {
        match p.nth(offset) {
            SyntaxKind::LT => depth += 1,
            SyntaxKind::GT => depth -= 1,
            _ => {}
        }
        offset += 1;
    }
    offset
}

/// Returns true when `(` or `[` opens a full-form destructuring declaration: the first
/// entry starts with `val` or `var`, optionally after annotations and modifier keywords
/// (`(val a, val b) = x`, `[@Ann val a] = x`). A parenthesized annotated expression
/// (`(@Ann x as T)`) or a collection literal (`[x, y]`) has no `val`/`var` there.
fn is_full_form_destructuring_start(p: &Parser) -> bool {
    let mut offset = skip_annotations(p, 1);
    while p.nth(offset) == SyntaxKind::IDENT
        && declarations::is_modifier_keyword_pub(p.nth_text(offset))
    {
        offset += 1;
        offset = skip_annotations(p, offset);
    }
    matches!(p.nth(offset), SyntaxKind::KT_VAL_KW | SyntaxKind::KT_VAR_KW)
}

/// Check if current position starts a declaration (modifier keywords before decl keywords).
pub(crate) fn is_declaration_start(p: &mut Parser) -> bool {
    let text = p.current_text().to_owned();
    match text.as_str() {
        // Soft keywords that prefix declarations
        "enum" | "data" | "sealed" | "annotation" | "value" | "companion" | "inner" | "const"
        | "abstract" | "open" | "final" | "override" | "private" | "protected" | "public"
        | "internal" | "lateinit" | "tailrec" | "inline" | "noinline" | "crossinline"
        | "external" | "operator" | "infix" | "actual" | "expect" => true,
        // `suspend` is a declaration modifier UNLESS followed by `fun(` (anonymous function)
        "suspend" => !(p.nth(1) == SyntaxKind::KT_FUN_KW && p.nth(2) == SyntaxKind::L_PAREN),
        // `constructor` is only a declaration start when followed by `(` (params) or `{`
        "constructor" if matches!(p.nth(1), SyntaxKind::L_PAREN | SyntaxKind::L_BRACE) => true,
        // `init` is only a declaration start when followed by `{` (init block)
        "init" if p.nth(1) == SyntaxKind::L_BRACE => true,
        // `context(...)` before a declaration (context parameters)
        "context" if p.nth(1) == SyntaxKind::L_PAREN => true,
        _ => false,
    }
}
