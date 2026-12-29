// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

// Java type parsing.
//
// Handles: primitive types, class/interface types with generics, array types,
// wildcard types, var type, type argument lists, type parameter lists, and type bounds.

pub(super) use vlie_common::SyntaxKind;

pub(super) use crate::parser::core::Parser;
pub(super) use crate::parser::marker::CompletedMarker;

/// Parse a Java type reference.
///
/// ```text
/// Type = PrimitiveType Dimensions?
///      | ClassType Dimensions?
///      | 'var'
/// ```
pub(crate) fn parse_type(p: &mut Parser) -> Option<CompletedMarker> {
    driver::run_parse_type(p, parse_type_annotation, true)
}

/// Parse a method's result after its type parameters, the
/// `TypeParameters {Annotation} Result` form of a method header (JLS 8.4).
///
/// Those annotations belong to the method header, not to the type, so they're
/// parsed in full like a modifier's, element values included. The tree still
/// keeps them at the head of the result's type node, `void` included, which
/// then takes a `PRIMITIVE_TYPE`.
pub(crate) fn parse_method_result(p: &mut Parser) -> Option<CompletedMarker> {
    driver::run_parse_type(p, crate::parser::java::declarations::parse_annotation, true)
}

/// Wrap `base` in an array type when array dimensions follow: `[]` or
/// `@Anno []`.
pub(crate) fn parse_dims_after(p: &mut Parser, base: CompletedMarker) -> CompletedMarker {
    if (p.at(SyntaxKind::L_BRACKET) && p.nth(1) == SyntaxKind::R_BRACKET)
        || (p.at(SyntaxKind::AT) && is_array_annotation_prefix(p))
    {
        return parse_array_dims(p, base);
    }
    base
}

/// Parse a base type (primitive, class, or var) without array dimensions.
pub(crate) fn parse_base_type(p: &mut Parser) -> Option<CompletedMarker> {
    driver::run_parse_type(p, parse_type_annotation, false)
}

/// Parse a type annotation: `@Name` or `@Name(args)`. A type annotation is
/// an annotation like any other (JLS 9.7.4), so it takes the one annotation
/// grammar, its name a `NAME_REF` per segment and its arguments element
/// values, which the annotation checks read wherever it stands.
pub(crate) fn parse_type_annotation(p: &mut Parser) {
    crate::parser::java::declarations::parse_annotation(p);
}

/// Is this token a primitive type keyword?
pub(crate) fn is_primitive_type(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::BOOLEAN_KW
            | SyntaxKind::BYTE_KW
            | SyntaxKind::SHORT_KW
            | SyntaxKind::INT_KW
            | SyntaxKind::LONG_KW
            | SyntaxKind::FLOAT_KW
            | SyntaxKind::DOUBLE_KW
            | SyntaxKind::CHAR_KW
            | SyntaxKind::VOID_KW
    )
}

/// Parse a primitive type: `int`, `boolean`, `double`, etc.
pub(crate) fn parse_primitive_type(p: &mut Parser) -> CompletedMarker {
    debug_assert!(is_primitive_type(p.current()));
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

/// Wrap a base type with array dimensions `[]`.
pub(crate) fn parse_array_dims(p: &mut Parser, base: CompletedMarker) -> CompletedMarker {
    let m = base.precede(p);
    // The bracket pairs are grouped in a DIMENSIONS node (`ArrayType = Type Dimensions`).
    let dims = p.start();
    while (p.at(SyntaxKind::L_BRACKET) && p.nth(1) == SyntaxKind::R_BRACKET)
        || (p.at(SyntaxKind::AT) && is_array_annotation_prefix(p))
    {
        // Skip annotations before this dimension
        while p.at(SyntaxKind::AT) && p.nth(1) != SyntaxKind::INTERFACE_KW {
            parse_type_annotation(p);
        }
        if p.at(SyntaxKind::L_BRACKET) && p.nth(1) == SyntaxKind::R_BRACKET {
            p.bump(); // '['
            p.bump(); // ']'
        } else {
            break;
        }
    }
    dims.complete(p, SyntaxKind::DIMENSIONS);
    m.complete(p, SyntaxKind::ARRAY_TYPE)
}

/// Check if `@` is an annotation before array dims (not a different construct).
/// Speculatively skip the annotation and check if `[` follows.
pub(crate) fn is_array_annotation_prefix(p: &mut Parser) -> bool {
    let cp = p.checkpoint();
    // Skip annotation
    p.bump(); // @
    if p.at(SyntaxKind::IDENT) {
        p.bump();
        while p.at(SyntaxKind::DOT) && p.nth(1) == SyntaxKind::IDENT {
            p.bump();
            p.bump();
        }
        if p.at(SyntaxKind::L_PAREN) {
            let mut depth = 1u32;
            p.bump();
            while !p.at_end() && depth > 0 {
                match p.current() {
                    SyntaxKind::L_PAREN => {
                        depth += 1;
                        p.bump();
                    }
                    SyntaxKind::R_PAREN => {
                        depth -= 1;
                        p.bump();
                    }
                    _ => {
                        p.bump();
                    }
                }
            }
        }
    }
    // After annotation, check if we're at `[` or another `@` (chained annotations)
    let result = p.at(SyntaxKind::L_BRACKET) || p.at(SyntaxKind::AT);
    p.rollback(cp);
    result
}
