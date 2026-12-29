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
