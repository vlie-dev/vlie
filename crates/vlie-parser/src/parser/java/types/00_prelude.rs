// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

use crate::parser::diagnostic::DiagnosticKind;

// Java type parsing.
//
// Handles: primitive types, class/interface types with generics, array types,
// wildcard types, var type, type argument lists, type parameter lists, and type bounds.

pub(super) use vlie_common::SyntaxKind;

pub(super) use crate::parser::core::Parser;
pub(super) use crate::parser::java::lookahead::{self, is_primitive_or_void};
pub(super) use crate::parser::marker::CompletedMarker;

/// Parse a Java type reference.
///
/// ```text
/// Type = PrimitiveType Dimensions?
///      | ClassType Dimensions?
///      | 'var'
/// ```
pub(crate) fn parse_type(p: &mut Parser) -> Option<CompletedMarker> {
    driver::run_parse_type(p, parse_type_annotation)
}

/// Parse the type a position requires. A missing one is reported where it
/// belongs (J01007), consuming nothing; at the end of the file the construct
/// around it reports the premature end.
pub(crate) fn require_type(p: &mut Parser) {
    if parse_type(p).is_none() && !p.at_end() {
        p.error_diagnostic(DiagnosticKind::JExpectedType);
    }
}

/// Parse a method's result after its type parameters, the
/// `TypeParameters {Annotation} Result` form of a method header (JLS 8.4).
///
/// Those annotations belong to the method header, not to the type, so they're
/// parsed in full like a modifier's, element values included. The tree still
/// keeps them at the head of the result's type node, `void` included, which
/// then takes a `PRIMITIVE_TYPE`.
pub(crate) fn parse_method_result(p: &mut Parser) -> Option<CompletedMarker> {
    driver::run_parse_type(p, crate::parser::java::declarations::parse_annotation)
}

/// Wrap `base` in an array type when array dimensions follow: `[]` or
/// `@Anno []`.
pub(crate) fn parse_dims_after(p: &mut Parser, base: CompletedMarker) -> CompletedMarker {
    if lookahead::dimensions_end(p, 0) == 0 {
        return base;
    }
    let m = base.precede(p);
    parse_dimensions(p);
    m.complete(p, SyntaxKind::ARRAY_TYPE)
}

/// Parse the type after `new`, without array dimensions: its brackets hold
/// sizes, and it may take a diamond.
pub(crate) fn parse_created_type(p: &mut Parser) -> Option<CompletedMarker> {
    driver::run_parse_created_type(p)
}

/// Parse a type annotation: `@Name` or `@Name(args)`. A type annotation is
/// an annotation like any other (JLS 9.7.4), so it takes the one annotation
/// grammar, its name a `NAME_REF` per segment and its arguments element
/// values, which the annotation checks read wherever it stands.
pub(crate) fn parse_type_annotation(p: &mut Parser) {
    crate::parser::java::declarations::parse_annotation(p);
}

/// Parse a primitive type: `int`, `boolean`, `double`, etc.
pub(crate) fn parse_primitive_type(p: &mut Parser) -> CompletedMarker {
    debug_assert!(is_primitive_or_void(p.current()));
    let m = p.start();
    p.bump();
    m.complete(p, SyntaxKind::PRIMITIVE_TYPE)
}

/// Parse a class/interface type, possibly qualified and with type arguments.
///
/// ```text
/// ClassType = Annotation* Identifier TypeArgList? ('.' Annotation* Identifier TypeArgList?)*
/// ```
pub(crate) fn parse_class_type(p: &mut Parser) -> CompletedMarker {
    debug_assert!(p.at(SyntaxKind::IDENT));
    driver::run_parse_class_type(p)
}

/// Parse the array dimensions at the cursor, each annotated or not, into one
/// `DIMENSIONS` node (JLS 4.3). Builds no node when there are none.
pub(crate) fn parse_dimensions(p: &mut Parser) {
    let end = p.current_pos() + lookahead::dimensions_end(p, 0);
    if p.current_pos() == end {
        return;
    }
    let m = p.start();
    while p.current_pos() < end {
        if p.at(SyntaxKind::AT) {
            parse_type_annotation(p);
        } else {
            p.bump(); // `[` or `]`
        }
    }
    m.complete(p, SyntaxKind::DIMENSIONS);
}
