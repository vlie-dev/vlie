// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

use crate::parser::diagnostic::DiagnosticKind;

// === Prefix / Primary Parsing ===

/// Parse a prefix expression or primary.
pub(crate) fn parse_prefix(p: &mut Parser) -> Option<CompletedMarker> {
    match p.current() {
        // Prefix unary operators
        SyntaxKind::PLUS
        | SyntaxKind::MINUS
        | SyntaxKind::TILDE
        | SyntaxKind::BANG
        | SyntaxKind::PLUS_PLUS
        | SyntaxKind::MINUS_MINUS => {
            let m = p.start();
            p.bump();
            parse_operand(p, PREFIX_BP);
            Some(m.complete(p, SyntaxKind::UNARY_EXPR))
        }
        // Parenthesized / cast / lambda
        SyntaxKind::L_PAREN => Some(parse_paren_or_cast_or_lambda(p)),
        // new expression
        SyntaxKind::NEW_KW => Some(parse_new_expr(p)),
        // Explicit type arguments: `<T>super(...)`, `<T>this(...)`, `<T>method(...)`
        SyntaxKind::LT if types::try_type_arguments(p) => {
            let m = p.start();
            types::parse_type_arg_list(p);
            if p.at(SyntaxKind::SUPER_KW) || p.at(SyntaxKind::THIS_KW) {
                p.bump();
                parse_arg_list(p);
                Some(m.complete(p, SyntaxKind::CALL_EXPR))
            } else {
                p.expect_diagnostic(SyntaxKind::IDENT, DiagnosticKind::JExpectedIdent);
                parse_arg_list(p);
                Some(m.complete(p, SyntaxKind::CALL_EXPR))
            }
        }
        // switch expression
        SyntaxKind::SWITCH_KW => Some(parse_switch_expr(p)),
        // Literals
        SyntaxKind::INT_LITERAL
        | SyntaxKind::LONG_LITERAL
        | SyntaxKind::FLOAT_LITERAL
        | SyntaxKind::DOUBLE_LITERAL
        | SyntaxKind::CHAR_LITERAL
        | SyntaxKind::STRING_LITERAL
        | SyntaxKind::TEXT_BLOCK
        | SyntaxKind::BOOL_LITERAL
        | SyntaxKind::NULL_LITERAL => {
            let m = p.start();
            p.bump();
            Some(m.complete(p, SyntaxKind::LITERAL_EXPR))
        }
        // this
        SyntaxKind::THIS_KW => {
            let m = p.start();
            p.bump();
            Some(m.complete(p, SyntaxKind::THIS_EXPR))
        }
        // super
        SyntaxKind::SUPER_KW => {
            let m = p.start();
            p.bump();
            Some(m.complete(p, SyntaxKind::SUPER_EXPR))
        }
        // Identifier (name expression)
        SyntaxKind::IDENT => {
            let suffix = after_qualified_name(p);
            if p.nth(suffix) == SyntaxKind::LT && types::parameterized_type_operand_at(p, suffix) {
                Some(parse_parameterized_type_operand(p))
            } else if starts_array_type_operand(p, suffix) {
                types::parse_type(p)
            } else if p.nth(1) == SyntaxKind::ARROW && !p.no_inferred_lambda() {
                let m = p.start();
                // Lambda params: the single identifier is a binding → NAME
                // (matches the parenthesized/`parse_lambda` single-param path).
                let params = p.start();
                let param = p.start();
                crate::parser::java::declarations::parse_name(p, DiagnosticKind::JExpectedIdent);
                param.complete(p, SyntaxKind::PARAM);
                params.complete(p, SyntaxKind::PARAM_LIST);
                p.bump(); // ->
                parse_lambda_body(p);
                Some(m.complete(p, SyntaxKind::LAMBDA_EXPR))
            } else {
                let m = p.start();
                crate::parser::java::declarations::parse_name_ref(
                    p,
                    DiagnosticKind::JExpectedIdent,
                );
                Some(m.complete(p, SyntaxKind::NAME_EXPR))
            }
        }
        _ => {
            // A primitive (or `void`) keyword only legitimately starts an expression as
            // the operand of a class literal, `int.class`, `boolean[].class`,
            // `void.class`, or of an array constructor reference, `int[]::new`.
            // In that case emit a real PRIMITIVE_TYPE / ARRAY_TYPE (via `parse_type`) so
            // the operand honours `ClassLiteralExpr = type:Type '.' 'class'` instead of a
            // NAME_EXPR whose "name" is a primitive keyword — which left
            // `ClassLiteralExpr::type()` and HIR's `is_java_type` lookup unable to see it.
            if is_primitive_type_kw(p.current()) || p.at(SyntaxKind::VOID_KW) {
                // A scalar primitive before `::` is parsed as a type too.
                // Attribution can reject it without creating a syntax error.
                if primitive_starts_type_operand(p) || p.nth(1) == SyntaxKind::COLON_COLON {
                    types::parse_type(p)
                } else {
                    // Malformed: a primitive keyword in value position that is neither a
                    // class literal nor a method-reference receiver (e.g. `Object c = int;`
                    // or `Object c = int[];`). Wrap the misplaced tokens in `ERROR` inside
                    // `NAME_EXPR` so CST analysis still reports `JDotClassExpected` while
                    // HIR binds `Expr::Missing` to a real `SyntaxKind::ERROR` node
                    // (REQ-2606).
                    let m = p.start();
                    let err = p.start();
                    p.bump(); // primitive keyword
                    while p.at(SyntaxKind::L_BRACKET) && p.nth(1) == SyntaxKind::R_BRACKET {
                        p.bump();
                        p.bump();
                    }
                    err.complete(p, SyntaxKind::ERROR);
                    Some(m.complete(p, SyntaxKind::NAME_EXPR))
                }
            } else if p.at(SyntaxKind::AT) && !annotates_a_type(p) {
                Some(parse_annotated_operand(p))
            } else if p.at(SyntaxKind::AT) {
                // Annotated type in expression context: `@Anno Type::method` or `@Anno Type.class`
                let m = p.start();
                types::parse_type(p);
                Some(m.complete(p, SyntaxKind::NAME_EXPR))
            } else {
                // Not an expression start
                None
            }
        }
    }
}

/// Whether a type's first token follows the annotations at the cursor.
fn annotates_a_type(p: &Parser) -> bool {
    let first = p.nth(skip_type_annotations(p, 0));
    first == SyntaxKind::IDENT || first == SyntaxKind::VOID_KW || is_primitive_type_kw(first)
}

/// Parses annotations before an expression that is no type, where only a
/// type may follow them. javac reads the expression, reports the error it
/// finds there, or one at the first annotation when it finds none, and moves
/// its mark back to that annotation either way.
fn parse_annotated_operand(p: &mut Parser) -> CompletedMarker {
    let m = p.start();
    let start = p.current_token_start();
    let annotations = p.start();
    while p.at(SyntaxKind::AT) {
        crate::parser::java::declarations::parse_annotation(p);
    }
    let end = p.previous_token_text_end();
    annotations.complete(p, SyntaxKind::ERROR);
    if parse_prefix(p).is_some() {
        p.error_over(DiagnosticKind::JExpectedExpr, start, end);
    } else {
        p.error_diagnostic(DiagnosticKind::JExpectedExpr);
    }
    p.move_error_mark_back(start, p.previous_token_text_end());
    m.complete(p, SyntaxKind::NAME_EXPR)
}

/// Advance `i` past zero or more type annotations (`@Name`, `@a.b.Name(...)`)
/// before an array dimension `[]`.
pub(crate) fn skip_type_annotations(p: &Parser, mut i: usize) -> usize {
    while p.nth(i) == SyntaxKind::AT && p.nth(i + 1) == SyntaxKind::IDENT {
        i += 2;
        while p.nth(i) == SyntaxKind::DOT && p.nth(i + 1) == SyntaxKind::IDENT {
            i += 2;
        }
        if p.nth(i) == SyntaxKind::L_PAREN {
            let mut depth = 0usize;
            loop {
                match p.nth(i) {
                    SyntaxKind::EOF => return i,
                    SyntaxKind::L_PAREN => depth += 1,
                    SyntaxKind::R_PAREN => {
                        depth -= 1;
                        if depth == 0 {
                            i += 1;
                            break;
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
        }
    }
    i
}

/// Return whether a primitive/`void` keyword at the cursor begins a type
/// operand: a class literal's, an optional run of `[@Anno] []` array dimensions
/// followed by `. class` (`int.class`, `int[].class`, `int @A [].class`,
/// `void.class`), or an array constructor reference's, at least one `[]`
/// followed by `::` (`double[][]::new`, JLS 15.13). Any other context is
/// malformed and must not be parsed as a type.
pub(crate) fn primitive_starts_type_operand(p: &Parser) -> bool {
    let mut i = 1; // skip the primitive keyword itself
    let mut dims = 0usize;
    loop {
        let after_annos = skip_type_annotations(p, i);
        if p.nth(after_annos) == SyntaxKind::L_BRACKET
            && p.nth(after_annos + 1) == SyntaxKind::R_BRACKET
        {
            i = after_annos + 2;
            dims += 1;
        } else {
            break;
        }
    }
    (p.nth(i) == SyntaxKind::DOT && p.nth(i + 1) == SyntaxKind::CLASS_KW)
        || (dims > 0 && p.nth(i) == SyntaxKind::COLON_COLON)
}

/// Offset of the first token after an optionally qualified name.
fn after_qualified_name(p: &Parser) -> usize {
    let mut offset = 1;
    while p.nth(offset) == SyntaxKind::DOT && p.nth(offset + 1) == SyntaxKind::IDENT {
        offset += 2;
    }
    offset
}

/// Whether a name ends in array dimensions and then a class literal or
/// method reference delimiter. Empty brackets distinguish a type from indexing.
fn starts_array_type_operand(p: &Parser, mut i: usize) -> bool {
    // Require at least one `[@Anno] []` dimension.
    let mut dims = 0usize;
    loop {
        let after_annos = skip_type_annotations(p, i);
        if p.nth(after_annos) == SyntaxKind::L_BRACKET
            && p.nth(after_annos + 1) == SyntaxKind::R_BRACKET
        {
            i = after_annos + 2;
            dims += 1;
        } else {
            break;
        }
    }
    if dims == 0 {
        return false;
    }
    (p.nth(i) == SyntaxKind::DOT && p.nth(i + 1) == SyntaxKind::CLASS_KW)
        || p.nth(i) == SyntaxKind::COLON_COLON
}

/// Parse the receiver of a parameterized method reference or recover a
/// parameterized type that javac reads as a receiver with a missing suffix.
fn parse_parameterized_type_operand(p: &mut Parser) -> CompletedMarker {
    // JLS 15.13 permits a class type or array type here. A qualifier named
    // `var` also uses that grammar in a release where the name is allowed.
    let class = types::parse_class_type(p);
    let mut qualifier = types::parse_dims_after(p, class);
    if !p.at(SyntaxKind::COLON_COLON) {
        let error = qualifier.precede(p);
        if p.eat(SyntaxKind::L_BRACKET) {
            // A nonempty dimension on the type makes javac expect `]` here.
            p.missing_token_diagnostic(DiagnosticKind::JExpectedRBracket);
            // javac reads no expression here; one that follows is consumed.
            expr_bp(p, 0);
            p.eat(SyntaxKind::R_BRACKET);
        } else {
            p.error_diagnostic(DiagnosticKind::JUnexpectedInExpression);
        }
        qualifier = error.complete(p, SyntaxKind::ERROR);
    }
    let receiver = qualifier.precede(p);
    receiver.complete(p, SyntaxKind::NAME_EXPR)
}
