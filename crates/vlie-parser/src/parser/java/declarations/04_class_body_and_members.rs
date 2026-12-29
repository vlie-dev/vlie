// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

use crate::parser::diagnostic::DiagnosticKind;

// === Class Body and Members ===

pub(crate) fn parse_class_body(p: &mut Parser) {
    crate::parser::java::driver::run_class_body(p, BodyOwner::Other, true);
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
    crate::parser::java::driver::run_class_member(p, owner);
}

pub(crate) fn annotations_precede_constructor_name_pub(p: &mut Parser) -> bool {
    annotations_precede_constructor_name(p)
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
