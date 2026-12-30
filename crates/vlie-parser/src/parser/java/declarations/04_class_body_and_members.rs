// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

use crate::parser::diagnostic::DiagnosticKind;
use crate::parser::java::statements::parse_body;
use crate::parser::marker::Marker;

// === Class Body and Members ===

pub(crate) fn parse_class_body(p: &mut Parser) {
    p.below_guard_level(parse_class_members);
}

fn parse_class_members(p: &mut Parser) {
    let m = p.start();
    if !open_body(p) {
        m.complete(p, SyntaxKind::CLASS_BODY);
        return;
    }
    while !p.at(SyntaxKind::R_BRACE) && !p.at_end() {
        if p.at(SyntaxKind::SEMICOLON) {
            p.bump();
            continue;
        }
        parse_class_member(p, BodyOwner::Other);
        recovery::resync_after_fault(p, recovery::ResyncStops::MEMBERS);
    }
    if !p.eat(SyntaxKind::R_BRACE) {
        p.missing_token_diagnostic(DiagnosticKind::JExpectedRBrace);
    }
    m.complete(p, SyntaxKind::CLASS_BODY);
}

/// The kind of declaration whose body a member is read in, as far as it
/// changes how the member is read.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum BodyOwner {
    /// A record: a name followed by `{` declares its compact constructor.
    Record,
    /// A class, an interface or an enum.
    Other,
}

pub(crate) fn parse_record_body(p: &mut Parser) {
    let m = p.start();
    if !open_body(p) {
        m.complete(p, SyntaxKind::CLASS_BODY);
        return;
    }
    while !p.at(SyntaxKind::R_BRACE) && !p.at_end() {
        if p.at(SyntaxKind::SEMICOLON) {
            p.bump();
            continue;
        }
        // Tokens that can't start any member: J01041. An initializer block
        // is a member, which a record can't declare (J14005); it's read as
        // one, as javac reads it.
        if !p.at(SyntaxKind::L_BRACE) && !can_start_class_member(p.current()) && !p.nth_is_lost(0) {
            p.error_and_bump_diagnostic(DiagnosticKind::JUnexpectedInRecordBody);
            recovery::resync_after_fault(p, recovery::ResyncStops::MEMBERS);
            continue;
        }
        // Annotations/modifiers with nothing following (e.g., `@Bar }`) are dangling: J01041
        if looks_like_dangling_modifiers_before_rbrace(p) {
            // javac reads the modifiers and reports the type it expected
            // after them at the `}`.
            let start = p.current_token_start();
            let em = p.start();
            while !p.at(SyntaxKind::R_BRACE) && !p.at_end() {
                if p.at(SyntaxKind::AT) {
                    parse_annotation(p);
                } else {
                    p.bump_any();
                }
            }
            p.error_before_current(DiagnosticKind::JUnexpectedInRecordBody, start);
            em.complete(p, SyntaxKind::ERROR);
            continue;
        }
        parse_class_member(p, BodyOwner::Record);
        recovery::resync_after_fault(p, recovery::ResyncStops::MEMBERS);
    }
    if !p.eat(SyntaxKind::R_BRACE) {
        p.missing_token_diagnostic(DiagnosticKind::JExpectedRBrace);
    }
    m.complete(p, SyntaxKind::CLASS_BODY);
}

/// Read a body's `{`. Where it's missing, skip, reporting nothing more, to a
/// token that starts a member, and read the `{` if that's one, as javac
/// does: whether the body opens at all.
pub(crate) fn open_body(p: &mut Parser) -> bool {
    if p.expect_diagnostic(SyntaxKind::L_BRACE, DiagnosticKind::JExpectedLBrace) {
        return true;
    }
    recovery::resync_after_fault(p, recovery::ResyncStops::BODY_OPEN);
    p.eat(SyntaxKind::L_BRACE)
}

/// Returns true if from the current position there are only annotations/modifier keywords
/// before the next `}`, meaning the modifiers have no member declaration to attach to.
pub(crate) fn looks_like_dangling_modifiers_before_rbrace(p: &mut Parser) -> bool {
    let mut i = 0;
    loop {
        match p.nth(i) {
            SyntaxKind::R_BRACE | SyntaxKind::EOF => return true,
            SyntaxKind::AT => {
                i += 1;
                if p.nth(i) == SyntaxKind::IDENT {
                    i += 1;
                    if p.nth(i) == SyntaxKind::L_PAREN {
                        let mut depth = 1u32;
                        i += 1;
                        while depth > 0 && i < 200 {
                            match p.nth(i) {
                                SyntaxKind::L_PAREN => {
                                    depth += 1;
                                    i += 1;
                                }
                                SyntaxKind::R_PAREN => {
                                    depth -= 1;
                                    i += 1;
                                }
                                SyntaxKind::EOF => return false,
                                _ => {
                                    i += 1;
                                }
                            }
                        }
                    }
                } else {
                    return false;
                }
            }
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
            | SyntaxKind::DEFAULT_KW => {
                i += 1;
            }
            _ => return false,
        }
    }
}

pub(crate) fn parse_class_member(p: &mut Parser, owner: BodyOwner) {
    // Static/instance initializer block
    if p.at(SyntaxKind::L_BRACE) {
        parse_initializer_block(p, false);
        return;
    }
    if p.at(SyntaxKind::STATIC_KW) && p.nth(1) == SyntaxKind::L_BRACE {
        parse_initializer_block(p, true);
        return;
    }

    // Early error recovery BEFORE parse_modifiers to avoid emitting empty MODIFIER_LIST
    // for tokens that cannot start any class member.

    // @non-ident: annotation syntax is wrong, wrap both @ and the bad token in ERROR
    if p.at(SyntaxKind::AT) && p.nth(1) != SyntaxKind::INTERFACE_KW && p.nth(1) != SyntaxKind::IDENT
    {
        let em = p.start();
        let next = p.nth(1);
        // @} or @EOF → annotation name is missing (J01018); anything else → expected @ before annotation (J01024)
        let diag = if matches!(next, SyntaxKind::R_BRACE | SyntaxKind::EOF) {
            DiagnosticKind::JExpectedAnnotationName
        } else {
            DiagnosticKind::JExpectedAt
        };
        // javac finds the annotation's name missing at the end of the `@`.
        let (at_start, at_end) = (p.current_token_start(), p.current_token_end());
        p.error_over_found_at(diag, at_start, at_end, at_end);
        p.bump(); // @
        if p.at(SyntaxKind::L_PAREN) {
            // javac reads a parenthesized group after the `@` as the
            // annotation's arguments.
            p.bump(); // (
            if !p.at(SyntaxKind::R_PAREN) {
                parse_annotation_elements(p);
            }
            p.expect_diagnostic(SyntaxKind::R_PAREN, DiagnosticKind::JExpectedRParen);
        } else if p.at_end() {
            p.error_diagnostic(DiagnosticKind::JPrematureEOF);
        } else if p.at(SyntaxKind::R_BRACE) {
            // The annotation modifies nothing: javac reports the type it
            // expected after it at the `}`.
            p.error_diagnostic(DiagnosticKind::JUnexpectedInClassBody);
        } else {
            p.bump_any(); // bad token after @
        }
        em.complete(p, SyntaxKind::ERROR);
        return;
    }

    // Statement keywords that can never start a class member (J01027). Wrap the stray
    // keyword in an ERROR node, consistent with the other unexpected-token paths below.
    match p.current() {
        SyntaxKind::IF_KW
        | SyntaxKind::FOR_KW
        | SyntaxKind::WHILE_KW
        | SyntaxKind::DO_KW
        | SyntaxKind::SWITCH_KW
        | SyntaxKind::TRY_KW
        | SyntaxKind::RETURN_KW
        | SyntaxKind::THROW_KW
        | SyntaxKind::BREAK_KW
        | SyntaxKind::CONTINUE_KW
        | SyntaxKind::ASSERT_KW => {
            p.error_and_bump_diagnostic(DiagnosticKind::JUnexpectedInDeclaration);
            return;
        }
        // Tokens that can't start a modifier or a type: J01033 with ERROR wrap.
        // GT/GT_GT/GT_GT_GT suggest a misplaced type-argument closer — J01030.
        kind if !can_start_class_member(kind) && !p.nth_is_lost(0) => {
            let em = p.start();
            let diag = if matches!(kind, SyntaxKind::GT_GT | SyntaxKind::GT_GT_GT) {
                DiagnosticKind::JUnexpectedInType
            } else {
                DiagnosticKind::JUnexpectedInClassBody
            };
            p.error_diagnostic(diag);
            p.bump_any();
            em.complete(p, SyntaxKind::ERROR);
            return;
        }
        _ => {}
    }

    let modifiers = parse_modifiers(p);

    match p.current() {
        // Nested type declarations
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
        _ => {
            // Tokens that remain invalid after modifiers (e.g., `public case`)
            match p.current() {
                SyntaxKind::EOF => {
                    p.error_diagnostic(DiagnosticKind::JPrematureEOF);
                    return;
                }
                SyntaxKind::R_BRACE | SyntaxKind::L_BRACE | SyntaxKind::SEMICOLON => return,
                SyntaxKind::CASE_KW | SyntaxKind::DEFAULT_KW => {
                    p.error_and_bump_diagnostic(DiagnosticKind::JUnexpectedInClassBody);
                    return;
                }
                SyntaxKind::IF_KW
                | SyntaxKind::FOR_KW
                | SyntaxKind::WHILE_KW
                | SyntaxKind::DO_KW
                | SyntaxKind::SWITCH_KW
                | SyntaxKind::TRY_KW
                | SyntaxKind::RETURN_KW
                | SyntaxKind::THROW_KW
                | SyntaxKind::BREAK_KW
                | SyntaxKind::CONTINUE_KW
                | SyntaxKind::ASSERT_KW => {
                    p.error_and_bump_diagnostic(DiagnosticKind::JUnexpectedInDeclaration);
                    return;
                }
                _ => {}
            }
            // Method, constructor, or field
            parse_method_or_field_or_constructor(p, modifiers, owner);
        }
    }
}

/// Returns true if `kind` can start a modifier keyword, annotation, or type reference.
pub(crate) fn can_start_class_member(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        // Modifier keywords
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
            | SyntaxKind::AT
            // Type declaration keywords
            | SyntaxKind::CLASS_KW
            | SyntaxKind::INTERFACE_KW
            | SyntaxKind::ENUM_KW
            // Void return type or primitive types
            | SyntaxKind::VOID_KW
            | SyntaxKind::INT_KW
            | SyntaxKind::LONG_KW
            | SyntaxKind::DOUBLE_KW
            | SyntaxKind::FLOAT_KW
            | SyntaxKind::CHAR_KW
            | SyntaxKind::BYTE_KW
            | SyntaxKind::SHORT_KW
            | SyntaxKind::BOOLEAN_KW
            // Reference types, generic methods, constructors
            | SyntaxKind::IDENT
            | SyntaxKind::LT
    )
}

pub(crate) fn parse_initializer_block(p: &mut Parser, is_static: bool) {
    let m = p.start();
    if is_static {
        p.bump(); // static
    }
    parse_body(p);
    m.complete(p, SyntaxKind::INITIALIZER_BLOCK);
}

/// Disambiguate between method, constructor, and field.
///
/// After modifiers:
/// - `TypeParams? ReturnType Name (` → method
/// - `ClassName (` → constructor (name matches enclosing class, but we can't check that here)
///   Heuristic: if IDENT followed by `(`, it's constructor-like (but could be a method with return type)
///   Better heuristic: `<` → type params → must be method. `void` → method.
///   `Ident (` where no type precedes → constructor.
/// - `Type Ident [= init] ;` → field
pub(crate) fn parse_method_or_field_or_constructor(
    p: &mut Parser,
    modifiers: CompletedMarker,
    owner: BodyOwner,
) {
    // Type parameters → definitely a method (or constructor with explicit type params)
    let has_type_params = p.at(SyntaxKind::LT);
    if has_type_params {
        // Parse type params — we'll wrap into method/constructor
        let m = modifiers.precede(p);
        types::parse_type_param_list(p);

        // After type params: void + name → method
        if p.at(SyntaxKind::AT) && annotations_precede_constructor_name(p) {
            // `<T> @A Name(...)`: a method takes annotations between its type
            // parameters and its result (JLS 8.4), but a constructor has no
            // result, so nothing may stand between its type parameters and
            // its name (JLS 8.8).
            let em = p.start();
            p.error_diagnostic(DiagnosticKind::JUnexpectedInMethodDeclaration);
            while p.at(SyntaxKind::AT) && p.nth(1) != SyntaxKind::INTERFACE_KW {
                parse_annotation(p);
            }
            em.complete(p, SyntaxKind::ERROR);
            parse_name(p, DiagnosticKind::JExpectedIdent);
            parse_method_after_name(p);
            m.complete(p, SyntaxKind::CONSTRUCTOR_DECL);
        } else if p.at(SyntaxKind::VOID_KW) {
            p.bump();
            parse_name(p, DiagnosticKind::JExpectedMemberName);
            parse_method_after_result_and_name(p);
            m.complete(p, SyntaxKind::METHOD_DECL);
        } else if p.at(SyntaxKind::IDENT) && p.nth(1) == SyntaxKind::L_PAREN {
            // Generic constructor: `<T> ClassName(...)`
            parse_name(p, DiagnosticKind::JExpectedIdent);
            parse_method_after_name(p);
            m.complete(p, SyntaxKind::CONSTRUCTOR_DECL);
        } else {
            types::parse_method_result(p);
            parse_name(p, DiagnosticKind::JExpectedMemberName);
            parse_method_after_result_and_name(p);
            m.complete(p, SyntaxKind::METHOD_DECL);
        }
        return;
    }

    // void → definitely a method
    if p.at(SyntaxKind::VOID_KW) {
        let m = modifiers.precede(p);
        p.bump(); // void
        parse_name(p, DiagnosticKind::JExpectedMemberName);
        parse_method_after_result_and_name(p);
        m.complete(p, SyntaxKind::METHOD_DECL);
        return;
    }

    // Constructor heuristic: IDENT immediately followed by `(`
    // (no type between modifiers and name)
    if p.at(SyntaxKind::IDENT) && p.nth(1) == SyntaxKind::L_PAREN {
        let m = modifiers.precede(p);
        parse_name(p, DiagnosticKind::JExpectedIdent);
        parse_method_after_name(p);
        m.complete(p, SyntaxKind::CONSTRUCTOR_DECL);
        return;
    }

    // A compact constructor: a name followed by `{`, in a record only. javac's
    // constructorOrMethodOrFieldDeclaration reads `Name {` elsewhere as a
    // type with its member name missing.
    if owner == BodyOwner::Record && p.at(SyntaxKind::IDENT) && p.nth(1) == SyntaxKind::L_BRACE {
        let m = modifiers.precede(p);
        parse_name(p, DiagnosticKind::JExpectedIdent);
        parse_body(p);
        m.complete(p, SyntaxKind::CONSTRUCTOR_DECL);
        return;
    }

    // J01054: missing type — `final y = 10` where IDENT directly precedes `=`
    if p.at(SyntaxKind::IDENT) && p.nth(1) == SyntaxKind::EQ {
        let m = modifiers.precede(p);
        // javac reads the name as the type and reports the name it expected
        // after it at its end.
        let at = p.current_token_end();
        p.error_found_at(DiagnosticKind::JMissingTypeInDeclaration, at);
        types::parse_type(p);
        let decl = p.start();
        parse_field_after_first_name(p, decl);
        m.complete(p, SyntaxKind::FIELD_DECL);
        return;
    }

    // Otherwise: Type followed by name → method or field
    let m = modifiers.precede(p);
    if types::parse_type(p).is_none() {
        // Token cannot start a type — unexpected in class body
        p.error_diagnostic(DiagnosticKind::JUnexpectedInClassBody);
        if !p.at_end() {
            p.bump_any();
        }
        m.complete(p, SyntaxKind::ERROR);
        return;
    }

    if p.at(SyntaxKind::AT) && p.nth(1) == SyntaxKind::IDENT {
        // javac reads annotations after the type as a dimension's and
        // reports them, attributing none, where no `[` follows.
        let annotations = p.start();
        p.error_diagnostic(DiagnosticKind::JUnexpectedInFieldDeclaration);
        while p.at(SyntaxKind::AT) && p.nth(1) == SyntaxKind::IDENT {
            parse_annotation(p);
        }
        annotations.complete(p, SyntaxKind::ERROR);
    }

    if !p.at(SyntaxKind::IDENT) && keyword_as_name(p.current()).is_none() {
        // Recovery: something unexpected after type, or the end of the file
        p.expect_diagnostic(SyntaxKind::IDENT, DiagnosticKind::JExpectedMemberName);
        // A declarator with its name missing still ends at a `,` or `=`, and
        // javac reads the declarators after it.
        if p.at(SyntaxKind::COMMA) || p.at(SyntaxKind::EQ) {
            let decl = p.start();
            parse_field_after_first_name(p, decl);
        }
        m.complete(p, SyntaxKind::FIELD_DECL);
        return;
    }

    if p.nth(1) == SyntaxKind::L_PAREN {
        // Method — `Type name ( ... )`. The name is a direct NAME child, not a declarator.
        parse_name(p, DiagnosticKind::JExpectedMemberName);
        parse_method_after_name(p);
        m.complete(p, SyntaxKind::METHOD_DECL);
    } else {
        // Field — possibly with initializer and multi-declarators.
        let decl = p.start(); // becomes the first DECLARATOR
        parse_name(p, DiagnosticKind::JExpectedMemberName); // declarator name
        parse_field_after_first_name(p, decl);
        m.complete(p, SyntaxKind::FIELD_DECL);
    }
}

/// Whether the annotations at the cursor are followed by a name and `(`, the
/// shape of a constructor, rather than by a method's result type.
fn annotations_precede_constructor_name(p: &mut Parser) -> bool {
    let cp = p.checkpoint();
    while p.at(SyntaxKind::AT) && p.nth(1) != SyntaxKind::INTERFACE_KW {
        types::parse_type_annotation(p);
    }
    let constructor = p.at(SyntaxKind::IDENT) && p.nth(1) == SyntaxKind::L_PAREN;
    p.rollback(cp);
    constructor
}

/// Parse the remainder of a member that can only be a method, one with a
/// `void` result or type parameters, after its result and name. javac's
/// parser reads such a member as a method only when a `(` follows the name;
/// any other token it reports where it stands as the `(` it expected, and the
/// member ends there, so the class body reads that token next
/// (`JavacParser.classOrInterfaceBodyDeclaration`).
fn parse_method_after_result_and_name(p: &mut Parser) {
    if p.at(SyntaxKind::L_PAREN) || p.at_end() {
        parse_method_after_name(p);
    } else {
        p.error_at_token(DiagnosticKind::JExpectedLParen);
    }
}

/// Parse the remainder of a method after the name: params, throws, body.
pub(crate) fn parse_method_after_name(p: &mut Parser) {
    // The name stands before the parameter list, where javac reports the
    // method's errors.
    let (name_start, name_end) = (p.previous_token_start(), p.previous_token_text_end());
    if !parse_param_list(p) {
        // javac looks no further than the next member for the body of a
        // method whose parameters it couldn't read.
        recovery::resync_after_fault(p, recovery::ResyncStops::BODY_OPEN);
        if p.at(SyntaxKind::L_BRACE) {
            parse_body(p);
        } else {
            report_missing_body(p, name_start, name_end);
        }
        return;
    }

    // Optional array dimensions after params (C-style: `int[] getArray()[]` or `getArray() @A []`)
    parse_extra_dims(p);

    // Optional throws
    if p.eat(SyntaxKind::THROWS_KW) {
        parse_type_list(p, SyntaxKind::THROWS_LIST, DiagnosticKind::JExpectedType);
    }

    // Optional annotation default value: `default <value>`
    if p.at(SyntaxKind::DEFAULT_KW) {
        p.bump(); // default
        parse_annotation_default_value(p);
    }

    // J01048: unexpected token between signature and body, which javac
    // reports as the `{` or `;` it expected at the end of the signature.
    if !p.at(SyntaxKind::L_BRACE)
        && !p.at(SyntaxKind::SEMICOLON)
        && !p.at_end()
        && !p.at(SyntaxKind::R_BRACE)
    {
        p.error_after_previous(DiagnosticKind::JUnexpectedInMethodDeclaration);
        if opening_brace_missing(p) {
            parse_body(p);
        } else {
            report_missing_body(p, name_start, name_end);
        }
        return;
    }

    // Body or semicolon (abstract/native)
    if p.at(SyntaxKind::L_BRACE) {
        parse_body(p);
    } else if p.at_end() {
        p.expect_diagnostic(SyntaxKind::SEMICOLON, DiagnosticKind::JExpectedSemicolon);
        report_missing_body(p, name_start, name_end);
    } else if p.method_body_required {
        // Concrete method: body is required. Emit ERROR node + diagnostic.
        // HIR lowering sees ERROR → Some(Expr::Missing).
        let em = p.start();
        p.error_reported_at(DiagnosticKind::JIllegalMethodBody, name_start);
        p.eat(SyntaxKind::SEMICOLON); // consume `;` if present
        em.complete(p, SyntaxKind::ERROR);
    } else {
        // Abstract/native: body absence is valid. Just consume `;`.
        p.expect_diagnostic(SyntaxKind::SEMICOLON, DiagnosticKind::JExpectedSemicolon);
    }
}

/// Report a method that needs a body and whose header a fault cut short,
/// over its name, where javac's attribution reports the missing body
/// whatever its parser reported before.
fn report_missing_body(p: &mut Parser, name_start: u32, name_end: u32) {
    if p.method_body_required {
        p.error_over_reported_past(
            DiagnosticKind::JIllegalMethodBody,
            name_start,
            name_end,
            name_start,
        );
        let missing_body = p.start();
        missing_body.complete(p, SyntaxKind::ERROR);
    }
}

/// Whether what follows a method header with no `{` after it reads better as
/// a body whose `{` is missing than as the next members, by the estimate
/// javac's `openingBraceMissing` makes: after a skip to the next member,
/// statement or name, a `{` or a statement keyword starts a body, a `}` ends
/// one when a `{` before it would balance the braces left in the file, and
/// anything else starts one unless it reads as declarations that end in an
/// expression no statement can be.
fn opening_brace_missing(p: &mut Parser) -> bool {
    recovery::resync_after_fault(p, recovery::ResyncStops::STATEMENTS);
    match p.current() {
        SyntaxKind::L_BRACE
        | SyntaxKind::CASE_KW
        | SyntaxKind::DEFAULT_KW
        | SyntaxKind::IF_KW
        | SyntaxKind::FOR_KW
        | SyntaxKind::WHILE_KW
        | SyntaxKind::DO_KW
        | SyntaxKind::TRY_KW
        | SyntaxKind::SWITCH_KW
        | SyntaxKind::RETURN_KW
        | SyntaxKind::THROW_KW
        | SyntaxKind::BREAK_KW
        | SyntaxKind::CONTINUE_KW
        | SyntaxKind::ELSE_KW
        | SyntaxKind::FINALLY_KW
        | SyntaxKind::CATCH_KW
        | SyntaxKind::THIS_KW
        | SyntaxKind::SUPER_KW
        | SyntaxKind::NEW_KW => true,
        SyntaxKind::EOF => false,
        SyntaxKind::R_BRACE => {
            let mut balance = 1i64;
            let mut n = 1;
            loop {
                match p.nth(n) {
                    SyntaxKind::EOF => return balance == 0,
                    SyntaxKind::L_BRACE => balance += 1,
                    SyntaxKind::R_BRACE => balance -= 1,
                    _ => {}
                }
                n += 1;
            }
        }
        _ => p.peek_missing_brace(reads_as_body),
    }
}

/// Whether the statements up to the next `}` hold one that no member
/// declaration can be. The last one counts unless it's an expression that
/// failed to parse.
fn reads_as_body(p: &mut Parser) -> bool {
    let mut last = None;
    while !matches!(
        p.current(),
        SyntaxKind::R_BRACE | SyntaxKind::CASE_KW | SyntaxKind::DEFAULT_KW | SyntaxKind::EOF
    ) {
        if last.is_some_and(|kind| !declares(kind)) {
            return true;
        }
        let statement = p.event_count();
        crate::parser::java::statements::parse_statement(p);
        last = Some(p.outer_node_since(statement));
        recovery::resync_after_fault(p, recovery::ResyncStops::STATEMENTS);
    }
    last.is_some_and(|kind| kind.is_some_and(|k| k != SyntaxKind::ERROR))
}

/// Whether a statement of `kind` also reads as a member: a variable, a class
/// or a block.
fn declares(kind: Option<SyntaxKind>) -> bool {
    matches!(
        kind,
        Some(
            SyntaxKind::LOCAL_VAR_DECL
                | SyntaxKind::CLASS_DECL
                | SyntaxKind::INTERFACE_DECL
                | SyntaxKind::ENUM_DECL
                | SyntaxKind::RECORD_DECL
                | SyntaxKind::ANNOTATION_DECL
                | SyntaxKind::BLOCK
        )
    )
}

/// Parse an annotation element default value.
/// Can be an expression, annotation, or array initializer `{...}`.
pub(crate) fn parse_annotation_default_value(p: &mut Parser) {
    parse_annotation_value(p);
}

/// Parse field declarators after the first name.
///
/// `first_decl` is a marker opened *before* the first declarator's name; it is completed
/// here as the first `DECLARATOR` so every declarator — including the first — is wrapped
/// uniformly (`FieldDecl = ModifierList? Type Declarator*`).
pub(crate) fn parse_field_after_first_name(p: &mut Parser, first_decl: Marker) {
    // Optional array dimensions
    parse_extra_dims(p);

    // J01049: unexpected token after field name (before `=`, `;`, or `,`)
    if p.at(SyntaxKind::AT) && p.nth(1) == SyntaxKind::IDENT {
        let em = p.start();
        p.error_diagnostic(DiagnosticKind::JUnexpectedInFieldDeclaration);
        parse_annotation(p);
        em.complete(p, SyntaxKind::ERROR);
    } else if !p.at(SyntaxKind::EQ)
        && !p.at(SyntaxKind::SEMICOLON)
        && !p.at(SyntaxKind::COMMA)
        && !p.at(SyntaxKind::L_BRACKET)
        && !p.at(SyntaxKind::IDENT)
        && !p.at_end()
        && !p.at(SyntaxKind::R_BRACE)
    {
        // javac reports the `=`, `,` or `;` it expected at the end of the
        // name. An identifier there is where javac finds the `;` missing
        // and starts the next member, so it's left to the class body.
        p.error_and_bump_after_previous(DiagnosticKind::JUnexpectedInFieldDeclaration);
    }

    // Optional initializer
    if p.eat(SyntaxKind::EQ) {
        expressions::parse_variable_initializer(p);
    }

    // Close the first declarator (name + dims + initializer) before any comma.
    first_decl.complete(p, SyntaxKind::DECLARATOR);

    // Additional declarators: , name [= init]
    while p.eat(SyntaxKind::COMMA) {
        let d = p.start();
        let start = p.current_pos();
        parse_name(p, DiagnosticKind::JExpectedIdent);
        parse_extra_dims(p);
        if p.eat(SyntaxKind::EQ) {
            expressions::parse_variable_initializer(p);
        }
        d.complete_unless_empty(p, start, SyntaxKind::DECLARATOR);
    }

    p.expect_diagnostic(SyntaxKind::SEMICOLON, DiagnosticKind::JExpectedSemicolon);
}
