// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

use crate::parser::java::lookahead;
use vlie_common::DiagnosticKind;

// === Class Body and Members ===

/// Which methods of a declaration have a body (JLS 8.4.7, 9.4 and 9.6.1).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum MethodBodies {
    #[default]
    All,
    Concrete,
    None,
}

pub(crate) fn parse_class_body(p: &mut Parser) {
    crate::parser::java::driver::run_class_body(p, BodyOwner::Other, true);
}

/// The kind of declaration whose body a member is read in, as far as it
/// changes how the member is read.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum BodyOwner {
    /// A compact compilation unit.
    Unit,
    /// A record: a name followed by `{` declares its compact constructor.
    Record,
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

/// Whether modifiers before a closing brace have no declaration.
pub(crate) fn looks_like_dangling_modifiers_before_rbrace(p: &Parser) -> bool {
    lookahead::only_modifiers_before_close(p)
}

pub(crate) fn parse_class_member(p: &mut Parser, owner: BodyOwner) {
    crate::parser::java::driver::run_class_member(p, owner);
}

/// Whether the annotations at the cursor are followed by a constructor name.
pub(crate) fn annotations_precede_constructor_name_pub(p: &Parser) -> bool {
    lookahead::annotations_end(p, 0)
        .is_some_and(|end| p.nth(end) == SyntaxKind::IDENT && p.nth(end + 1) == SyntaxKind::L_PAREN)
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

/// Whether what follows a method header with no `{` after it reads better as
/// a body whose `{` is missing than as the next members, by the estimate
/// javac's `openingBraceMissing` makes: after a skip to the next member,
/// statement or name, a `{` or a statement keyword starts a body, a `}` ends
/// one when a `{` before it would balance the braces left in the file, and
/// anything else starts one unless it reads as declarations that end in an
/// expression no statement can be.
pub(crate) fn opening_brace_missing(p: &mut Parser) -> bool {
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
    let mut last: Option<Option<SyntaxKind>> = None;
    let mut positions = Vec::new();
    let answer = loop {
        if matches!(
            p.current(),
            SyntaxKind::R_BRACE | SyntaxKind::CASE_KW | SyntaxKind::DEFAULT_KW | SyntaxKind::EOF
        ) {
            break last.is_some_and(|kind| kind.is_some_and(|k| k != SyntaxKind::ERROR));
        }
        if last.is_some_and(|kind| !declares(kind)) {
            break true;
        }
        let (position, known) = p.missing_brace_at();
        if let Some(known) = known {
            break known;
        }
        positions.push(position);
        // A type declaration extending to the end of the token view cannot
        // be followed by a statement that distinguishes a missing method
        // body from the next member. Looking into its body for that answer
        // would repeat the same speculation in each nested declaration.
        if let Some(start) = lookahead::modifiers_end(p, 0)
            && lookahead::type_decl_keyword_at(p, start, lookahead::Scope::Local)
            && p.nth(lookahead::type_decl_end(p, start)) == SyntaxKind::EOF
        {
            break true;
        }
        let statement = p.event_count();
        crate::parser::java::driver::run_statement(p);
        last = Some(p.outer_node_since(statement));
        recovery::resync_after_fault(p, recovery::ResyncStops::STATEMENTS);
    };
    p.remember_missing_braces(positions, answer);
    answer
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
