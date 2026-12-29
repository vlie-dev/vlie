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
