// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

use vlie_common::depth;

use crate::parser::diagnostic::DiagnosticKind;
use crate::parser::java::lookahead::{self, Scope};
use crate::parser::java::statements::parse_body;
use crate::parser::marker::Marker;

// === Class Body and Members ===

/// Which methods of a type have a body (JLS 8.4.7, 9.4 and 9.6.1).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum MethodBodies {
    /// In a class, an enum or a record: each that is neither `abstract` nor
    /// `native`.
    #[default]
    All,
    /// In an interface: each that is `default`, `static` or `private`.
    Concrete,
    /// In an annotation interface: no element.
    None,
}

/// Parse the body of a class, an enum constant or an anonymous class.
pub(crate) fn parse_class_body(p: &mut Parser) {
    with_method_bodies(p, MethodBodies::All, |p| parse_members(p, BodyOwner::Other));
}

/// Parse the body of an interface or an annotation interface.
pub(super) fn parse_interface_body(p: &mut Parser, bodies: MethodBodies) {
    with_method_bodies(p, bodies, |p| parse_members(p, BodyOwner::Other));
}

pub(super) fn parse_record_body(p: &mut Parser) {
    with_method_bodies(p, MethodBodies::All, |p| {
        parse_members(p, BodyOwner::Record);
    });
}

/// Run `body` for a type with these method bodies. What the type around it says
/// about its own methods doesn't reach into it, and is there again after it. A
/// type nested too deep is skipped and reported.
pub(super) fn with_method_bodies(
    p: &mut Parser,
    bodies: MethodBodies,
    body: impl FnOnce(&mut Parser),
) {
    let Some(_depth) = depth::enter() else {
        p.depth_exceeded(DiagnosticKind::JInternalLimit);
        return;
    };
    let outer = std::mem::replace(&mut p.method_bodies, bodies);
    let member = p.method_body_required;
    p.below_guard_level(body);
    p.method_bodies = outer;
    p.method_body_required = member;
}

fn parse_members(p: &mut Parser, owner: BodyOwner) {
    let m = p.start();
    if !open_body(p) {
        m.complete(p, SyntaxKind::CLASS_BODY);
        return;
    }
    while !p.at(SyntaxKind::R_BRACE) && !p.at_end() {
        if p.eat(SyntaxKind::SEMICOLON) {
            continue;
        }
        parse_class_member(p, owner);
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
    /// The class a compact compilation unit declares.
    Unit,
    /// A class, an interface or an enum.
    Other,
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
    // In a record, a token that starts no member has a code of its own.
    if owner == BodyOwner::Record && !can_start_class_member(p.current()) {
        p.error_and_bump_diagnostic(DiagnosticKind::JUnexpectedInRecordBody);
        return;
    }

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
            parse_annotation_elements(p);
        } else if !p.at(SyntaxKind::R_BRACE) && !can_start_class_member(p.current()) {
            p.bump_any(); // bad token after @
        }
        em.complete(p, SyntaxKind::ERROR);
        return;
    }

    // Statement keywords that can never start a class member (J01027). Wrap the stray
    // keyword in an ERROR node, consistent with the other unexpected-token paths below.
    match p.current() {
        kind if starts_statement_only(kind) => {
            p.error_and_bump_diagnostic(DiagnosticKind::JUnexpectedInDeclaration);
            return;
        }
        // Tokens that can't start a modifier or a type: J01033 with ERROR wrap.
        // GT/GT_GT/GT_GT_GT suggest a misplaced type-argument closer — J01030.
        kind if !can_start_class_member(kind) => {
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

    let start = p.current_token_start();
    let modifiers = parse_modifiers(p);
    let scope = match owner {
        BodyOwner::Unit => Scope::Unit,
        BodyOwner::Record | BodyOwner::Other => Scope::Member,
    };
    let modifiers = match parse_type_decl_keyword(p, modifiers, scope) {
        Ok(()) => return,
        Err(modifiers) => modifiers,
    };
    match p.current() {
        SyntaxKind::R_BRACE | SyntaxKind::L_BRACE | SyntaxKind::SEMICOLON => {
            // Modifiers that modify nothing: javac expects a type after them.
            let fault = modifiers.precede(p);
            if owner == BodyOwner::Record && p.at(SyntaxKind::R_BRACE) {
                p.error_before_current(DiagnosticKind::JUnexpectedInRecordBody, start);
            } else {
                p.error_diagnostic(DiagnosticKind::JExpectedType);
            }
            fault.complete(p, SyntaxKind::ERROR);
        }
        kind if starts_statement_only(kind) => {
            p.error_and_bump_diagnostic(DiagnosticKind::JUnexpectedInDeclaration);
        }
        _ => parse_method_or_field_or_constructor(p, modifiers, owner),
    }
}

/// Whether `kind` starts a statement and nothing a class body holds.
fn starts_statement_only(kind: SyntaxKind) -> bool {
    matches!(
        kind,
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
            | SyntaxKind::ASSERT_KW
    )
}

/// Returns true if `kind` can start a modifier keyword, annotation, or type reference.
pub(crate) fn can_start_class_member(kind: SyntaxKind) -> bool {
    lookahead::is_modifier_keyword(kind)
        || lookahead::is_primitive_or_void(kind)
        || matches!(
            kind,
            SyntaxKind::AT
                | SyntaxKind::CLASS_KW
                | SyntaxKind::INTERFACE_KW
                | SyntaxKind::ENUM_KW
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
            parse_constructor_after_name(p);
            m.complete(p, SyntaxKind::CONSTRUCTOR_DECL);
        } else if p.at(SyntaxKind::VOID_KW) {
            p.bump();
            parse_name(p, DiagnosticKind::JExpectedMemberName);
            parse_method_after_result_and_name(p);
            m.complete(p, SyntaxKind::METHOD_DECL);
        } else if p.at(SyntaxKind::IDENT) && p.nth(1) == SyntaxKind::L_PAREN {
            // Generic constructor: `<T> ClassName(...)`
            parse_name(p, DiagnosticKind::JExpectedIdent);
            parse_constructor_after_name(p);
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
        parse_constructor_after_name(p);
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
        let decl = p.start();
        parse_name(p, DiagnosticKind::JExpectedIdent); // field name (type is missing)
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

    if !p.at(SyntaxKind::IDENT) && keyword_as_name(p.current()).is_none() {
        // Recovery: something unexpected after type, or the end of the file
        p.expect_diagnostic(SyntaxKind::IDENT, DiagnosticKind::JExpectedMemberName);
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
fn annotations_precede_constructor_name(p: &Parser) -> bool {
    lookahead::annotations_end(p, 0)
        .is_some_and(|end| p.nth(end) == SyntaxKind::IDENT && p.nth(end + 1) == SyntaxKind::L_PAREN)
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
    let name_start = p.previous_token_start();
    parse_param_list(p);
    // `int[] f()[]`: a method's own dimensions (JLS 8.4).
    types::parse_dimensions(p);
    parse_after_params(p, name_start);
}

/// Parse the remainder of a constructor after the name. It has no result for
/// dimensions to belong to.
fn parse_constructor_after_name(p: &mut Parser) {
    let name_start = p.previous_token_start();
    parse_param_list(p);
    if lookahead::dimensions_end(p, 0) > 0 {
        let em = p.start();
        p.error_after_previous(DiagnosticKind::JUnexpectedInMethodDeclaration);
        types::parse_dimensions(p);
        em.complete(p, SyntaxKind::ERROR);
    }
    parse_after_params(p, name_start);
}

fn parse_after_params(p: &mut Parser, name_start: u32) {
    // Optional throws
    if p.eat(SyntaxKind::THROWS_KW) {
        parse_type_list(p, SyntaxKind::THROWS_LIST, DiagnosticKind::JExpectedType);
    }

    // Optional annotation default value: `default <value>`
    if p.at(SyntaxKind::DEFAULT_KW) {
        p.bump(); // default
        parse_annotation_value(p);
    }

    // J01048: unexpected token between signature and body, which javac
    // reports as the `{` or `;` it expected at the end of the signature.
    if p.at(SyntaxKind::AT) && p.nth(1) == SyntaxKind::IDENT {
        let em = p.start();
        p.error_after_previous(DiagnosticKind::JUnexpectedInMethodDeclaration);
        parse_annotation(p);
        em.complete(p, SyntaxKind::ERROR);
    } else if !p.at(SyntaxKind::L_BRACE)
        && !p.at(SyntaxKind::SEMICOLON)
        && !p.at_end()
        && !p.at(SyntaxKind::R_BRACE)
    {
        p.error_and_bump_after_previous(DiagnosticKind::JUnexpectedInMethodDeclaration);
    }

    // Body or semicolon (abstract/native)
    if p.at(SyntaxKind::L_BRACE) {
        parse_body(p);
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

/// Parse field declarators after the first name.
///
/// `first_decl` is a marker opened *before* the first declarator's name; it is completed
/// here as the first `DECLARATOR` so every declarator — including the first — is wrapped
/// uniformly (`FieldDecl = ModifierList? Type Declarator*`).
pub(crate) fn parse_field_after_first_name(p: &mut Parser, first_decl: Marker) {
    // Optional array dimensions
    types::parse_dimensions(p);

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
        types::parse_dimensions(p);
        if p.eat(SyntaxKind::EQ) {
            expressions::parse_variable_initializer(p);
        }
        d.complete_unless_empty(p, start, SyntaxKind::DECLARATOR);
    }

    p.expect_diagnostic(SyntaxKind::SEMICOLON, DiagnosticKind::JExpectedSemicolon);
}
