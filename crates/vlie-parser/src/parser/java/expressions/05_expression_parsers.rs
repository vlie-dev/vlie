// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

use crate::parser::diagnostic::DiagnosticKind;

// === Expression Parsers ===

pub(crate) fn parse_paren_expr(p: &mut Parser) -> CompletedMarker {
    let m = p.start();
    p.expect_diagnostic(SyntaxKind::L_PAREN, DiagnosticKind::JExpectedLParen);
    // @Annotation is not valid in expression position — J01059
    let mut recovered_inner = false;
    if p.at(SyntaxKind::AT)
        && p.nth(1) == SyntaxKind::IDENT
        && !super::starts_annotated_method_ref(p)
    {
        // javac reports the expression it expected at the token after the
        // annotation.
        let start = p.current_token_start();
        let em = p.start();
        crate::parser::java::declarations::parse_annotation(p);
        p.error_before_current(DiagnosticKind::JUnexpectedInPrimaryExpression, start);
        em.complete(p, SyntaxKind::ERROR);
        recovered_inner = true;
    }
    if recovered_inner {
        // The annotation was the fault; an expression after it is read.
        expr_bp(p, 0);
    } else {
        require_expr(p, 0, DiagnosticKind::JUnexpectedInPrimaryExpression);
    }
    p.expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
    m.complete(p, SyntaxKind::PAREN_EXPR)
}

pub(crate) fn parse_cast(p: &mut Parser) -> CompletedMarker {
    let m = p.start();
    p.expect_diagnostic(SyntaxKind::L_PAREN, DiagnosticKind::JExpectedLParen);
    // Syntax analysis handles void-in-cast (EJ2xxx). javac reads a cast
    // before it looks for the type, so `(@A)` lacks one.
    if types::parse_type(p).is_none() {
        p.error_diagnostic(DiagnosticKind::JExpectedType);
    }
    // J01057: annotation after cast type is unexpected
    if p.at(SyntaxKind::AT) && p.nth(1) == SyntaxKind::IDENT {
        let em = p.start();
        p.error_diagnostic(DiagnosticKind::JUnexpectedInCastExpression);
        crate::parser::java::declarations::parse_annotation(p);
        em.complete(p, SyntaxKind::ERROR);
    }
    // Intersection cast: (Foo & Bar) expr — J01063 for unexpected tokens after &
    let mut not_a_type = None;
    while p.eat(SyntaxKind::AMP) {
        if p.at(SyntaxKind::AT) && !annotates_type(p) {
            // javac reads the annotation and reports the type it expected
            // after it at the token that follows.
            let start = p.current_token_start();
            let em = p.start();
            crate::parser::java::declarations::parse_annotation(p);
            p.error_before_current(DiagnosticKind::JUnexpectedInIntersectionType, start);
            em.complete(p, SyntaxKind::ERROR);
        } else if types::parse_type(p).is_none()
            && !p.at(SyntaxKind::R_PAREN)
            && !p.at(SyntaxKind::AMP)
            && !p.at_end()
        {
            let range = (p.current_token_start(), p.current_token_end());
            not_a_type.get_or_insert(range);
            let em = p.start();
            p.bump_any();
            em.complete(p, SyntaxKind::ERROR);
        }
    }
    p.expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
    // An operand that isn't a type makes javac read the parentheses as an
    // expression, so it reports the `;` it expected after their `)`.
    if let Some((start, end)) = not_a_type {
        let at = p.previous_token_text_end();
        p.error_over_found_at(
            DiagnosticKind::JUnexpectedInIntersectionType,
            start,
            end,
            at,
        );
    }
    parse_operand(p, PREFIX_BP);
    m.complete(p, SyntaxKind::CAST_EXPR)
}

pub(crate) fn parse_lambda(p: &mut Parser) -> CompletedMarker {
    let m = p.start();
    // Parameters: either `(params)` or single ident (already handled at call site)
    if p.at(SyntaxKind::L_PAREN) {
        if !parse_lambda_params(p) {
            // javac reads what broke the parameters as the lambda's body.
            parse_lambda_body(p);
            return m.complete(p, SyntaxKind::LAMBDA_EXPR);
        }
    } else {
        // Single parameter without parens: `x -> x + 1`
        let params = p.start();
        let param = p.start();
        crate::parser::java::declarations::parse_name(p, DiagnosticKind::JExpectedIdent);
        param.complete(p, SyntaxKind::PARAM);
        params.complete(p, SyntaxKind::PARAM_LIST);
    }
    p.expect_diagnostic(SyntaxKind::ARROW, DiagnosticKind::JExpectedArrow);
    parse_lambda_body(p);
    m.complete(p, SyntaxKind::LAMBDA_EXPR)
}

/// Parse the body of a lambda: either a block `{ ... }` or an expression.
pub(crate) fn parse_lambda_body(p: &mut Parser) {
    p.below_guard_level(|p| {
        if p.at(SyntaxKind::L_BRACE) {
            parse_block_expr(p);
        } else {
            parse_expr(p);
        }
    });
}

/// Parse a lambda's parenthesized parameters. Returns `false` at a token that
/// starts no parameter, which ends them there.
fn parse_lambda_params(p: &mut Parser) -> bool {
    let m = p.start();
    p.expect_diagnostic(SyntaxKind::L_PAREN, DiagnosticKind::JExpectedLParen);
    // A first element that can begin no parameter never reaches here: javac
    // reads those parentheses as an expression (`analyze_parens`).
    if !p.at(SyntaxKind::R_PAREN) {
        parse_lambda_param(p);
        while p.eat(SyntaxKind::COMMA) {
            if at_lone_non_parameter(p) {
                // javac reports the parameter it expected after the `,`, and
                // counts it as one with its name missing.
                let param = p.start();
                p.error_after_previous(DiagnosticKind::JExpectedLambdaParam);
                param.complete(p, SyntaxKind::PARAM);
                m.complete(p, SyntaxKind::PARAM_LIST);
                return false;
            } else {
                parse_lambda_param(p);
            }
        }
    }
    p.expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
    m.complete(p, SyntaxKind::PARAM_LIST);
    true
}

/// Whether the current token, a lambda parameter list's element, can start
/// no parameter and stands alone before a `,` or the `)`.
fn at_lone_non_parameter(p: &Parser) -> bool {
    let starts_param = p.at(SyntaxKind::IDENT)
        || p.at(SyntaxKind::AT)
        || p.at(SyntaxKind::FINAL_KW)
        || is_primitive_type_kw(p.current())
        || crate::parser::java::declarations::keyword_as_name(p.current()).is_some();
    !starts_param && matches!(p.nth(1), SyntaxKind::COMMA | SyntaxKind::R_PAREN)
}

pub(crate) fn parse_lambda_param(p: &mut Parser) {
    let m = p.start();
    let before = p.current_pos();
    // Optional modifiers: annotations and `final` (JLS 15.27.1), wrapped in
    // MODIFIER_LIST like `parse_param` so `Param::modifier_list` and modifier
    // checks see them.
    if p.at(SyntaxKind::AT) || p.at(SyntaxKind::FINAL_KW) {
        let mods = p.start();
        while p.at(SyntaxKind::AT) || p.at(SyntaxKind::FINAL_KW) {
            if p.at(SyntaxKind::AT) {
                crate::parser::java::declarations::parse_annotation(p);
            } else {
                p.bump(); // final
            }
        }
        mods.complete(p, SyntaxKind::MODIFIER_LIST);
    }
    // Could be typed `(int x, String y)`, `(var x)`, or untyped `(x, y)`
    // Heuristic: detect typed parameter vs bare identifier
    if is_primitive_type_kw(p.current())
        || (p.at(SyntaxKind::IDENT)
            && matches!(
                p.nth(1),
                SyntaxKind::IDENT    // `String s`
                | SyntaxKind::LT     // `List<X> s`
                | SyntaxKind::DOT    // `Map.Entry e`
                | SyntaxKind::L_BRACKET // `int[] a`
                | SyntaxKind::ELLIPSIS // `String... rest`
            ))
    {
        types::parse_type(p);
        // JLS 15.27.1: the last formal parameter may be variable arity.
        p.eat(SyntaxKind::ELLIPSIS);
    }
    crate::parser::java::declarations::parse_name(p, DiagnosticKind::JExpectedLambdaParam);
    // C-style array brackets on parameter name, wrapped in DIMENSIONS like every
    // other param/declarator site (`Param = ... Name Dimensions?`).
    crate::parser::java::declarations::parse_extra_dims_public(p);
    m.complete_unless_empty(p, before, SyntaxKind::PARAM);
}

/// Parse `new Type(args)` or `new Type[dim]` or `new Type<>(...){...}`
pub(crate) fn parse_new_expr(p: &mut Parser) -> CompletedMarker {
    let m = p.start();
    p.bump(); // new

    // Optional type args (for diamond or explicit): new <T>Foo(...)
    if p.at(SyntaxKind::LT) && types::try_type_arguments(p) {
        types::parse_type_arg_list(p);
    }

    // Use parse_base_type (not parse_type) — parse_type would greedily wrap `int[]` or `Foo[]`
    // in ARRAY_TYPE, but parse_array_dimensions must handle the brackets to produce a flat structure.
    if is_primitive_type_kw(p.current()) {
        types::parse_base_type(p);
        parse_array_dimensions(p);
        if p.at(SyntaxKind::L_BRACE) {
            parse_array_init(p);
        }
        return m.complete(p, SyntaxKind::NEW_ARRAY_EXPR);
    }

    types::parse_base_type(p);

    if p.at(SyntaxKind::L_BRACKET) || (p.at(SyntaxKind::AT) && looks_like_array_annotation(p)) {
        // Array creation: new Foo[10] or new Foo[]{...} or new Foo @A [10]
        parse_array_dimensions(p);
        if p.at(SyntaxKind::L_BRACE) {
            parse_array_init(p);
        }
        return m.complete(p, SyntaxKind::NEW_ARRAY_EXPR);
    }

    // Class instance creation: new Foo(args) or new Foo(args){body}
    if p.at(SyntaxKind::L_PAREN) {
        parse_arg_list(p);
    }
    // Optional anonymous class body
    if p.at(SyntaxKind::L_BRACE) {
        crate::parser::java::declarations::parse_class_body(p);
    }
    m.complete(p, SyntaxKind::NEW_EXPR)
}

/// Whether the annotations at the current `@` precede a type.
fn annotates_type(p: &mut Parser) -> bool {
    let checkpoint = p.checkpoint();
    let mut named = true;
    while named && p.at(SyntaxKind::AT) {
        named = skip_annotation_speculative(p);
    }
    let result = named && (p.at(SyntaxKind::IDENT) || is_primitive_type_kw(p.current()));
    p.rollback(checkpoint);
    result
}

/// Parse `new Inner(args)` after a dot (qualified new).
pub(crate) fn parse_new_after_dot(p: &mut Parser) {
    p.bump(); // new
    if p.at(SyntaxKind::LT) && types::try_type_arguments(p) {
        types::parse_type_arg_list(p);
    }
    types::parse_type(p);
    if p.at(SyntaxKind::L_PAREN) {
        parse_arg_list(p);
    }
    if p.at(SyntaxKind::L_BRACE) {
        crate::parser::java::declarations::parse_class_body(p);
    }
}

/// Parse `[dim][dim]...` for array creation.
pub(crate) fn parse_array_dimensions(p: &mut Parser) {
    loop {
        // Skip annotations before array dimension: `@A [expr]`
        while p.at(SyntaxKind::AT) {
            crate::parser::java::declarations::parse_annotation(p);
        }
        if !p.at(SyntaxKind::L_BRACKET) {
            break;
        }
        p.bump(); // [
        if !p.at(SyntaxKind::R_BRACKET) {
            parse_expr(p);
        }
        p.expect_diagnostic(SyntaxKind::R_BRACKET, DiagnosticKind::JExpectedRBracket);
    }
}

/// Check if current `@` starts an annotation that's followed by `[` (array dimension annotation).
pub(crate) fn looks_like_array_annotation(p: &mut Parser) -> bool {
    let cp = p.checkpoint();
    // Skip annotations
    while p.at(SyntaxKind::AT) {
        p.bump(); // @
        if !p.at(SyntaxKind::IDENT) {
            p.rollback(cp);
            return false;
        }
        p.bump(); // name
        while p.at(SyntaxKind::DOT) && p.nth(1) == SyntaxKind::IDENT {
            p.bump();
            p.bump();
        }
        if p.at(SyntaxKind::L_PAREN) {
            let mut d = 1u32;
            p.bump();
            while d > 0 && !p.at_end() {
                match p.current() {
                    SyntaxKind::L_PAREN => {
                        d += 1;
                        p.bump_any();
                    }
                    SyntaxKind::R_PAREN => {
                        d -= 1;
                        if d > 0 {
                            p.bump_any();
                        } else {
                            p.bump();
                        }
                    }
                    _ => {
                        p.bump_any();
                    }
                }
            }
        }
    }
    let result = p.at(SyntaxKind::L_BRACKET);
    p.rollback(cp);
    result
}

/// Parse array initializer `{ expr, expr, ... }` (public for field initializers).
pub(crate) fn parse_array_init_expr(p: &mut Parser) {
    parse_array_init(p);
}

/// Parse array initializer `{ expr, expr, ... }`
pub(crate) fn parse_array_init(p: &mut Parser) {
    p.below_guard_level(parse_array_init_elements);
}

fn parse_array_init_elements(p: &mut Parser) {
    let m = p.start();
    p.expect_diagnostic(SyntaxKind::L_BRACE, DiagnosticKind::JExpectedLBrace);
    if !p.at(SyntaxKind::R_BRACE) {
        // First element
        if p.at(SyntaxKind::L_BRACE) {
            parse_array_init(p);
        } else if !(p.at(SyntaxKind::COMMA) && p.nth(1) == SyntaxKind::R_BRACE) {
            // `{,}` is an empty initializer (JLS 10.6).
            parse_expr(p);
        }
        // javac ends the initializer at the first element no comma follows
        // and reports the `}` it expected there, so it reports one missing
        // comma per initializer.
        let mut missing_comma = false;
        loop {
            if p.eat(SyntaxKind::COMMA) {
                if p.at(SyntaxKind::R_BRACE) {
                    break; // trailing comma
                }
                if p.at(SyntaxKind::L_BRACE) {
                    parse_array_init(p);
                } else {
                    parse_expr(p);
                }
            } else if !p.at(SyntaxKind::R_BRACE) && !p.at_end() && is_expr_start(p.current()) {
                // Missing comma between elements
                if !missing_comma {
                    p.error_after_previous(DiagnosticKind::JExpectedComma);
                    missing_comma = true;
                }
                if p.at(SyntaxKind::L_BRACE) {
                    parse_array_init(p);
                } else {
                    parse_expr(p);
                }
            } else {
                break;
            }
        }
    }
    if !p.eat(SyntaxKind::R_BRACE) {
        p.missing_token_diagnostic(DiagnosticKind::JExpectedRBrace);
    }
    m.complete(p, SyntaxKind::ARRAY_INIT_EXPR);
}

/// Parse a switch expression.
pub(crate) fn parse_switch_expr(p: &mut Parser) -> CompletedMarker {
    let m = p.start();
    p.bump(); // switch
    p.expect_diagnostic(SyntaxKind::L_PAREN, DiagnosticKind::JExpectedLParen);
    parse_expr(p);
    p.expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
    // Wrap the `{ … }` arms in a SWITCH_BODY, honouring `SwitchExpr = … SwitchBody`
    // (the switch statement does the same). PSI likewise wraps the body in a code
    // block, and the normalizer renames SWITCH_BODY → BLOCK to match.
    let body = p.start();
    p.expect_diagnostic(SyntaxKind::L_BRACE, DiagnosticKind::JExpectedLBrace);
    p.below_guard_level(|p| {
        while !p.at(SyntaxKind::R_BRACE) && !p.at_end() {
            parse_switch_case(p);
        }
    });
    if !p.eat(SyntaxKind::R_BRACE) {
        p.missing_token_diagnostic(DiagnosticKind::JExpectedRBrace);
    }
    body.complete(p, SyntaxKind::SWITCH_BODY);
    m.complete(p, SyntaxKind::SWITCH_EXPR)
}

pub(crate) fn parse_switch_case(p: &mut Parser) {
    let m = p.start();
    if p.eat(SyntaxKind::CASE_KW) {
        // case labels — reuse statement-level case label parsing
        crate::parser::java::statements::parse_case_label_public(p);
        while p.eat(SyntaxKind::COMMA) {
            crate::parser::java::statements::parse_case_label_public(p);
        }
    } else if p.eat(SyntaxKind::DEFAULT_KW) {
        // default
    } else {
        // Unexpected token in switch body
        p.error_and_bump_diagnostic(DiagnosticKind::JUnexpectedInSwitchExpression);
        m.abandon(p);
        return;
    }

    // Optional guard: `when <expr>` (Java 21+, contextual keyword)
    if p.at_ident("when") {
        p.bump(); // 'when'
        p.at_guard_level(parse_expr);
    }

    if p.eat(SyntaxKind::ARROW) {
        // Arrow case: `case x -> expr;` or `case x -> { ... }` or `case x -> throw ...;`
        if p.at(SyntaxKind::L_BRACE) {
            parse_block_expr(p);
        } else if p.at(SyntaxKind::THROW_KW) {
            crate::parser::java::statements::parse_statement(p);
        } else {
            // @Annotation is not valid in switch expression arm — J01058
            // javac reports the expression it expected at the token after
            // the annotation.
            if p.at(SyntaxKind::AT) && p.nth(1) == SyntaxKind::IDENT {
                let start = p.current_token_start();
                let em = p.start();
                crate::parser::java::declarations::parse_annotation(p);
                p.error_before_current(DiagnosticKind::JUnexpectedInSwitchExpression, start);
                em.complete(p, SyntaxKind::ERROR);
            } else {
                parse_expr(p);
            }
            p.eat(SyntaxKind::SEMICOLON);
        }
        // Arrow arms are SwitchRule, not SwitchCase — same as in a switch statement.
        m.complete(p, SyntaxKind::SWITCH_RULE);
    } else if p.eat(SyntaxKind::COLON) {
        // Colon case: statements until next case/default/}
        while !p.at(SyntaxKind::CASE_KW)
            && !p.at(SyntaxKind::DEFAULT_KW)
            && !p.at(SyntaxKind::R_BRACE)
            && !p.at_end()
        {
            crate::parser::java::statements::parse_statement(p);
        }
        m.complete(p, SyntaxKind::SWITCH_CASE);
    } else {
        // Neither arrow nor colon after case label — expected `->` (J01010)
        p.error_diagnostic(DiagnosticKind::JExpectedArrow);
        m.complete(p, SyntaxKind::SWITCH_CASE);
    }
}

/// Parse argument list `(expr, expr, ...)`.
pub(crate) fn parse_arg_list(p: &mut Parser) {
    p.below_guard_level(parse_arg_list_items);
}

fn parse_arg_list_items(p: &mut Parser) {
    let m = p.start();
    p.expect_diagnostic(SyntaxKind::L_PAREN, DiagnosticKind::JExpectedLParen);
    if !p.at(SyntaxKind::R_PAREN) {
        // @Annotation is not valid as an argument — J01059
        // javac reports the expression it expected at the token after the
        // annotation. An annotated method reference's qualifier, `@A T::new`,
        // is an expression (`JavacParser.term3`).
        if p.at(SyntaxKind::AT)
            && p.nth(1) == SyntaxKind::IDENT
            && !super::starts_annotated_method_ref(p)
        {
            let start = p.current_token_start();
            let em = p.start();
            crate::parser::java::declarations::parse_annotation(p);
            p.error_before_current(DiagnosticKind::JUnexpectedInPrimaryExpression, start);
            em.complete(p, SyntaxKind::ERROR);
        } else {
            parse_expr(p);
            while p.eat(SyntaxKind::COMMA) {
                parse_expr(p);
            }
            if !p.at(SyntaxKind::R_PAREN) && !p.at_end() && is_expr_start(p.current()) {
                p.error_after_previous(DiagnosticKind::JExpectedComma);
            }
        }
    }
    p.expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
    m.complete(p, SyntaxKind::ARG_LIST);
}

/// Parse a balanced brace block (simplified for now — will be replaced by statement parser).
pub(crate) fn parse_block_expr(p: &mut Parser) {
    super::super::statements::parse_block(p);
}

/// Check if token can start an expression.
pub(crate) fn is_expr_start(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::INT_LITERAL
            | SyntaxKind::LONG_LITERAL
            | SyntaxKind::FLOAT_LITERAL
            | SyntaxKind::DOUBLE_LITERAL
            | SyntaxKind::CHAR_LITERAL
            | SyntaxKind::STRING_LITERAL
            | SyntaxKind::TEXT_BLOCK
            | SyntaxKind::BOOL_LITERAL
            | SyntaxKind::NULL_LITERAL
            | SyntaxKind::IDENT
            | SyntaxKind::PLUS
            | SyntaxKind::MINUS
            | SyntaxKind::TILDE
            | SyntaxKind::BANG
            | SyntaxKind::PLUS_PLUS
            | SyntaxKind::MINUS_MINUS
            | SyntaxKind::L_PAREN
            | SyntaxKind::NEW_KW
            | SyntaxKind::THIS_KW
            | SyntaxKind::SUPER_KW
            | SyntaxKind::SWITCH_KW
    )
}
