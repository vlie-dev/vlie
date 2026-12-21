// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

use crate::parser::diagnostic::DiagnosticKind;

// === Type Declarations ===

/// Parse a local type declaration in statement position.
/// Called from statement parser for local classes, interfaces, enums, and records.
pub(crate) fn parse_type_declaration_stmt(p: &mut Parser) {
    parse_type_declaration(p);
}

/// Parse a type declaration (class, interface, enum, record, annotation type).
pub(crate) fn parse_type_declaration(p: &mut Parser) {
    // javac 25 accepts a compilation unit that ends in annotations with no
    // declaration after them, so they parse as a modifier list with nothing
    // to modify and no error (BUG-0820).
    if only_annotations_remain(p) {
        parse_modifiers(p);
        return;
    }

    // Normal type declaration - parse modifiers first
    let modifiers = parse_modifiers(p);

    parse_type_decl_after_modifiers(p, modifiers);
}

fn parse_type_decl_after_modifiers(p: &mut Parser, modifiers: CompletedMarker) {
    match p.current() {
        SyntaxKind::CLASS_KW => parse_class_decl(p, modifiers),
        SyntaxKind::INTERFACE_KW => parse_interface_decl(p, modifiers),
        SyntaxKind::ENUM_KW => parse_enum_decl(p, modifiers),
        SyntaxKind::AT if p.nth(1) == SyntaxKind::INTERFACE_KW => {
            parse_annotation_type_decl(p, modifiers);
        }
        SyntaxKind::IDENT
            if p.current_text() == "record"
                && (p.nth(1) == SyntaxKind::IDENT || p.nth(1) == SyntaxKind::LT) =>
        {
            parse_record_decl(p, modifiers);
        }
        // Module declaration in a regular .java file: `[open] module Name { ... }`
        SyntaxKind::IDENT
            if (p.current_text() == "module" || p.current_text() == "open")
                && looks_like_module_decl_at(p) =>
        {
            parse_module_decl_inline(p, modifiers);
        }
        _ => {
            // A token that starts no type declaration is one fault with the
            // tokens after it: the unit's loop skips them, reporting none, up
            // to the next declaration, as javac does. The modifiers before it
            // modify nothing, so javac attributes none of their annotations,
            // and they stay inside the fault.
            let fault = modifiers.precede(p);
            if p.at_end() {
                p.error_diagnostic(DiagnosticKind::JUnexpectedInDeclaration);
            } else if p.at(SyntaxKind::IDENT) && p.current_text() == "open" {
                // javac reads `open` as the start of a module declaration
                // and reports the `module` it expected at the next token.
                let at = p.nth_token_start(1);
                p.error_and_bump_found_at(DiagnosticKind::JUnexpectedInDeclaration, at);
            } else {
                p.error_and_bump_diagnostic(DiagnosticKind::JUnexpectedInDeclaration);
            }
            fault.complete(p, SyntaxKind::ERROR);
        }
    }
}

/// Whether everything from the current token to the end of input is a run of
/// annotations, `@Name`, `@a.b.Name` or `@Name(...)` with balanced
/// parentheses, and at least one.
fn only_annotations_remain(p: &mut Parser) -> bool {
    let mut idx = 0;
    let mut seen = false;
    loop {
        match p.nth(idx) {
            SyntaxKind::EOF => return seen,
            SyntaxKind::AT if p.nth(idx + 1) == SyntaxKind::IDENT => {
                idx += 2;
                while p.nth(idx) == SyntaxKind::DOT && p.nth(idx + 1) == SyntaxKind::IDENT {
                    idx += 2;
                }
                if p.nth(idx) == SyntaxKind::L_PAREN {
                    let mut depth = 0usize;
                    loop {
                        match p.nth(idx) {
                            SyntaxKind::EOF => return false,
                            SyntaxKind::L_PAREN => depth += 1,
                            SyntaxKind::R_PAREN => {
                                depth -= 1;
                                if depth == 0 {
                                    idx += 1;
                                    break;
                                }
                            }
                            _ => {}
                        }
                        idx += 1;
                    }
                }
                seen = true;
            }
            _ => return false,
        }
    }
}

/// Whether the remainder of the compilation unit contains at least one
/// top-level method or field declaration outside any explicit class (JLS 7.3),
/// making the whole unit a compact compilation unit.
pub(super) fn unit_has_implicit_class_member(p: &Parser) -> bool {
    let mut idx = 0usize;
    loop {
        match p.nth(idx) {
            SyntaxKind::EOF => return false,
            SyntaxKind::SEMICOLON => {
                idx += 1;
                continue;
            }
            _ => {}
        }
        if looks_like_implicit_class_member_at(p, idx) {
            return true;
        }
        let next = skip_top_level_declaration_at(p, idx);
        // Guarantee forward progress on any malformed input.
        idx = if next > idx { next } else { idx + 1 };
    }
}

/// Skip past one non-implicit top-level declaration starting at `start`.
fn skip_top_level_declaration_at(p: &Parser, start: usize) -> usize {
    let mut i = skip_modifiers_at(p, start).unwrap_or(start);
    let starts_type_or_module = matches!(
        p.nth(i),
        SyntaxKind::CLASS_KW | SyntaxKind::INTERFACE_KW | SyntaxKind::ENUM_KW
    ) || (p.nth(i) == SyntaxKind::AT
        && p.nth(i + 1) == SyntaxKind::INTERFACE_KW)
        || (p.nth_is_ident(i, "record")
            && matches!(p.nth(i + 1), SyntaxKind::IDENT | SyntaxKind::LT))
        || ((p.nth_is_ident(i, "module") || p.nth_is_ident(i, "open"))
            && p.nth(i + 1) == SyntaxKind::IDENT);
    if !starts_type_or_module {
        return skip_malformed_top_level_at(p, start);
    }
    // Step past the declaration keyword (`@interface` is two tokens).
    i += if p.nth(i) == SyntaxKind::AT { 2 } else { 1 };
    let mut paren_depth = 0usize;
    loop {
        match p.nth(i) {
            SyntaxKind::EOF => return i,
            SyntaxKind::L_PAREN => {
                paren_depth += 1;
                i += 1;
            }
            SyntaxKind::R_PAREN => {
                paren_depth = paren_depth.saturating_sub(1);
                i += 1;
            }
            SyntaxKind::L_BRACE if paren_depth == 0 => return skip_balanced_braces(p, i),
            SyntaxKind::SEMICOLON if paren_depth == 0 => return i + 1,
            SyntaxKind::CLASS_KW | SyntaxKind::INTERFACE_KW | SyntaxKind::ENUM_KW
                if paren_depth == 0 =>
            {
                return i;
            }
            _ => i += 1,
        }
    }
}

/// Skip an orphan statement keyword or malformed token sequence at top level.
fn skip_malformed_top_level_at(p: &Parser, start: usize) -> usize {
    let mut i = start;
    if matches!(
        p.nth(i),
        SyntaxKind::CATCH_KW | SyntaxKind::FINALLY_KW | SyntaxKind::ELSE_KW
    ) {
        i += 1;
        if p.nth(i) == SyntaxKind::L_PAREN {
            i = skip_balanced_parens(p, i).unwrap_or(i + 1);
        }
        if p.nth(i) == SyntaxKind::L_BRACE {
            i = skip_balanced_braces(p, i);
        }
        return i;
    }
    match p.nth(i) {
        SyntaxKind::L_BRACE => skip_balanced_braces(p, i),
        SyntaxKind::L_PAREN => skip_balanced_parens(p, i).unwrap_or(i + 1),
        SyntaxKind::EOF => i,
        _ => i + 1,
    }
}

/// Token index immediately after a balanced `{ ... }` block starting at `start`.
fn skip_balanced_braces(p: &Parser, start: usize) -> usize {
    let mut i = start;
    let mut depth = 0usize;
    loop {
        match p.nth(i) {
            SyntaxKind::EOF => return i,
            SyntaxKind::L_BRACE => depth += 1,
            SyntaxKind::R_BRACE => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return i + 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
}

/// Token index immediately after a balanced `( ... )` group starting at `start`,
/// or `None` on EOF before closing.
fn skip_balanced_parens(p: &Parser, start: usize) -> Option<usize> {
    let mut i = start;
    let mut depth = 0usize;
    loop {
        match p.nth(i) {
            SyntaxKind::EOF => return None,
            SyntaxKind::L_PAREN => depth += 1,
            SyntaxKind::R_PAREN => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
        i += 1;
    }
}

/// Token index immediately after an annotation `@Name(.Name)*[(...)]` at `start`,
/// or `None` if malformed.
fn skip_annotation_at(p: &Parser, start: usize) -> Option<usize> {
    if p.nth(start) != SyntaxKind::AT || p.nth(start + 1) != SyntaxKind::IDENT {
        return None;
    }
    let mut i = start + 2;
    while p.nth(i) == SyntaxKind::DOT && p.nth(i + 1) == SyntaxKind::IDENT {
        i += 2;
    }
    if p.nth(i) == SyntaxKind::L_PAREN {
        i = skip_balanced_parens(p, i)?;
    }
    Some(i)
}

/// Token index after leading modifiers (annotations, keyword modifiers, and
/// contextual `sealed` / `non-sealed`) starting at `start`, or `None` on a
/// malformed annotation.
fn skip_modifiers_at(p: &Parser, start: usize) -> Option<usize> {
    let mut idx = start;
    loop {
        let tok = p.nth(idx);
        if tok == SyntaxKind::AT && p.nth(idx + 1) != SyntaxKind::INTERFACE_KW {
            idx = skip_annotation_at(p, idx)?;
            continue;
        }
        if is_modifier_keyword(tok) {
            idx += 1;
            continue;
        }
        if tok == SyntaxKind::IDENT {
            let text = p.nth_text(idx);
            if text == "non"
                && p.nth(idx + 1) == SyntaxKind::MINUS
                && p.nth_is_ident(idx + 2, "sealed")
            {
                idx += 3;
                continue;
            }
            if text == "sealed"
                && !matches!(
                    p.nth(idx + 1),
                    SyntaxKind::L_PAREN
                        | SyntaxKind::SEMICOLON
                        | SyntaxKind::EQ
                        | SyntaxKind::COMMA
                        | SyntaxKind::L_BRACKET
                        | SyntaxKind::DOT
                        | SyntaxKind::EOF
                )
            {
                idx += 1;
                continue;
            }
        }
        break;
    }
    Some(idx)
}

/// Whether the tokens starting at `start` look like a top-level method or field
/// of a compact compilation unit (JLS 7.3). Peeks past annotations, keyword
/// modifiers, contextual `sealed`/`non-sealed`, and optional method type
/// parameters to match `<type> <name> ( | = | ; | , | [`.
fn looks_like_implicit_class_member_at(p: &Parser, start: usize) -> bool {
    let Some(mut idx) = skip_modifiers_at(p, start) else {
        return false;
    };

    // A generic method opens with its type parameters, `<T> T first(...)`,
    // optionally followed by annotations before the return type.
    if p.nth(idx) == SyntaxKind::LT {
        match skip_angle_brackets(p, idx) {
            Some(after) => idx = after,
            None => return false,
        }
        while p.nth(idx) == SyntaxKind::AT && p.nth(idx + 1) != SyntaxKind::INTERFACE_KW {
            match skip_annotation_at(p, idx) {
                Some(after) => idx = after,
                None => return false,
            }
        }
    }

    let curr = p.nth(idx);
    if !is_type_token(curr) {
        return false;
    }

    // Exclude declaration keywords lexed as IDENT (class, interface, enum, record, module, open).
    if curr == SyntaxKind::IDENT {
        let text = p.nth_text(idx);
        if matches!(
            text,
            "class" | "interface" | "enum" | "record" | "module" | "open"
        ) {
            return false;
        }
    }

    // Skip the rest of the type: qualifier segments (with optional type
    // arguments and type-use annotations), type arguments, and array
    // dimensions, so `Map.Entry<K, V> e` and `int[] a` are seen whole.
    let mut i = idx + 1;
    loop {
        if p.nth(i) == SyntaxKind::LT {
            match skip_angle_brackets(p, i) {
                Some(after) => i = after,
                None => return false,
            }
        }
        if p.nth(i) == SyntaxKind::DOT {
            i += 1;
            while p.nth(i) == SyntaxKind::AT && p.nth(i + 1) == SyntaxKind::IDENT {
                match skip_annotation_at(p, i) {
                    Some(after) => i = after,
                    None => return false,
                }
            }
            if p.nth(i) == SyntaxKind::IDENT {
                i += 1;
                continue;
            }
            return false;
        }
        break;
    }
    loop {
        let mut j = i;
        while p.nth(j) == SyntaxKind::AT && p.nth(j + 1) == SyntaxKind::IDENT {
            match skip_annotation_at(p, j) {
                Some(after) => j = after,
                None => return false,
            }
        }
        if p.nth(j) == SyntaxKind::L_BRACKET && p.nth(j + 1) == SyntaxKind::R_BRACKET {
            i = j + 2;
        } else {
            break;
        }
    }

    // Then the member's name, and what follows a name decides the member:
    // a parameter list for a method, JLS 7.3's fields for anything else.
    if p.nth(i) != SyntaxKind::IDENT {
        return false;
    }
    matches!(
        p.nth(i + 1),
        SyntaxKind::L_PAREN
            | SyntaxKind::EQ
            | SyntaxKind::SEMICOLON
            | SyntaxKind::COMMA
            | SyntaxKind::L_BRACKET
    )
}

/// The token index after the balanced `<...>` that opens at `start`, or
/// `None` when a `;`, a brace or the end comes first.
fn skip_angle_brackets(p: &Parser, start: usize) -> Option<usize> {
    let mut i = start;
    let mut depth = 0usize;
    loop {
        match p.nth(i) {
            SyntaxKind::LT => depth += 1,
            SyntaxKind::GT => depth = depth.saturating_sub(1),
            SyntaxKind::GT_GT => depth = depth.saturating_sub(2),
            SyntaxKind::GT_GT_GT => depth = depth.saturating_sub(3),
            SyntaxKind::SEMICOLON | SyntaxKind::L_BRACE | SyntaxKind::R_BRACE | SyntaxKind::EOF => {
                return None;
            }
            _ => {}
        }
        i += 1;
        if depth == 0 {
            return Some(i);
        }
    }
}

/// Check if a SyntaxKind is a modifier keyword
pub(super) fn is_modifier_keyword(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::PUBLIC_KW
            | SyntaxKind::PRIVATE_KW
            | SyntaxKind::PROTECTED_KW
            | SyntaxKind::STATIC_KW
            | SyntaxKind::FINAL_KW
            | SyntaxKind::ABSTRACT_KW
            | SyntaxKind::NATIVE_KW
            | SyntaxKind::SYNCHRONIZED_KW
            | SyntaxKind::TRANSIENT_KW
            | SyntaxKind::VOLATILE_KW
            | SyntaxKind::STRICTFP_KW
            | SyntaxKind::DEFAULT_KW
    )
}

/// Check if a SyntaxKind could be the start of a type (keyword or identifier)
fn is_type_token(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::VOID_KW
            | SyntaxKind::BOOLEAN_KW
            | SyntaxKind::BYTE_KW
            | SyntaxKind::CHAR_KW
            | SyntaxKind::SHORT_KW
            | SyntaxKind::INT_KW
            | SyntaxKind::LONG_KW
            | SyntaxKind::FLOAT_KW
            | SyntaxKind::DOUBLE_KW
            | SyntaxKind::IDENT // type name like String, MyClass
    )
}

/// Check if current position looks like a module declaration: `module Name {` or `open module Name {`
pub(crate) fn looks_like_module_decl_at(p: &mut Parser) -> bool {
    if p.current_text() == "open" && p.nth(1) == SyntaxKind::IDENT {
        // `open module ...`
        return true;
    }
    if p.current_text() == "module" && p.nth(1) == SyntaxKind::IDENT {
        return true;
    }
    false
}

/// Parse a module declaration inline (simplified): just consume balanced braces
pub(crate) fn parse_module_decl_inline(p: &mut Parser, modifiers: CompletedMarker) {
    let m = modifiers.precede(p);
    // Optional `open`
    if p.at(SyntaxKind::IDENT) && p.current_text() == "open" {
        p.bump();
    }
    // `module`
    p.bump();
    // Qualified name — each segment wrapped in NAME_REF (matches module_info.rs)
    crate::parser::java::declarations::parse_name_ref(p, DiagnosticKind::JExpectedIdent);
    while p.at(SyntaxKind::DOT) && p.nth(1) == SyntaxKind::IDENT {
        p.bump(); // .
        crate::parser::java::declarations::parse_name_ref(p, DiagnosticKind::JExpectedIdent);
    }
    // Body: parse module directives (requires, exports, opens, uses, provides)
    let bm = p.start();
    p.expect_diagnostic(SyntaxKind::L_BRACE, DiagnosticKind::JExpectedLBrace);
    crate::parser::java::module_info::parse_module_directives(p);
    if !p.eat(SyntaxKind::R_BRACE) {
        p.missing_token_diagnostic(DiagnosticKind::JExpectedRBrace);
    }
    bm.complete(p, SyntaxKind::MODULE_BODY);
    m.complete(p, SyntaxKind::MODULE_DECL);
}

pub(crate) fn parse_class_decl(p: &mut Parser, modifiers: CompletedMarker) {
    let m = modifiers.precede(p);
    p.bump(); // class
    parse_type_decl_name(p, DiagnosticKind::JExpectedIdent);

    // Optional type parameters
    if p.at(SyntaxKind::LT) {
        types::parse_type_param_list(p);
    }

    // Optional extends
    if p.eat(SyntaxKind::EXTENDS_KW) {
        let ext = p.start();
        if types::parse_type(p).is_none() {
            p.error_diagnostic(DiagnosticKind::JExpectedExtendsImplements);
        }
        ext.complete(p, SyntaxKind::SUPER_CLASS);
    }

    // Optional implements
    if p.eat(SyntaxKind::IMPLEMENTS_KW) {
        parse_type_list(
            p,
            SyntaxKind::IMPLEMENTS_LIST,
            DiagnosticKind::JExpectedExtendsImplements,
        );
    }

    // Optional permits (sealed classes)
    if p.at(SyntaxKind::IDENT) && p.current_text() == "permits" {
        p.bump();
        parse_type_list(
            p,
            SyntaxKind::PERMITS_LIST,
            DiagnosticKind::JExpectedExtendsImplements,
        );
    }

    // Class body
    parse_class_body(p);
    m.complete(p, SyntaxKind::CLASS_DECL);
}

pub(crate) fn parse_interface_decl(p: &mut Parser, modifiers: CompletedMarker) {
    let m = modifiers.precede(p);
    p.bump(); // interface
    parse_type_decl_name(p, DiagnosticKind::JExpectedIdent);

    if p.at(SyntaxKind::LT) {
        types::parse_type_param_list(p);
    }

    // Optional extends (interfaces can extend multiple)
    if p.eat(SyntaxKind::EXTENDS_KW) {
        parse_type_list(
            p,
            SyntaxKind::EXTENDS_LIST,
            DiagnosticKind::JExpectedExtendsImplements,
        );
    }

    // Optional permits
    if p.at(SyntaxKind::IDENT) && p.current_text() == "permits" {
        p.bump();
        parse_type_list(
            p,
            SyntaxKind::PERMITS_LIST,
            DiagnosticKind::JExpectedExtendsImplements,
        );
    }

    // Interface members are implicitly abstract — body not required.
    p.implicit_no_body_depth += 1;
    parse_class_body(p);
    p.implicit_no_body_depth -= 1;
    m.complete(p, SyntaxKind::INTERFACE_DECL);
}

pub(crate) fn parse_enum_decl(p: &mut Parser, modifiers: CompletedMarker) {
    let m = modifiers.precede(p);
    p.bump(); // enum
    let name = p
        .at(SyntaxKind::IDENT)
        .then(|| smol_str::SmolStr::new(p.current_text()));
    parse_type_decl_name(p, DiagnosticKind::JExpectedIdent);

    // Enums cannot be generic; parse the list so the rest of the declaration
    // reads as written (the syntax analysis reports J14028).
    if p.at(SyntaxKind::LT) {
        types::parse_type_param_list(p);
    }

    // Enums cannot extend a class; parse for error recovery (syntax analysis reports J14001).
    if p.eat(SyntaxKind::EXTENDS_KW) {
        parse_type_list(
            p,
            SyntaxKind::EXTENDS_LIST,
            DiagnosticKind::JExpectedExtendsImplements,
        );
    }

    // Optional implements
    if p.eat(SyntaxKind::IMPLEMENTS_KW) {
        parse_type_list(
            p,
            SyntaxKind::IMPLEMENTS_LIST,
            DiagnosticKind::JExpectedExtendsImplements,
        );
    }

    // Enum body
    parse_enum_body(p, name.as_deref());
    m.complete(p, SyntaxKind::ENUM_DECL);
}

pub(crate) fn parse_record_decl(p: &mut Parser, modifiers: CompletedMarker) {
    let m = modifiers.precede(p);
    p.bump(); // record (contextual keyword)
    parse_type_decl_name(p, DiagnosticKind::JExpectedIdent);

    // Optional type parameters
    if p.at(SyntaxKind::LT) {
        types::parse_type_param_list(p);
    }

    // Record components (required)
    parse_record_components(p);

    // Records cannot extend a class; parse for error recovery (syntax analysis reports J14002).
    if p.eat(SyntaxKind::EXTENDS_KW) {
        parse_type_list(
            p,
            SyntaxKind::EXTENDS_LIST,
            DiagnosticKind::JExpectedExtendsImplements,
        );
    }

    // Optional implements
    if p.eat(SyntaxKind::IMPLEMENTS_KW) {
        parse_type_list(
            p,
            SyntaxKind::IMPLEMENTS_LIST,
            DiagnosticKind::JExpectedExtendsImplements,
        );
    }

    parse_record_body(p);
    m.complete(p, SyntaxKind::RECORD_DECL);
}

pub(crate) fn parse_annotation_type_decl(p: &mut Parser, modifiers: CompletedMarker) {
    let m = modifiers.precede(p);
    p.bump(); // @
    p.bump(); // interface
    parse_type_decl_name(p, DiagnosticKind::JExpectedIdent);
    // Allow (invalid but parseable) type params and extends
    if p.at(SyntaxKind::LT) {
        types::parse_type_param_list(p);
    }
    if p.eat(SyntaxKind::EXTENDS_KW) {
        parse_type_list(
            p,
            SyntaxKind::EXTENDS_LIST,
            DiagnosticKind::JExpectedExtendsImplements,
        );
    }
    // Annotation elements are implicitly abstract — body not required.
    p.implicit_no_body_depth += 1;
    parse_class_body(p);
    p.implicit_no_body_depth -= 1;
    m.complete(p, SyntaxKind::ANNOTATION_DECL);
}
