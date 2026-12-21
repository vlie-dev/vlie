// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Resynchronization after a syntax error (ADR-0404).
//!
//! When a construct ends inside a fault, the loop that reads the next one
//! skips tokens, reporting none, up to a token that can start what the loop
//! reads. javac's parser recovers this way, so the tokens of one fault give
//! one error.

use vlie_common::SyntaxKind;

use crate::parser::core::Parser;

/// The tokens a resynchronizing loop stops at, besides `;`, which ends the
/// skip after it, and the tokens every loop stops at: `public`, `final`,
/// `abstract`, `@`, `class`, `interface`, `enum` and the end of the file.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct ResyncStops {
    /// `import`, at the top of a compilation unit before its first type.
    pub(crate) import: bool,
    /// A token that starts a member: a brace, another modifier, `<`, a
    /// primitive type or `void`.
    pub(crate) member: bool,
    /// An identifier, which may start a type.
    pub(crate) identifier: bool,
    /// A keyword that starts a statement.
    pub(crate) statement: bool,
}

impl ResyncStops {
    /// A class, interface, record or enum body between members.
    pub(crate) const MEMBERS: ResyncStops = ResyncStops {
        import: false,
        member: true,
        identifier: true,
        statement: false,
    };

    /// A class body whose `{` is missing.
    pub(crate) const BODY_OPEN: ResyncStops = ResyncStops {
        import: false,
        member: true,
        identifier: false,
        statement: false,
    };

    /// A compilation unit between its type declarations.
    pub(crate) const TYPE_DECLARATIONS: ResyncStops = ResyncStops {
        import: false,
        member: false,
        identifier: false,
        statement: false,
    };

    /// A block between statements.
    pub(crate) const STATEMENTS: ResyncStops = ResyncStops {
        import: false,
        member: true,
        identifier: true,
        statement: true,
    };

    fn stops_at(self, kind: SyntaxKind) -> bool {
        match kind {
            SyntaxKind::PUBLIC_KW
            | SyntaxKind::FINAL_KW
            | SyntaxKind::ABSTRACT_KW
            | SyntaxKind::AT
            | SyntaxKind::EOF
            | SyntaxKind::CLASS_KW
            | SyntaxKind::INTERFACE_KW
            | SyntaxKind::ENUM_KW => true,
            SyntaxKind::IMPORT_KW => self.import,
            SyntaxKind::L_BRACE
            | SyntaxKind::R_BRACE
            | SyntaxKind::PRIVATE_KW
            | SyntaxKind::PROTECTED_KW
            | SyntaxKind::STATIC_KW
            | SyntaxKind::TRANSIENT_KW
            | SyntaxKind::NATIVE_KW
            | SyntaxKind::VOLATILE_KW
            | SyntaxKind::SYNCHRONIZED_KW
            | SyntaxKind::STRICTFP_KW
            | SyntaxKind::LT
            | SyntaxKind::BYTE_KW
            | SyntaxKind::SHORT_KW
            | SyntaxKind::CHAR_KW
            | SyntaxKind::INT_KW
            | SyntaxKind::LONG_KW
            | SyntaxKind::FLOAT_KW
            | SyntaxKind::DOUBLE_KW
            | SyntaxKind::BOOLEAN_KW
            | SyntaxKind::VOID_KW => self.member,
            SyntaxKind::IDENT => self.identifier,
            SyntaxKind::CASE_KW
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
            | SyntaxKind::NEW_KW
            | SyntaxKind::ASSERT_KW => self.statement,
            _ => false,
        }
    }
}

/// When the parser stands inside the last fault, skip to the next token in
/// `stops`, past a `;` that comes first, wrapping what it skips in one
/// `ERROR` node and reporting nothing.
pub(crate) fn resync_after_fault(p: &mut Parser, stops: ResyncStops) {
    if !p.inside_fault() {
        return;
    }
    let m = p.start();
    let mut skipped = false;
    while !stops.stops_at(p.current()) {
        let semicolon = p.at(SyntaxKind::SEMICOLON);
        p.bump_any();
        skipped = true;
        if semicolon {
            break;
        }
    }
    if skipped {
        m.complete(p, SyntaxKind::ERROR);
    } else {
        m.abandon(p);
    }
}
