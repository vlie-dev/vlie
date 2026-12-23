// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Label ===

/// Parse the `@label` that qualifies a jump (`return@label`) as a `KT_LABEL`,
/// if one follows on the same line.
pub(crate) fn parse_jump_label(p: &mut Parser) {
    if at_label_ref(p) {
        let m = p.start();
        parse_label_ref(p);
        m.complete(p, SyntaxKind::KT_LABEL);
    }
}

/// Parse the `@label` that qualifies `this` or `super`, if one follows on the
/// same line. Its tokens belong to the enclosing expression node.
pub(crate) fn parse_receiver_label(p: &mut Parser) {
    if at_label_ref(p) {
        parse_label_ref(p);
    }
}

/// Whether an `@` here starts a label reference. One on the next line starts
/// an annotation of the next statement.
fn at_label_ref(p: &Parser) -> bool {
    p.at(SyntaxKind::AT) && !p.at_newline_boundary()
}

/// Parse `@label`. The `@` must follow the keyword directly, so
/// `return @Ann value` is a misplaced label and not an annotated value.
fn parse_label_ref(p: &mut Parser) {
    // The label reports its own mistakes; the enclosing construct's code
    // comes back once the label ends.
    let saved = p.context_error_code.take();
    if !p.follows_previous_directly() {
        p.error_diagnostic(DiagnosticKind::KSpaceBeforeLabel);
    }
    p.bump(); // @
    if p.at(SyntaxKind::IDENT) {
        crate::parser::kotlin::declarations::kt_parse_name_ref(p); // label name
    } else if p.current() != SyntaxKind::EOF {
        p.error_diagnostic(DiagnosticKind::KExpectedLabelName);
    }
    p.context_error_code = saved;
}

/// Parse a control structure body (expression or block).
/// Parse the body of a when entry after `->`.
/// In Kotlin, the when entry body is an expression (which may be a lambda `{ ... }`).
/// Unlike if/for/while bodies, `{` here is NOT a plain block — it's always parsed as
/// an expression (lambda). Multi-statement bodies like `{ a(); b() }` are lambdas
/// that return Unit. Loop statements (for/while/do) are also allowed.
pub(crate) fn parse_when_entry_body(p: &mut Parser) {
    if p.at(SyntaxKind::SEMICOLON) {
        // Empty body
        p.bump();
    } else if p.at(SyntaxKind::L_BRACE) {
        // `{ ... }` after `->`: PSI treats as BLOCK if it looks like statements,
        // but as a lambda if it contains `param ->`. We parse as block only when
        // the braces do NOT contain a lambda arrow pattern.
        if looks_like_lambda(p) {
            parse_expr(p);
        } else {
            crate::parser::kotlin::statements::parse_block(p);
        }
    } else if p.at(SyntaxKind::AT) && annotated_brace_is_block(p) {
        // `@Ann { ... }` in when-entry body: `{...}` without `->` is a BLOCK, not lambda.
        // PSI: ANNOTATED_EXPRESSION(ANNOTATION_ENTRY, BLOCK).
        let m = p.start();
        while p.at(SyntaxKind::AT) {
            crate::parser::kotlin::declarations::parse_annotation(p);
        }
        crate::parser::kotlin::statements::parse_block(p);
        m.complete(p, SyntaxKind::KT_ANNOTATED_EXPR);
    } else if matches!(
        p.current(),
        SyntaxKind::KT_FOR_KW | SyntaxKind::KT_WHILE_KW | SyntaxKind::KT_DO_KW
    ) {
        crate::parser::kotlin::statements::parse_statement(p);
    } else if parse_expr(p).is_none() && p.current() != SyntaxKind::EOF {
        // No body to parse, typically because an earlier diagnostic (e.g. a missing
        // `->`) already left the cursor sitting on the entry's closing token.
        let em = p.start();
        em.complete(p, SyntaxKind::ERROR);
    }
}

/// Check if the current `{` starts a lambda (has `->` at depth 0) rather than a block.
pub(crate) fn looks_like_lambda(p: &mut Parser) -> bool {
    // Scan tokens after the opening `{` looking for `->` at nesting depth 0
    let mut depth = 0i32;
    let mut i = 1; // start after `{`
    loop {
        let tok = p.nth(i);
        match tok {
            SyntaxKind::EOF => return false,
            SyntaxKind::L_BRACE | SyntaxKind::L_PAREN | SyntaxKind::L_BRACKET => depth += 1,
            SyntaxKind::R_BRACE => {
                if depth == 0 {
                    return false; // reached closing brace without finding ->
                }
                depth -= 1;
            }
            SyntaxKind::R_PAREN | SyntaxKind::R_BRACKET => depth -= 1,
            SyntaxKind::ARROW if depth == 0 => {
                return true;
            }
            _ => {}
        }
        i += 1;
    }
}

/// Returns true if `@Ann... {` where the `{` is not followed by `->` (i.e., it's a block,
/// not a lambda). Used to distinguish `@Ann { block }` (if-body) from `@Ann { -> lambda }`.
/// Scan inside `{...}` from `offset` (pointing to the first token after `{`) for
/// `->` at brace-depth 1. Returns `true` if `{...}` is a block (no `->` found),
/// `false` if it's a lambda (`->` found at depth 1).
pub(crate) fn scan_brace_for_arrow(p: &Parser, mut offset: usize) -> bool {
    let mut depth = 1i32;
    loop {
        match p.nth(offset) {
            SyntaxKind::EOF => return true,
            SyntaxKind::L_BRACE | SyntaxKind::L_PAREN | SyntaxKind::L_BRACKET => {
                depth += 1;
            }
            SyntaxKind::R_BRACE => {
                depth -= 1;
                if depth == 0 {
                    return true; // reached `}` without `->` at depth 1 → block
                }
            }
            SyntaxKind::R_PAREN | SyntaxKind::R_BRACKET => {
                depth -= 1;
            }
            SyntaxKind::ARROW if depth == 1 => return false, // lambda
            // `a as () -> Unit` inside control-structure braces is a block statement;
            // the arrow belongs to function-type syntax, not lambda params.
            SyntaxKind::KT_AS_KW | SyntaxKind::KT_AS_SAFE_KW if depth == 1 => return true,
            // Declaration keywords at depth 1 mean we're in a block body, not lambda params.
            // Lambda parameters cannot contain declarations.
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
                if depth == 1 =>
            {
                return true; // block
            }
            _ => {}
        }
        offset += 1;
    }
}

/// Returns `true` if the current `{` is a block (no `->` at depth 1 inside), `false` if lambda.
/// Assumes `p.current() == L_BRACE`.
pub(crate) fn plain_brace_is_block(p: &Parser) -> bool {
    scan_brace_for_arrow(p, 1)
}

/// Returns `true` if the annotations at the current `@` stand before a `{` that is a block.
pub(crate) fn annotated_brace_is_block(p: &Parser) -> bool {
    let offset = crate::parser::kotlin::statements::skip_annotations(p, 0);
    // After annotations, must be `{`
    if p.nth(offset) != SyntaxKind::L_BRACE {
        return false;
    }
    scan_brace_for_arrow(p, offset + 1)
}

pub(crate) fn parse_control_structure_body(p: &mut Parser) {
    if p.at(SyntaxKind::L_BRACE) {
        // `{ params -> body }` with `->` at depth 1 is a lambda expression, not a block.
        // Parsing as a block would fail on `->` producing ERROR nodes.
        if plain_brace_is_block(p) {
            crate::parser::kotlin::statements::parse_block(p);
        } else {
            parse_lambda(p);
        }
    } else if p.at(SyntaxKind::SEMICOLON) {
        // Empty body: `if (x) ;` or `while (x) ;`
        p.bump();
    } else if matches!(
        p.current(),
        SyntaxKind::KT_FOR_KW | SyntaxKind::KT_WHILE_KW | SyntaxKind::KT_DO_KW
    ) {
        crate::parser::kotlin::statements::parse_statement(p);
    } else if p.at(SyntaxKind::AT) && annotated_brace_is_block(p) {
        // `@Ann() { ... }` as an if/while/for body — the `{...}` is a block, not a lambda.
        // PSI: ANNOTATED_EXPRESSION(ANNOTATION_ENTRY, BLOCK)
        // Without this special case, `parse_expr` would parse `{...}` as KT_LAMBDA_EXPR.
        let m = p.start();
        while p.at(SyntaxKind::AT) {
            crate::parser::kotlin::declarations::parse_annotation(p);
        }
        crate::parser::kotlin::statements::parse_block(p);
        m.complete(p, SyntaxKind::KT_ANNOTATED_EXPR);
    } else {
        parse_expr(p);
    }
}
