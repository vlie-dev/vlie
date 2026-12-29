// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

use crate::parser::diagnostic::DiagnosticKind;

// === Public API ===

/// Parse the expression a position requires, reporting a missing one. A
/// position that may stay empty tests for the token that ends it first.
pub(crate) fn parse_expr(p: &mut Parser) {
    if !parse_operand_of_stray_operator(p, DiagnosticKind::JUnexpectedInExpression) {
        parse_operand(p, 0);
    }
}

/// Parse a variable initializer after `=` in a field, local variable, `for`
/// header, or `try`-with-resources declarator.
///
/// Parses `{...}` array initializers via [`parse_array_init_expr`], reports a
/// missing initializer as [`missing_expr`] does, without consuming the token
/// that ends it, and at the end of the file, and emits
/// [`DiagnosticKind::JUnexpectedInExpression`] when a non-delimiter token
/// cannot start an expression.
pub(crate) fn parse_variable_initializer(p: &mut Parser) {
    if p.at(SyntaxKind::L_BRACE) {
        parse_array_init_expr(p);
    } else if ends_expr(p.current()) || p.at_end() {
        let em = p.start();
        p.missing_operand_diagnostic(DiagnosticKind::JExpectedExpr);
        em.complete(p, SyntaxKind::ERROR);
    } else if expr_bp(p, 0).is_none()
        && !parse_operand_of_stray_operator(p, DiagnosticKind::JUnexpectedInExpression)
        && !p.at_end()
        && !ends_expr(p.current())
    {
        p.error_and_bump_diagnostic(DiagnosticKind::JUnexpectedInExpression);
    }
}

/// At an infix or assignment operator where an expression should start, as
/// `>> 5` or `= 5`, report `kind` at the operator and read the operation with
/// its left operand missing, an empty `ERROR` node, the way javac's parser
/// reads it: a right operand is attributed as written, and a missing one is a
/// second fault, at its own token. Returns `false`, consuming nothing, at any
/// other token.
pub(crate) fn parse_operand_of_stray_operator(p: &mut Parser, kind: DiagnosticKind) -> bool {
    if !(is_infix_op(p.current()) || is_assignment_op(p.current())) || is_expr_start(p.current()) {
        return false;
    }
    let start = p.current_pos();
    let missing = p.start();
    p.error_diagnostic(kind);
    let missing = missing.complete(p, SyntaxKind::ERROR);
    parse_operators_after(p, missing, start, 0);
    true
}

/// Return whether the current token starts `@A Type::method`.
///
/// Type-use annotations are legal before method-reference receiver types, but
/// ordinary annotations are not standalone expressions.
pub(crate) fn starts_annotated_method_ref(p: &mut Parser) -> bool {
    if !p.at(SyntaxKind::AT) {
        return false;
    }
    p.peek_annotated_method_ref(|p| types::parse_type(p).is_some() && p.at(SyntaxKind::COLON_COLON))
}

/// Parse an expression with minimum binding power.
/// Returns the completed marker if an expression was parsed.
pub(crate) fn expr_bp(p: &mut Parser, min_bp: u8) -> Option<CompletedMarker> {
    // One level of the thread's recursion budget per nested expression
    // (REQ-9889); a left-associative chain stays in the loop below and costs
    // one level, whatever its length.
    let Some(_depth) = vlie_common::depth::enter() else {
        p.depth_exceeded(DiagnosticKind::JInternalLimit);
        return None;
    };
    let start = p.current_pos();
    let lhs = parse_prefix(p)?;
    Some(parse_operators_after(p, lhs, start, min_bp))
}

/// Parse the operators of binding power `min_bp` or more after the operand
/// `lhs`, which starts at the token position `start`.
fn parse_operators_after(
    p: &mut Parser,
    mut lhs: CompletedMarker,
    start: usize,
    min_bp: u8,
) -> CompletedMarker {
    loop {
        lhs = match parse_postfix_or_infix(p, lhs, min_bp) {
            PostfixResult::Continue(cm) => cm,
            PostfixResult::Done(cm) => {
                // Completing an expression that consumed tokens is progress,
                // even while unwinding many frames at the same delimiter.
                if p.current_pos() > start {
                    p.refuel();
                }
                return cm;
            }
        };
    }
}

/// Whether the `.` just read follows a name, `a` or `a.b.c`: the only
/// expression a `this` after it can be qualified by (JLS 15.8.4). The
/// tokens are read back one `a .` pair at a time, so a long chain costs no
/// recursion.
fn after_name(p: &Parser) -> bool {
    let mut back = 2;
    while p.nth_back(back) == SyntaxKind::IDENT {
        if p.nth_back(back + 1) != SyntaxKind::DOT {
            return true;
        }
        back += 2;
    }
    false
}

pub(crate) enum PostfixResult {
    Continue(CompletedMarker),
    Done(CompletedMarker),
}

pub(crate) fn parse_postfix_or_infix(
    p: &mut Parser,
    lhs: CompletedMarker,
    min_bp: u8,
) -> PostfixResult {
    // Postfix: ++, --
    if matches!(p.current(), SyntaxKind::PLUS_PLUS | SyntaxKind::MINUS_MINUS) {
        let (l_bp, _) = (29u8, 0u8);
        if l_bp < min_bp {
            return PostfixResult::Done(lhs);
        }
        let m = lhs.precede(p);
        p.bump();
        return PostfixResult::Continue(m.complete(p, SyntaxKind::POSTFIX_EXPR));
    }

    // Primary: method call (args), field access (.), array access ([]), method ref (::)
    match p.current() {
        SyntaxKind::DOT if 31 >= min_bp => {
            let m = lhs.precede(p);
            p.bump(); // .
            // Could be `class` literal: `int.class`, `Foo.class`
            if p.at(SyntaxKind::CLASS_KW) {
                p.bump();
                return PostfixResult::Continue(m.complete(p, SyntaxKind::CLASS_LITERAL_EXPR));
            }
            // Could be `this` or `super` qualified: `Outer.this`, `Outer.super`.
            // Only a name qualifies `this` (JLS 15.8.4); after any other
            // expression `this` is read below as the selected name.
            if p.at(SyntaxKind::THIS_KW) && after_name(p) {
                p.bump();
                return PostfixResult::Continue(m.complete(p, SyntaxKind::THIS_EXPR));
            }
            if p.at(SyntaxKind::SUPER_KW) {
                p.bump();
                return PostfixResult::Continue(m.complete(p, SyntaxKind::SUPER_EXPR));
            }
            // Could be `new` qualified: `outer.new Inner()`
            if p.at(SyntaxKind::NEW_KW) {
                parse_new_after_dot(p);
                return PostfixResult::Continue(m.complete(p, SyntaxKind::NEW_EXPR));
            }
            // Type args before method name: obj.<T>method(...) or obj.<T>super(...)
            let mut had_type_args = false;
            if p.at(SyntaxKind::LT) && types::try_type_arguments(p) {
                types::parse_type_arg_list(p);
                had_type_args = true;
            }
            // After type args (or none), could be super/this call
            if p.at(SyntaxKind::SUPER_KW) {
                p.bump();
                if p.at(SyntaxKind::L_PAREN) {
                    parse_arg_list(p);
                    return PostfixResult::Continue(m.complete(p, SyntaxKind::CALL_EXPR));
                }
                return PostfixResult::Continue(m.complete(p, SyntaxKind::SUPER_EXPR));
            }
            if had_type_args && p.at(SyntaxKind::THIS_KW) {
                p.bump();
                if p.at(SyntaxKind::L_PAREN) {
                    parse_arg_list(p);
                    return PostfixResult::Continue(m.complete(p, SyntaxKind::CALL_EXPR));
                }
                return PostfixResult::Continue(m.complete(p, SyntaxKind::THIS_EXPR));
            }
            // Skip annotations in qualified names: `pkg.@Anno Class`
            while p.at(SyntaxKind::AT) {
                crate::parser::java::declarations::parse_annotation(p);
            }
            if p.at(SyntaxKind::THIS_KW) {
                // `getTimer().this`: javac reads `this` as the selected
                // member's name and reports it there, so the expression
                // before the `.` stays the receiver of a member access, as
                // an incomplete `getTimer().` on the line before `this.x`.
                p.error_beside_frontier(DiagnosticKind::JThisAsIdentifier);
                let name = p.start();
                p.bump();
                name.complete(p, SyntaxKind::NAME_REF);
            } else {
                crate::parser::java::declarations::parse_name_ref(
                    p,
                    DiagnosticKind::JExpectedIdent,
                );
            }
            // `receiver.name` is always a FieldAccessExpr (ungrammar:
            // `FieldAccessExpr = receiver:Expr '.' NameRef`).  When a `(` follows it
            // becomes the receiver of a CallExpr (`CallExpr = receiver:Expr ArgList`),
            // so nest the FieldAccessExpr inside the CallExpr instead of emitting a flat
            // `CALL_EXPR { receiver, '.', name, ArgList }`.  This keeps a qualified call's
            // callee structurally identical to the same qualified name read as a value.
            //
            // Exception: an explicit method type-argument list (`obj.<T>m(...)`) lives
            // between the dot and the name and belongs to the call, not a field access —
            // keep the flat form there so the TYPE_ARG_LIST is not nested under a FA node.
            if p.at(SyntaxKind::L_PAREN) {
                if had_type_args {
                    parse_arg_list(p);
                    return PostfixResult::Continue(m.complete(p, SyntaxKind::CALL_EXPR));
                }
                let fa = m.complete(p, SyntaxKind::FIELD_ACCESS_EXPR);
                let call = fa.precede(p);
                parse_arg_list(p);
                return PostfixResult::Continue(call.complete(p, SyntaxKind::CALL_EXPR));
            }
            return PostfixResult::Continue(m.complete(p, SyntaxKind::FIELD_ACCESS_EXPR));
        }
        SyntaxKind::L_BRACKET if 31 >= min_bp => {
            // An empty `[]` after a name makes the name an array type, as
            // javac's parser reads it: `String[]::new`, and `String[] + 3`,
            // where the syntax analysis reports the `.class` javac expected
            // after the type. Re-classify `lhs` as CLASS_TYPE, wrap in ARRAY_TYPE.
            if p.nth(1) == SyntaxKind::R_BRACKET
                && (matches!(p.nth(2), SyntaxKind::COLON_COLON | SyntaxKind::L_BRACKET)
                    || matches!(
                        lhs.kind(),
                        SyntaxKind::NAME_EXPR | SyntaxKind::FIELD_ACCESS_EXPR
                    ))
            {
                let lhs = lhs.change_kind(p, SyntaxKind::CLASS_TYPE);
                let array_m = lhs.precede(p);
                p.bump(); // [
                p.bump(); // ]
                let mut lhs = array_m.complete(p, SyntaxKind::ARRAY_TYPE);
                // Consume any additional `[]` dimensions
                while p.at(SyntaxKind::L_BRACKET) && p.nth(1) == SyntaxKind::R_BRACKET {
                    let outer = lhs.precede(p);
                    p.bump(); // [
                    p.bump(); // ]
                    lhs = outer.complete(p, SyntaxKind::ARRAY_TYPE);
                }
                // Anywhere but before `::` the type stands as a value, which
                // the expression keeps as a name expression around the type,
                // as it keeps `int[]` and an annotated type there.
                if !p.at(SyntaxKind::COLON_COLON) {
                    let m = lhs.precede(p);
                    lhs = m.complete(p, SyntaxKind::NAME_EXPR);
                }
                return PostfixResult::Continue(lhs);
            }
            let m = lhs.precede(p);
            p.bump(); // [
            parse_expr(p);
            p.expect_diagnostic(SyntaxKind::R_BRACKET, DiagnosticKind::JExpectedRBracket);
            return PostfixResult::Continue(m.complete(p, SyntaxKind::ARRAY_ACCESS_EXPR));
        }
        SyntaxKind::L_PAREN if 31 >= min_bp => {
            // Method call on a name expression
            let m = lhs.precede(p);
            parse_arg_list(p);
            return PostfixResult::Continue(m.complete(p, SyntaxKind::CALL_EXPR));
        }
        SyntaxKind::COLON_COLON if 31 >= min_bp => {
            let m = lhs.precede(p);
            p.bump(); // ::
            // Optional type args
            if p.at(SyntaxKind::LT) && types::try_type_arguments(p) {
                types::parse_type_arg_list(p);
            }
            // `new` or identifier
            if p.at(SyntaxKind::NEW_KW) {
                p.bump();
            } else if p.at(SyntaxKind::IDENT) {
                crate::parser::java::declarations::parse_name_ref(
                    p,
                    DiagnosticKind::JExpectedIdent,
                );
            } else {
                // The name is missing. javac leaves the token to what
                // follows the reference, such as an operator applied to it.
                let missing_name = p.start();
                p.error_diagnostic(DiagnosticKind::JUnexpectedAfterMethodRef);
                missing_name.complete(p, SyntaxKind::ERROR);
            }
            return PostfixResult::Continue(m.complete(p, SyntaxKind::METHOD_REF_EXPR));
        }
        _ => {}
    }

    // Infix operators
    let Some((l_bp, r_bp)) = infix_binding_power(p.current()) else {
        return PostfixResult::Done(lhs);
    };
    if l_bp < min_bp {
        return PostfixResult::Done(lhs);
    }

    // Special: ternary
    if p.at(SyntaxKind::QUESTION) {
        let m = lhs.precede(p);
        p.bump(); // ?
        // javac reads an annotation here as the start of a type and reports
        // the expression it expected at the token after it.
        if p.at(SyntaxKind::AT) && !starts_annotated_method_ref(p) {
            let start = p.current_token_start();
            let em = p.start();
            crate::parser::java::declarations::parse_annotation(p);
            p.error_before_current(DiagnosticKind::JUnexpectedInTernaryExpression, start);
            em.complete(p, SyntaxKind::ERROR);
        } else {
            require_expr_or_skip(p, DiagnosticKind::JUnexpectedInTernaryExpression);
        }
        p.expect_diagnostic(SyntaxKind::COLON, DiagnosticKind::JExpectedColon);
        if p.at(SyntaxKind::AT) && !starts_annotated_method_ref(p) {
            let start = p.current_token_start();
            let em = p.start();
            crate::parser::java::declarations::parse_annotation(p);
            p.error_before_current(DiagnosticKind::JUnexpectedInTernaryExpression, start);
            em.complete(p, SyntaxKind::ERROR);
        } else {
            require_expr(p, r_bp, DiagnosticKind::JUnexpectedInTernaryExpression);
        }
        return PostfixResult::Continue(m.complete(p, SyntaxKind::TERNARY_EXPR));
    }

    // Special: instanceof (right side is type/pattern, not expression)
    if p.at(SyntaxKind::INSTANCEOF_KW) {
        let m = lhs.precede(p);
        p.bump(); // instanceof
        crate::parser::java::patterns::parse_pattern(p);
        return PostfixResult::Continue(m.complete(p, SyntaxKind::INSTANCEOF_EXPR));
    }

    // Assignment operators
    if is_assignment_op(p.current()) {
        let m = lhs.precede(p);
        p.bump();
        parse_operand(p, r_bp);
        return PostfixResult::Continue(m.complete(p, SyntaxKind::ASSIGN_EXPR));
    }

    // Generic binary expression
    let m = lhs.precede(p);
    p.bump(); // operator
    parse_operand(p, r_bp);
    PostfixResult::Continue(m.complete(p, SyntaxKind::BINARY_EXPR))
}

/// Parse the operand an operator requires after it.
pub(crate) fn parse_operand(p: &mut Parser, min_bp: u8) {
    require_expr(p, min_bp, DiagnosticKind::JUnexpectedInExpression);
}

/// Parse a required expression of at least `min_bp`, or report it missing
/// where it stands, consuming nothing.
pub(crate) fn require_expr(p: &mut Parser, min_bp: u8, unexpected: DiagnosticKind) {
    if expr_bp(p, min_bp).is_none() {
        missing_expr(p, unexpected);
    }
}

/// [`require_expr`], but consume a token that neither starts nor ends an
/// expression, so the construct reads on past it.
pub(crate) fn require_expr_or_skip(p: &mut Parser, unexpected: DiagnosticKind) {
    if expr_bp(p, 0).is_none() {
        if ends_expr(p.current()) || p.at_end() {
            missing_expr(p, unexpected);
        } else {
            // The token is what stands in the expression's place.
            let missing = p.start();
            p.error_diagnostic(unexpected);
            p.bump_any();
            missing.complete(p, SyntaxKind::ERROR);
        }
    }
}

/// Report a required expression that the current token doesn't start, as
/// javac's `term3` does, and leave an empty `ERROR` node in its place: J01008
/// at a token that ends an expression, `unexpected` at any other. At the end
/// of the file it is J01053, and it stands at the end itself, past any line
/// break, where a missing token stands at the end of the token before it.
pub(crate) fn missing_expr(p: &mut Parser, unexpected: DiagnosticKind) {
    let em = p.start();
    p.error_diagnostic(if p.at_end() {
        DiagnosticKind::JPrematureEOF
    } else if ends_expr(p.current()) {
        DiagnosticKind::JExpectedExpr
    } else {
        unexpected
    });
    em.complete(p, SyntaxKind::ERROR);
}

/// Whether `kind` closes or separates the construct around an expression.
pub(crate) fn ends_expr(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::SEMICOLON
            | SyntaxKind::COMMA
            | SyntaxKind::R_PAREN
            | SyntaxKind::R_BRACE
            | SyntaxKind::R_BRACKET
            | SyntaxKind::COLON
            | SyntaxKind::ARROW
    )
}

pub(crate) fn is_assignment_op(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::EQ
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

pub(crate) fn is_infix_op(kind: SyntaxKind) -> bool {
    infix_binding_power(kind).is_some()
}
