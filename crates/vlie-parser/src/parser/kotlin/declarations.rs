// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;
pub(super) use crate::parser::core::Parser;
pub(super) use vlie_common::DiagnosticKind;
pub(super) use vlie_common::SyntaxKind;

#[path = "declarations/01_source_file.rs"]
mod s01_source_file;
#[path = "declarations/02_declaration_dispatch.rs"]
mod s02_declaration_dispatch;
#[path = "declarations/03_modifiers.rs"]
mod s03_modifiers;
#[path = "declarations/04_class_interface.rs"]
mod s04_class_interface;
#[path = "declarations/05_object_declaration.rs"]
mod s05_object_declaration;
#[path = "declarations/06_function_declaration.rs"]
mod s06_function_declaration;
#[path = "declarations/07_property_declaration.rs"]
mod s07_property_declaration;
#[path = "declarations/08_typealias.rs"]
mod s08_typealias;
#[path = "declarations/09_secondary_constructor.rs"]
mod s09_secondary_constructor;
#[path = "declarations/10_init_block.rs"]
mod s10_init_block;

/// Parse a binding-site name: the current IDENT wrapped in a KT_NAME node.
///
/// Mirrors `kt_expect(IDENT)` recovery — when the identifier is absent it emits the
/// context diagnostic and produces no KT_NAME node, consuming nothing.
pub(crate) fn kt_parse_name(p: &mut Parser) -> bool {
    if p.at(SyntaxKind::IDENT) {
        let m = p.start();
        p.bump();
        m.complete(p, SyntaxKind::KT_NAME);
        true
    } else {
        p.kt_expect(SyntaxKind::IDENT)
    }
}

/// Parse the name a declaration must have. Where it is missing, report
/// `missing` and skip the one token that stands in its place, so what follows
/// is read as the rest of the declaration: `val 5 = 3` keeps its initializer.
///
/// A token stays when it is in `follow`, is a brace, or starts a declaration,
/// as in kotlinc's `errorWithRecovery`. A backtick with no other to close it
/// is stepped over first.
pub(crate) fn kt_parse_declared_name(
    p: &mut Parser,
    missing: DiagnosticKind,
    follow: &[SyntaxKind],
) -> bool {
    if p.at(SyntaxKind::IDENT) {
        return kt_parse_name(p);
    }
    if p.current_text() == "`" {
        // An unclosed name: its text is the token that stands in its place.
        p.bump();
    }
    let found = p.current();
    let stays = follow.contains(&found)
        || matches!(
            found,
            SyntaxKind::EOF
                | SyntaxKind::L_BRACE
                | SyntaxKind::R_BRACE
                | SyntaxKind::KT_TYPEALIAS_KW
                | SyntaxKind::KT_INTERFACE_KW
                | SyntaxKind::KT_CLASS_KW
                | SyntaxKind::KT_OBJECT_KW
                | SyntaxKind::KT_FUN_KW
                | SyntaxKind::KT_VAL_KW
                | SyntaxKind::KT_VAR_KW
                | SyntaxKind::KT_PACKAGE_KW
        );
    if stays {
        p.kt_expect_in(SyntaxKind::IDENT, missing);
    } else {
        p.error_and_bump_diagnostic(missing);
    }
    false
}

/// Parse a reference-site name: the current IDENT wrapped in a KT_NAME_REF node.
///
/// Mirrors `kt_expect(IDENT)` recovery — when the identifier is absent it emits the
/// context diagnostic and produces no KT_NAME_REF node, consuming nothing.
pub(crate) fn kt_parse_name_ref(p: &mut Parser) -> bool {
    if p.at(SyntaxKind::IDENT) {
        let m = p.start();
        p.bump();
        m.complete(p, SyntaxKind::KT_NAME_REF);
        true
    } else {
        p.kt_expect(SyntaxKind::IDENT)
    }
}

pub(crate) use s01_source_file::*;
pub(crate) use s02_declaration_dispatch::*;
pub(crate) use s03_modifiers::*;
pub(crate) use s04_class_interface::*;
pub(crate) use s05_object_declaration::*;
pub(crate) use s06_function_declaration::*;
pub(crate) use s07_property_declaration::*;
pub(crate) use s08_typealias::*;
pub(crate) use s09_secondary_constructor::*;
pub(crate) use s10_init_block::*;
