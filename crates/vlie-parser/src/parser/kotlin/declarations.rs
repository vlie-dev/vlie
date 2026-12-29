// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;
pub(super) use crate::parser::core::Parser;
pub(super) use crate::parser::diagnostic::DiagnosticKind;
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

/// Parse comma-separated `item`s up to `close`, which is left to the caller.
/// The list also ends where `at_end` holds, which shows that `close` is
/// missing.
///
/// `kind` reports a missing comma where it was due, and the next item goes on
/// after it. It also reports what starts no item, once, and skips it up to the
/// next comma or name, so each round consumes a token.
pub(crate) fn parse_comma_list(
    p: &mut Parser,
    close: SyntaxKind,
    kind: DiagnosticKind,
    at_end: impl Fn(&Parser) -> bool,
    item: impl Fn(&mut Parser),
) {
    let ends = |p: &Parser| p.at(close) || p.at_end() || at_end(p);
    while !ends(p) {
        let before = p.current_pos();
        item(p);
        let absent = p.current_pos() == before;
        if absent {
            p.error_diagnostic(kind);
            p.skip_fault(|p| {
                p.at(SyntaxKind::COMMA)
                    || ends(p)
                    || (p.current_pos() > before
                        && matches!(p.current(), SyntaxKind::IDENT | SyntaxKind::AT))
            });
        }
        if !(p.eat(SyntaxKind::COMMA) || ends(p) || absent) {
            p.missing_token_diagnostic(kind);
        }
    }
}

/// What follows an element of a list.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum AfterElement {
    /// A comma, which was taken.
    Comma,
    /// Another element, whose missing comma was reported.
    Element,
    /// The end of the list.
    End,
}

/// Move on from an element of a list to what follows it, for a list whose
/// elements a driver parses. Like [`parse_comma_list`], it reports a missing
/// comma where it was due and keeps the next element, which starts where
/// `at_element` holds. What starts no element is reported once and skipped.
pub(crate) fn after_element(
    p: &mut Parser,
    close: SyntaxKind,
    kind: DiagnosticKind,
    at_end: impl Fn(&Parser) -> bool,
    at_element: impl Fn(&Parser) -> bool,
) -> AfterElement {
    let element_end = p.current_pos();
    let ends = |p: &Parser| p.at(close) || p.at_end() || at_end(p);
    p.recover_to(kind, |p| {
        p.at(SyntaxKind::COMMA) || ends(p) || at_element(p)
    });
    if p.eat(SyntaxKind::COMMA) {
        return AfterElement::Comma;
    }
    if ends(p) || !at_element(p) {
        return AfterElement::End;
    }
    if p.current_pos() == element_end {
        let kind = p.context_kind_or(kind);
        p.missing_token_diagnostic(kind);
    }
    AfterElement::Element
}

/// Whether a list goes on with another element after the one before the
/// current token; see [`after_element`]. A comma before `close` is a trailing
/// one.
pub(crate) fn list_goes_on(
    p: &mut Parser,
    close: SyntaxKind,
    kind: DiagnosticKind,
    at_end: impl Fn(&Parser) -> bool,
    at_element: impl Fn(&Parser) -> bool,
) -> bool {
    match after_element(p, close, kind, at_end, at_element) {
        AfterElement::Comma => !p.at(close),
        AfterElement::Element => true,
        AfterElement::End => false,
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
