// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Disambiguation ===

/// Disambiguate `(` in expression position.
/// Could be: lambda `(params) ->`, cast `(Type) expr`, or parenthesized `(expr)`.
pub(crate) fn parse_paren_or_cast_or_lambda(p: &mut Parser) -> CompletedMarker {
    debug_assert!(p.at(SyntaxKind::L_PAREN));

    // Step 1: `() ->` — empty lambda, a lambda even in a `when` guard because
    // `()` can't be a parenthesized expression.
    if p.nth(1) == SyntaxKind::R_PAREN && p.nth(2) == SyntaxKind::ARROW {
        return parse_lambda(p);
    }

    // Step 2: Check for lambda (scan for matching `)` then `->`). At a `when`
    // guard's own level, `(x) ->` and `(x, y) ->` are a parenthesized operand
    // and the switch arrow, as javac 25 reads them, so only a lambda that
    // declares its parameters' types is one there.
    // javac decides from the tokens inside the parentheses alone, so a `(`
    // whose first element can begin no parameter, as in `(123) ->`, opens a
    // parenthesized expression even when `->` follows its `)`.
    let is_lambda = if p.no_inferred_lambda() {
        looks_like_explicit_lambda(p)
    } else {
        looks_like_lambda(p)
    };
    if is_lambda && analyze_parens(p) != ParensKind::Parens {
        return parse_lambda(p);
    }

    // Step 3: Check for cast
    if looks_like_cast(p) {
        return parse_cast(p);
    }

    // Step 4: Parenthesized expression
    parse_paren_expr(p)
}

/// What javac's parser reads a `(` in expression position as.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum ParensKind {
    Cast,
    ExplicitLambda,
    ImplicitLambda,
    Parens,
}

/// Classify the `(` at the cursor from the tokens after it, as javac's
/// `JavacParser.analyzeParens` does: a type followed by `)` and an operand is
/// a cast, a parameter declaration or `name) ->` is a lambda, and any token
/// that can start neither, such as a literal or an operator, makes the
/// parentheses an expression. Reads ahead without moving the cursor.
fn analyze_parens(p: &Parser) -> ParensKind {
    let lax_ident = |kind: SyntaxKind| {
        matches!(
            kind,
            SyntaxKind::IDENT | SyntaxKind::ASSERT_KW | SyntaxKind::ENUM_KW
        )
    };
    let mut depth = 0i32;
    let mut is_type = false;
    let mut default = ParensKind::Parens;
    let mut i = 0usize;
    loop {
        let next = p.nth(i + 1);
        match p.nth(i) {
            SyntaxKind::COMMA => is_type = true,
            SyntaxKind::EXTENDS_KW | SyntaxKind::SUPER_KW | SyntaxKind::DOT | SyntaxKind::AMP => {}
            SyntaxKind::QUESTION => {
                if matches!(next, SyntaxKind::EXTENDS_KW | SyntaxKind::SUPER_KW) {
                    is_type = true;
                }
            }
            kind if is_primitive_type_kw(kind) || kind == SyntaxKind::VOID_KW => {
                if next == SyntaxKind::R_PAREN {
                    return ParensKind::Cast;
                } else if lax_ident(next) {
                    return ParensKind::ExplicitLambda;
                }
            }
            SyntaxKind::L_PAREN => {
                if i != 0 {
                    return ParensKind::Parens;
                } else if next == SyntaxKind::R_PAREN {
                    return ParensKind::ExplicitLambda;
                }
            }
            SyntaxKind::R_PAREN => {
                if is_type {
                    return ParensKind::Cast;
                }
                return match next {
                    SyntaxKind::BANG
                    | SyntaxKind::TILDE
                    | SyntaxKind::L_PAREN
                    | SyntaxKind::THIS_KW
                    | SyntaxKind::SUPER_KW
                    | SyntaxKind::INT_LITERAL
                    | SyntaxKind::LONG_LITERAL
                    | SyntaxKind::FLOAT_LITERAL
                    | SyntaxKind::DOUBLE_LITERAL
                    | SyntaxKind::CHAR_LITERAL
                    | SyntaxKind::STRING_LITERAL
                    | SyntaxKind::TEXT_BLOCK
                    | SyntaxKind::BOOL_LITERAL
                    | SyntaxKind::NULL_LITERAL
                    | SyntaxKind::NEW_KW
                    | SyntaxKind::SWITCH_KW
                    | SyntaxKind::VOID_KW => ParensKind::Cast,
                    kind if lax_ident(kind) || is_primitive_type_kw(kind) => ParensKind::Cast,
                    _ => default,
                };
            }
            kind if lax_ident(kind) => {
                if lax_ident(next) {
                    return ParensKind::ExplicitLambda;
                } else if next == SyntaxKind::R_PAREN && p.nth(i + 2) == SyntaxKind::ARROW {
                    return if p.no_inferred_lambda() {
                        ParensKind::Parens
                    } else {
                        ParensKind::ImplicitLambda
                    };
                } else if depth == 0 && next == SyntaxKind::COMMA {
                    default = ParensKind::ImplicitLambda;
                }
                is_type = false;
            }
            SyntaxKind::FINAL_KW | SyntaxKind::ELLIPSIS => return ParensKind::ExplicitLambda,
            SyntaxKind::AT => {
                is_type = true;
                i = skip_annotation_ahead(p, i);
            }
            SyntaxKind::L_BRACKET => {
                let after = p.nth(i + 2);
                if next == SyntaxKind::R_BRACKET && lax_ident(after) {
                    return ParensKind::ExplicitLambda;
                } else if next == SyntaxKind::R_BRACKET
                    && matches!(after, SyntaxKind::R_PAREN | SyntaxKind::AMP)
                {
                    return ParensKind::Cast;
                } else if next == SyntaxKind::R_BRACKET {
                    is_type = true;
                    i += 1;
                } else {
                    return ParensKind::Parens;
                }
            }
            SyntaxKind::LT => depth += 1,
            closer @ (SyntaxKind::GT | SyntaxKind::GT_GT | SyntaxKind::GT_GT_GT) => {
                depth -= match closer {
                    SyntaxKind::GT_GT_GT => 3,
                    SyntaxKind::GT_GT => 2,
                    _ => 1,
                };
                if depth == 0 {
                    let after = p.nth(i + 2);
                    if matches!(next, SyntaxKind::R_PAREN | SyntaxKind::AMP) {
                        return ParensKind::Cast;
                    } else if (lax_ident(next) && after == SyntaxKind::COMMA)
                        || (lax_ident(next)
                            && after == SyntaxKind::R_PAREN
                            && p.nth(i + 3) == SyntaxKind::ARROW)
                        || next == SyntaxKind::ELLIPSIS
                    {
                        return ParensKind::ExplicitLambda;
                    }
                    is_type = true;
                } else if depth < 0 {
                    return ParensKind::Parens;
                }
            }
            _ => return default,
        }
        i += 1;
    }
}

/// The index of the last token of the annotation whose `@` is the `i`th
/// token ahead: its name and any balanced argument list, as javac's
/// `skipAnnotation` reads it.
fn skip_annotation_ahead(p: &Parser, mut i: usize) -> usize {
    i += 1; // the name's first segment
    while p.nth(i + 1) == SyntaxKind::DOT {
        i += 2;
    }
    if p.nth(i + 1) == SyntaxKind::L_PAREN {
        i += 1;
        let mut nesting = 0u32;
        loop {
            match p.nth(i) {
                SyntaxKind::L_PAREN => nesting += 1,
                SyntaxKind::R_PAREN => {
                    nesting -= 1;
                    if nesting == 0 {
                        break;
                    }
                }
                SyntaxKind::EOF => break,
                _ => {}
            }
            i += 1;
        }
    }
    i
}

/// Scan ahead to check if this is a lambda: `(params) ->`
pub(crate) fn looks_like_lambda(p: &mut Parser) -> bool {
    let cp = p.checkpoint();
    p.bump(); // (
    let mut depth = 1u32;
    let mut tokens = 0u32;
    while depth > 0 && !p.at_end() && tokens < 100 {
        match p.current() {
            // A parameter's annotation may hold `{...}` element values.
            SyntaxKind::AT if p.nth(1) == SyntaxKind::IDENT => {
                skip_annotation_speculative(p);
                tokens += 1;
                continue;
            }
            SyntaxKind::L_PAREN => depth += 1,
            SyntaxKind::R_PAREN => {
                depth -= 1;
                if depth == 0 {
                    p.bump(); // consume the closing )
                    let result = p.at(SyntaxKind::ARROW);
                    p.rollback(cp);
                    return result;
                }
            }
            SyntaxKind::SEMICOLON | SyntaxKind::L_BRACE | SyntaxKind::R_BRACE => {
                p.rollback(cp);
                return false;
            }
            _ => {}
        }
        p.bump_any();
        tokens += 1;
    }
    p.rollback(cp);
    false
}

/// Scan ahead to check if this is a lambda whose parameters declare their
/// types, `(String s, int... n) ->` or `(var x) ->`, as JLS §15.27.1 calls
/// formal parameters. Unlike `(x) ->`, no parenthesized expression reads
/// that way.
fn looks_like_explicit_lambda(p: &mut Parser) -> bool {
    let cp = p.checkpoint();
    p.bump(); // (
    let result =
        skip_formal_lambda_params(p) && p.eat(SyntaxKind::R_PAREN) && p.at(SyntaxKind::ARROW);
    p.rollback(cp);
    result
}

/// Skip `Param (, Param)*`, each one `{final | Annotation} Type [...] Name {[]}`.
fn skip_formal_lambda_params(p: &mut Parser) -> bool {
    loop {
        loop {
            if p.at(SyntaxKind::FINAL_KW) {
                p.bump();
            } else if p.at(SyntaxKind::AT) {
                if !skip_annotation_speculative(p) {
                    return false;
                }
            } else {
                break;
            }
        }
        if !try_parse_type_for_cast(p) {
            return false;
        }
        p.eat(SyntaxKind::ELLIPSIS);
        if !p.eat(SyntaxKind::IDENT) {
            return false;
        }
        while p.at(SyntaxKind::L_BRACKET) && p.nth(1) == SyntaxKind::R_BRACKET {
            p.bump();
            p.bump();
        }
        if !p.eat(SyntaxKind::COMMA) {
            return true;
        }
    }
}

/// Skip `@Name(.Name)*` and its balanced argument list, if any.
fn skip_annotation_speculative(p: &mut Parser) -> bool {
    p.bump(); // @
    if !p.eat(SyntaxKind::IDENT) {
        return false;
    }
    while p.at(SyntaxKind::DOT) && p.nth(1) == SyntaxKind::IDENT {
        p.bump();
        p.bump();
    }
    if p.at(SyntaxKind::L_PAREN) {
        p.bump();
        let mut depth = 1u32;
        while depth > 0 && !p.at_end() {
            match p.current() {
                SyntaxKind::L_PAREN => depth += 1,
                SyntaxKind::R_PAREN => depth -= 1,
                _ => {}
            }
            p.bump_any();
        }
    }
    true
}

/// Check if this looks like a cast: `(Type) expr`
pub(crate) fn looks_like_cast(p: &mut Parser) -> bool {
    // After `(`, a primitive type, with any (annotated) array dimensions, is a
    // cast only when `)` closes it: `(int) x` and `(byte[]) o` are casts, while
    // `(byte[].class == c)` and `(int.class)` are parenthesized class
    // literals. Any operand may follow a primitive cast, `(int) -x` included.
    if is_primitive_type_kw(p.nth(1)) {
        let cp = p.checkpoint();
        p.bump(); // (
        let is_cast = try_parse_type_for_cast(p) && p.at(SyntaxKind::R_PAREN);
        p.rollback(cp);
        return is_cast;
    }

    // Speculative: try to parse type, check `)`, check continuation
    let cp = p.checkpoint();
    p.bump(); // (
    // Try to parse a type speculatively
    if !try_parse_type_for_cast(p) {
        p.rollback(cp);
        return false;
    }
    if !p.at(SyntaxKind::R_PAREN) {
        p.rollback(cp);
        return false;
    }
    p.bump(); // )
    // After `)`: must be followed by an expr-start that isn't a binary operator
    let result = is_cast_continuation(p);
    p.rollback(cp);
    result
}

/// Try to parse a type for cast disambiguation (speculative).
/// Returns true if we consumed something that looks like a type.
pub(crate) fn try_parse_type_for_cast(p: &mut Parser) -> bool {
    // Skip leading annotations: (@A @B(x) Type)
    while p.at(SyntaxKind::AT) {
        p.bump(); // @
        if !p.at(SyntaxKind::IDENT) {
            return false;
        }
        p.bump(); // annotation name
        // Skip qualified annotation name
        while p.at(SyntaxKind::DOT) && p.nth(1) == SyntaxKind::IDENT {
            p.bump();
            p.bump();
        }
        // Skip annotation arguments
        if p.at(SyntaxKind::L_PAREN) {
            let mut depth = 1u32;
            p.bump(); // (
            while depth > 0 && !p.at_end() {
                match p.current() {
                    SyntaxKind::L_PAREN => {
                        depth += 1;
                        p.bump_any();
                    }
                    SyntaxKind::R_PAREN => {
                        depth -= 1;
                        if depth > 0 {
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
    // Must start with IDENT (class type) or primitive type
    if is_primitive_type_kw(p.current()) || p.at(SyntaxKind::VOID_KW) {
        p.bump(); // primitive/void keyword
        // Skip annotated array dimensions: `int @A [] @B []`
        loop {
            // Skip annotations before `[]`
            while p.at(SyntaxKind::AT) {
                p.bump(); // @
                if !p.at(SyntaxKind::IDENT) {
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
            if p.at(SyntaxKind::L_BRACKET) && p.nth(1) == SyntaxKind::R_BRACKET {
                p.bump();
                p.bump();
            } else {
                break;
            }
        }
        return true;
    }
    if !p.at(SyntaxKind::IDENT) {
        return false;
    }
    p.bump(); // first ident

    // Qualified: a.b.C or a. @Anno b.C
    while p.at(SyntaxKind::DOT) && (p.nth(1) == SyntaxKind::IDENT || p.nth(1) == SyntaxKind::AT) {
        p.bump(); // .
        // Skip annotations between dot and ident
        while p.at(SyntaxKind::AT) {
            p.bump(); // @
            if !p.at(SyntaxKind::IDENT) {
                return false;
            }
            p.bump(); // annotation name
            while p.at(SyntaxKind::DOT) && p.nth(1) == SyntaxKind::IDENT {
                p.bump();
                p.bump();
            }
            if p.at(SyntaxKind::L_PAREN) {
                let mut depth = 1u32;
                p.bump();
                while depth > 0 && !p.at_end() {
                    match p.current() {
                        SyntaxKind::L_PAREN => {
                            depth += 1;
                            p.bump_any();
                        }
                        SyntaxKind::R_PAREN => {
                            depth -= 1;
                            if depth > 0 {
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
        if p.at(SyntaxKind::IDENT) {
            p.bump(); // ident
        }
        if p.at(SyntaxKind::LT) && !skip_type_args_speculative(p) {
            return false;
        }
    }

    // Optional type args <...>
    if p.at(SyntaxKind::LT) && !skip_type_args_speculative(p) {
        return false;
    }

    // After type args, may have qualified inner types: `Outer<T>.Inner<U>`
    while p.at(SyntaxKind::DOT) && (p.nth(1) == SyntaxKind::IDENT || p.nth(1) == SyntaxKind::AT) {
        p.bump(); // .
        // Skip annotations between dot and ident
        while p.at(SyntaxKind::AT) {
            p.bump(); // @
            if !p.at(SyntaxKind::IDENT) {
                return false;
            }
            p.bump(); // annotation name
            while p.at(SyntaxKind::DOT) && p.nth(1) == SyntaxKind::IDENT {
                p.bump();
                p.bump();
            }
            if p.at(SyntaxKind::L_PAREN) {
                let mut depth = 1u32;
                p.bump();
                while depth > 0 && !p.at_end() {
                    match p.current() {
                        SyntaxKind::L_PAREN => {
                            depth += 1;
                            p.bump_any();
                        }
                        SyntaxKind::R_PAREN => {
                            depth -= 1;
                            if depth > 0 {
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
        if p.at(SyntaxKind::IDENT) {
            p.bump(); // ident
        }
        if p.at(SyntaxKind::LT) && !skip_type_args_speculative(p) {
            return false;
        }
    }

    // Optional array dimensions (possibly annotated): `String @A []`
    loop {
        // Skip annotations before []
        let had_at = p.at(SyntaxKind::AT);
        while p.at(SyntaxKind::AT) {
            p.bump(); // @
            if !p.at(SyntaxKind::IDENT) {
                return had_at;
            } // malformed
            p.bump();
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
        if p.at(SyntaxKind::L_BRACKET) && p.nth(1) == SyntaxKind::R_BRACKET {
            p.bump();
            p.bump();
        } else {
            break;
        }
    }

    // Intersection type: & Type & Type ...
    while p.at(SyntaxKind::AMP) {
        p.bump(); // &
        if !p.at(SyntaxKind::IDENT) {
            // Invalid intersection member — skip it so looks_like_cast can still route to
            // parse_cast, where the J01063 diagnostic will be emitted.
            if p.at(SyntaxKind::AT) && p.nth(1) == SyntaxKind::IDENT {
                p.bump(); // @
                p.bump(); // annotation name
            } else if !p.at(SyntaxKind::R_PAREN) && !p.at_end() {
                p.bump_any();
            }
            break;
        }
        p.bump();
        while p.at(SyntaxKind::DOT) && p.nth(1) == SyntaxKind::IDENT {
            p.bump();
            p.bump();
        }
        if p.at(SyntaxKind::LT) && !skip_type_args_speculative(p) {
            return false;
        }
    }

    true
}

/// Skip a type argument list speculatively. Returns true on success.
///
/// Only tokens that can spell a type argument (JLS §4.5.1) are skipped, so
/// `(a < b) == (b > a)` reads no type argument list from `a` to the `>`
/// across `)`, `(` and `==`. An annotation's own argument list is the one
/// place a parenthesis can appear, and it is skipped whole.
pub(crate) fn skip_type_args_speculative(p: &mut Parser) -> bool {
    if !p.at(SyntaxKind::LT) {
        return false;
    }
    p.bump(); // <
    let mut depth = 1u32;
    let mut tokens = 0u32;
    while depth > 0 && !p.at_end() && tokens < 200 {
        match p.current() {
            SyntaxKind::AT => {
                if !skip_annotation_speculative(p) {
                    return false;
                }
                tokens += 1;
                continue;
            }
            SyntaxKind::IDENT
            | SyntaxKind::DOT
            | SyntaxKind::COMMA
            | SyntaxKind::QUESTION
            | SyntaxKind::EXTENDS_KW
            | SyntaxKind::SUPER_KW
            | SyntaxKind::L_BRACKET
            | SyntaxKind::R_BRACKET => {}
            kind if is_primitive_type_kw(kind) => {}
            SyntaxKind::LT => depth += 1,
            SyntaxKind::GT => {
                depth -= 1;
                if depth == 0 {
                    p.bump();
                    return true;
                }
            }
            SyntaxKind::GT_GT => {
                if depth <= 2 {
                    p.bump();
                    return true;
                }
                depth -= 2;
            }
            SyntaxKind::GT_GT_GT => {
                if depth <= 3 {
                    p.bump();
                    return true;
                }
                depth -= 3;
            }
            _ => return false,
        }
        p.bump_any();
        tokens += 1;
    }
    false
}

/// After `(ReferenceType)`, is the next token a valid cast continuation?
///
/// JLS §15.16: a reference-type cast requires `UnaryExpressionNotPlusMinus`,
/// so `++`/`--` are NOT valid continuations here.  Those prefix operators ARE
/// allowed after a primitive-type cast (`(int)++x`) but that path never calls
/// this function — it returns early from `looks_like_cast` before the
/// speculative parse that calls us.
pub(crate) fn is_cast_continuation(p: &mut Parser) -> bool {
    // `UnaryExpressionNotPlusMinus` includes `Primary`, and §15.8.2 makes a
    // class literal one — whose type may be primitive or `void`. So a
    // primitive keyword does legitimately follow a reference cast, but *only*
    // as a class literal's operand, `(Object) int.class`, `(Class) void.class`,
    // `(Object) long[].class`, which byte-buddy writes all three of, or an
    // array constructor reference's, `(IntFunction<int[]>) int[]::new`.
    //
    // The shape is what qualifies, not the keyword: a bare `(Object) int` is
    // still not a cast, and accepting the keyword alone would swallow that
    // real syntax error. This is the same predicate the primary-expression
    // parser uses to decide the very same question, so the two cannot drift.
    if (is_primitive_type_kw(p.current()) || p.at(SyntaxKind::VOID_KW))
        && primitive_starts_type_operand(p)
    {
        return true;
    }
    matches!(
        p.current(),
        SyntaxKind::IDENT
            | SyntaxKind::L_PAREN
            | SyntaxKind::NEW_KW
            | SyntaxKind::THIS_KW
            | SyntaxKind::SUPER_KW
            | SyntaxKind::INT_LITERAL
            | SyntaxKind::LONG_LITERAL
            | SyntaxKind::FLOAT_LITERAL
            | SyntaxKind::DOUBLE_LITERAL
            | SyntaxKind::CHAR_LITERAL
            | SyntaxKind::STRING_LITERAL
            | SyntaxKind::TEXT_BLOCK
            | SyntaxKind::BOOL_LITERAL
            | SyntaxKind::NULL_LITERAL
            | SyntaxKind::TILDE
            | SyntaxKind::BANG
            | SyntaxKind::SWITCH_KW
    )
}

pub(crate) fn is_primitive_type_kw(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::BYTE_KW
            | SyntaxKind::SHORT_KW
            | SyntaxKind::INT_KW
            | SyntaxKind::LONG_KW
            | SyntaxKind::FLOAT_KW
            | SyntaxKind::DOUBLE_KW
            | SyntaxKind::CHAR_KW
            | SyntaxKind::BOOLEAN_KW
            | SyntaxKind::VOID_KW
    )
}
