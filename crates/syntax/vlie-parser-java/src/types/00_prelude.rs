// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// Java type parsing.
//
// Handles: primitive types, class/interface types with generics, array types,
// wildcard types, var type, type argument lists, type parameter lists, and type bounds.

pub(super) use vlie_syntax_kind::SyntaxKind;

pub(super) use vlie_syntax::parser::core::Parser;
pub(super) use vlie_syntax::parser::marker::CompletedMarker;

/// Parse a Java type reference.
///
/// ```text
/// Type = PrimitiveType Dimensions?
///      | ClassType Dimensions?
///      | 'var'
/// ```
pub(crate) fn parse_type(p: &mut Parser) -> Option<CompletedMarker> {
    crate::driver::run_parse_type(p, true)
}

/// Parse the type a position requires, with a diagnostic at its missing slot.
pub(crate) fn require_type(p: &mut Parser) {
    if parse_type(p).is_none() && !p.at_end() {
        p.error_diagnostic(vlie_diagnostics::DiagnosticKind::JExpectedType);
    }
}

/// Parse array dimensions after a declarator name.
pub(crate) fn parse_dimensions(p: &mut Parser) {
    let end = p.current_pos() + crate::lookahead::dimensions_end(p, 0);
    if p.current_pos() == end {
        return;
    }
    let dims = p.start();
    while p.current_pos() < end {
        if p.at(SyntaxKind::AT) {
            parse_type_annotation(p);
        } else {
            p.bump();
        }
    }
    dims.complete(p, SyntaxKind::DIMENSIONS);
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

/// Parse a type annotation: `@Name` or `@Name(args)`. A type annotation is
/// an annotation like any other (JLS 9.7.4), so it takes the one annotation
/// grammar, its name a `NAME_REF` per segment and its arguments element
/// values, which the annotation checks read wherever it stands.
pub(crate) fn parse_type_annotation(p: &mut Parser) {
    crate::declarations::parse_annotation(p);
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
    crate::driver::run_parse_class_type(p)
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

/// Whether the annotations at the cursor directly precede an empty `[]` array
/// dimension pair.
pub(crate) fn is_array_annotation_prefix(p: &Parser) -> bool {
    crate::lookahead::annotations_end(p, 0).is_some_and(|after| {
        after > 0
            && p.nth(after) == SyntaxKind::L_BRACKET
            && p.nth(after + 1) == SyntaxKind::R_BRACKET
    })
}
