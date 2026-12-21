// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Label ===

/// Parse a label reference: `@label`
pub(crate) fn parse_label_ref(p: &mut Parser) {
    let m = p.start();
    p.bump(); // @
    // The label reports its own missing name; the enclosing construct's
    // code comes back once the label ends.
    let saved = p.context_error_code.take();
    if p.at(SyntaxKind::IDENT) {
        crate::parser::kotlin::declarations::kt_parse_name_ref(p); // label name
    } else if p.current() != SyntaxKind::EOF {
        p.error_diagnostic(DiagnosticKind::KExpectedLabelName);
    }
    p.context_error_code = saved;
    m.complete(p, SyntaxKind::KT_LABEL);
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
            parse_when_entry_body_annotation(p);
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

/// Parse a single annotation in when-entry body context (handles use-site targets).
fn parse_when_entry_body_annotation(p: &mut Parser) {
    let ann = p.start();
    p.bump(); // @
    if p.at(SyntaxKind::IDENT) && p.nth(1) == SyntaxKind::COLON {
        p.bump(); // use-site target
        p.bump(); // :
    }
    if p.at(SyntaxKind::IDENT) {
        p.bump();
        while p.at(SyntaxKind::DOT) && p.nth(1) == SyntaxKind::IDENT {
            p.bump();
            p.bump();
        }
    }
    if p.at(SyntaxKind::L_PAREN) {
        crate::parser::kotlin::expressions::parse_value_arg_list_raw(p);
    }
    ann.complete(p, SyntaxKind::KT_ANNOTATION);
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

pub(crate) fn annotated_brace_is_block(p: &Parser) -> bool {
    let mut offset = 0;
    // Scan past annotation tokens: @[target:]IDENT[(...)], @IDENT.IDENT[(...)]
    loop {
        if p.nth(offset) != SyntaxKind::AT {
            break;
        }
        offset += 1;
        // Skip optional use-site target: `@field:`, `@get:`, `@all:`, etc.
        if p.nth(offset) == SyntaxKind::IDENT && p.nth(offset + 1) == SyntaxKind::COLON {
            offset += 2; // skip target IDENT and ':'
        }
        // Skip annotation name (possibly qualified)
        if p.nth(offset) == SyntaxKind::IDENT {
            offset += 1;
            while p.nth(offset) == SyntaxKind::DOT && p.nth(offset + 1) == SyntaxKind::IDENT {
                offset += 2;
            }
        }
        // Skip optional arg list (balanced parens)
        if p.nth(offset) == SyntaxKind::L_PAREN {
            let mut depth = 1usize;
            offset += 1;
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
            let ann = p.start();
            p.bump(); // @
            // Optional use-site target: `@field:Ann`, `@all:Ann`, etc.
            if p.at(SyntaxKind::IDENT) && p.nth(1) == SyntaxKind::COLON {
                p.bump(); // target
                p.bump(); // :
            }
            if p.at(SyntaxKind::IDENT) {
                p.bump();
                while p.at(SyntaxKind::DOT) && p.nth(1) == SyntaxKind::IDENT {
                    p.bump();
                    p.bump();
                }
            }
            if p.at(SyntaxKind::L_PAREN) {
                parse_value_arg_list(p);
            }
            ann.complete(p, SyntaxKind::KT_ANNOTATION);
        }
        crate::parser::kotlin::statements::parse_block(p);
        m.complete(p, SyntaxKind::KT_ANNOTATED_EXPR);
    } else {
        parse_expr(p);
    }
}
