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
            // Array type operand (`String[].class`, `a.b.C[]::new`,
            // `Map.Entry[][]::new`): parse as an array type so `[]` are array
            // dimensions and qualified segments stay canonical `CLASS_TYPE`
            // nodes rather than `FIELD_ACCESS_EXPR` nodes.
            // (Scalar `Foo.class` keeps the NAME_EXPR path — it already round-trips.)
            if name_starts_array_type_operand(p) {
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

/// Advance `i` past zero or more type annotations (`@Name`, `@a.b.Name(...)`)
/// before an array dimension `[]`.
fn skip_type_annotations(p: &Parser, mut i: usize) -> usize {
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

/// Return whether an `IDENT` at the cursor begins an *array* type operand:
/// an optionally-qualified name (`Foo`, `Foo.Bar`) followed by one or more
/// `[@Anno] []` dimensions and then `. class` (`String[].class`,
/// `Map.Entry[][].class`, `Foo @A [].class`) or `::` (`a.b.Outer.Enum[]::new`,
/// `String[]::clone`, JLS 15.13).
///
/// At least one `[]` is required: scalar `Foo.class` stays on the NAME_EXPR path
/// (it already cross-validates), and a real array *access* `a[i]` never matches
/// because its brackets enclose an index rather than being an empty `[]` pair.
fn name_starts_array_type_operand(p: &Parser) -> bool {
    let mut i = 1; // skip the leading IDENT
    // Qualified segments: `.Ident`
    while p.nth(i) == SyntaxKind::DOT && p.nth(i + 1) == SyntaxKind::IDENT {
        i += 2;
    }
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
