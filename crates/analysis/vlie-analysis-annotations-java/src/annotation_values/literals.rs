// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Literal parsing, primitive promotions, and shape helpers for annotation values.

use smol_str::SmolStr;
use vlie_item_tree::TypeRef;
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::{PrimitiveType, Type, constant::Constant};

use vlie_analysis_semantic_context::semantic::SemanticContext;

use super::scope::name_segments;
use super::{ConstantTarget, ValueKind};

pub(super) fn primitive_kind(p: vlie_item_tree::PrimitiveType) -> ValueKind {
    java_primitive(p).map_or(ValueKind::Other, ValueKind::Primitive)
}

/// Whether `p` is a Java numeric primitive type (JLS 4.2).
pub(super) fn is_numeric(p: PrimitiveType) -> bool {
    matches!(
        p,
        PrimitiveType::Byte
            | PrimitiveType::Short
            | PrimitiveType::Char
            | PrimitiveType::Int
            | PrimitiveType::Long
            | PrimitiveType::Float
            | PrimitiveType::Double
    )
}

/// Whether `p` is a Java integral primitive type (JLS 4.2.1).
pub(super) fn is_integral(p: PrimitiveType) -> bool {
    matches!(
        p,
        PrimitiveType::Byte
            | PrimitiveType::Short
            | PrimitiveType::Char
            | PrimitiveType::Int
            | PrimitiveType::Long
    )
}

/// Unary numeric promotion (JLS 5.6.1).
pub(super) fn unary_numeric_promotion(p: PrimitiveType) -> PrimitiveType {
    match p {
        PrimitiveType::Byte | PrimitiveType::Short | PrimitiveType::Char => PrimitiveType::Int,
        other => other,
    }
}

/// Binary numeric promotion (JLS 5.6.2).
pub(super) fn binary_numeric_promotion(a: PrimitiveType, b: PrimitiveType) -> PrimitiveType {
    match (a, b) {
        (PrimitiveType::Double, _) | (_, PrimitiveType::Double) => PrimitiveType::Double,
        (PrimitiveType::Float, _) | (_, PrimitiveType::Float) => PrimitiveType::Float,
        (PrimitiveType::Long, _) | (_, PrimitiveType::Long) => PrimitiveType::Long,
        _ => PrimitiveType::Int,
    }
}

/// Whether a known primitive or `String` value converts to the element type.
pub(super) fn value_compatible(
    cx: &SemanticContext<'_>,
    elem: ValueKind,
    value: ValueKind,
) -> bool {
    match (elem, value) {
        (ValueKind::Primitive(to), ValueKind::Primitive(from)) => {
            let db = cx.db();
            vlie_inference_bodies::SubtypeChecker::new(db, cx.view())
                .is_subtype_or_primitive_widening(
                    Type::new_primitive(db, from),
                    Type::new_primitive(db, to),
                )
        }
        (ValueKind::Str, ValueKind::Str | ValueKind::Null) => true,
        _ => false,
    }
}

/// The outermost names and qualified names in an element value, through the
/// operators, parentheses, casts and braces it may hold; a nested annotation
/// is checked on its own. A value no annotation can hold, such as a call, is
/// J15029 alone, as javac attributes nothing in it.
pub(super) fn value_names(value: &SyntaxNode) -> Vec<SyntaxNode> {
    let mut out = Vec::new();
    if !allowable(value) {
        return out;
    }
    let mut stack = vec![value.clone()];
    while let Some(node) = stack.pop() {
        match node.kind() {
            SyntaxKind::NAME_EXPR | SyntaxKind::FIELD_ACCESS_EXPR => {
                if name_segments(&node).is_some() {
                    out.push(node);
                }
            }
            SyntaxKind::ANNOTATION | SyntaxKind::CLASS_LITERAL_EXPR => {}
            _ => stack.extend(node.children()),
        }
    }
    out.reverse();
    out
}

/// Whether an element value is an expression an annotation can hold: built
/// of literals, names, class literals, casts and operators, with no call,
/// object or array creation, lambda, method reference, assignment, increment,
/// `instanceof`, `switch` or array access anywhere in it.
pub(super) fn allowable(value: &SyntaxNode) -> bool {
    !value.descendants().any(|d| match d.kind() {
        SyntaxKind::CALL_EXPR
        | SyntaxKind::NEW_EXPR
        | SyntaxKind::NEW_ARRAY_EXPR
        | SyntaxKind::LAMBDA_EXPR
        | SyntaxKind::METHOD_REF_EXPR
        | SyntaxKind::ASSIGN_EXPR
        | SyntaxKind::POSTFIX_EXPR
        | SyntaxKind::INSTANCEOF_EXPR
        | SyntaxKind::SWITCH_EXPR
        | SyntaxKind::ARRAY_ACCESS_EXPR => true,
        SyntaxKind::UNARY_EXPR => d
            .children_with_tokens()
            .any(|e| matches!(e.kind(), SyntaxKind::PLUS_PLUS | SyntaxKind::MINUS_MINUS)),
        _ => false,
    })
}

enum LiteralToken {
    Int(SmolStr),
    Long,
    Float,
    Double,
    Bool,
    Char(SmolStr),
    Str,
}

fn literal_token(value: &SyntaxNode) -> Option<LiteralToken> {
    if value.kind() != SyntaxKind::LITERAL_EXPR {
        return None;
    }
    value
        .children_with_tokens()
        .filter_map(|c| c.into_token())
        .find_map(|t| match t.kind() {
            SyntaxKind::INT_LITERAL => Some(LiteralToken::Int(SmolStr::new(
                vlie_parse_queries::lexer::java_literal::java_token_text(t.text()),
            ))),
            SyntaxKind::LONG_LITERAL => Some(LiteralToken::Long),
            SyntaxKind::FLOAT_LITERAL => Some(LiteralToken::Float),
            SyntaxKind::DOUBLE_LITERAL => Some(LiteralToken::Double),
            SyntaxKind::BOOL_LITERAL => Some(LiteralToken::Bool),
            SyntaxKind::CHAR_LITERAL => Some(LiteralToken::Char(SmolStr::new(t.text()))),
            // A text block is a string literal (JLS 3.10.6).
            SyntaxKind::STRING_LITERAL | SyntaxKind::TEXT_BLOCK => Some(LiteralToken::Str),
            _ => None,
        })
}

/// Whether a literal expression is assignable to `elem` under Java assignment
/// conversion (JLS 5.1.2 widening plus JLS 5.2 constant narrowing to `byte`,
/// `short`, or `char`), or `None` for `null` and non-literal expressions.
pub(super) fn literal_assignable(elem: ConstantTarget, value: &SyntaxNode) -> Option<bool> {
    let token = literal_token(value)?;

    let to = match elem {
        ConstantTarget::String => return Some(matches!(token, LiteralToken::Str)),
        ConstantTarget::Primitive(p) => java_primitive(p)?,
    };

    use PrimitiveType as P;
    Some(match token {
        LiteralToken::Bool => to == P::Boolean,
        LiteralToken::Str => false,
        LiteralToken::Int(text) => match to {
            P::Int | P::Long | P::Float | P::Double => true,
            P::Byte | P::Short | P::Char => {
                parse_java_int_constant(text.as_str()).is_none_or(|c| c.fits(to))
            }
            _ => false,
        },
        LiteralToken::Long => matches!(to, P::Long | P::Float | P::Double),
        LiteralToken::Char(text) => match to {
            P::Char | P::Int | P::Long | P::Float | P::Double => true,
            P::Byte | P::Short => Constant::Char(
                vlie_parse_queries::lexer::java_literal::java_char_value(text.as_str()),
            )
            .fits(to),
            _ => false,
        },
        LiteralToken::Float => matches!(to, P::Float | P::Double),
        LiteralToken::Double => to == P::Double,
    })
}

pub(super) fn java_primitive(p: vlie_item_tree::PrimitiveType) -> Option<PrimitiveType> {
    use PrimitiveType as T;
    use vlie_item_tree::PrimitiveType as D;
    Some(match p {
        D::Boolean => T::Boolean,
        D::Byte => T::Byte,
        D::Short => T::Short,
        D::Char => T::Char,
        D::Int => T::Int,
        D::Long => T::Long,
        D::Float => T::Float,
        D::Double => T::Double,
        _ => return None,
    })
}

/// Parse a Java `int` literal (decimal, `0x`, `0b`, or octal) into
/// `Constant::Int`, or `None` if it is out of `int` range (left to lexer/type
/// checks).
pub(super) fn parse_java_int_constant(text: &str) -> Option<Constant> {
    let text = vlie_parse_queries::lexer::java_literal::java_token_text(text);
    let cleaned = text.trim_end_matches(['l', 'L']).replace('_', "");
    let (digits, radix, decimal) = if let Some(hex) = cleaned
        .strip_prefix("0x")
        .or_else(|| cleaned.strip_prefix("0X"))
    {
        (hex, 16, false)
    } else if let Some(bin) = cleaned
        .strip_prefix("0b")
        .or_else(|| cleaned.strip_prefix("0B"))
    {
        (bin, 2, false)
    } else if cleaned.len() > 1 && cleaned.starts_with('0') {
        (&cleaned[1..], 8, false)
    } else {
        (cleaned.as_str(), 10, true)
    };
    let raw = u64::from_str_radix(digits, radix).ok()?;
    let val = if decimal {
        i32::try_from(raw).ok()?
    } else if raw <= u64::from(u32::MAX) {
        raw as u32 as i32
    } else {
        return None;
    };
    Some(Constant::Int(val))
}

/// The value category of a literal, or `None` for `null` and for anything
/// that is no literal.
pub(super) fn literal_kind(value: &SyntaxNode) -> Option<ValueKind> {
    Some(match literal_token(value)? {
        LiteralToken::Int(_) => ValueKind::Primitive(PrimitiveType::Int),
        LiteralToken::Long => ValueKind::Primitive(PrimitiveType::Long),
        LiteralToken::Float => ValueKind::Primitive(PrimitiveType::Float),
        LiteralToken::Double => ValueKind::Primitive(PrimitiveType::Double),
        LiteralToken::Bool => ValueKind::Primitive(PrimitiveType::Boolean),
        LiteralToken::Char(_) => ValueKind::Primitive(PrimitiveType::Char),
        LiteralToken::Str => ValueKind::Str,
    })
}

/// The component type of a scalar or single-dimensional array element type,
/// as written, for messages.
pub(super) fn component_text(type_ref: &TypeRef) -> SmolStr {
    let component = match type_ref.unannotated() {
        TypeRef::Array { element, .. } => element.unannotated(),
        other => other,
    };
    match component {
        TypeRef::Primitive(p) => SmolStr::new_static(match p {
            vlie_item_tree::PrimitiveType::Boolean => "boolean",
            vlie_item_tree::PrimitiveType::Byte => "byte",
            vlie_item_tree::PrimitiveType::Short => "short",
            vlie_item_tree::PrimitiveType::Char => "char",
            vlie_item_tree::PrimitiveType::Int => "int",
            vlie_item_tree::PrimitiveType::Long => "long",
            vlie_item_tree::PrimitiveType::Float => "float",
            vlie_item_tree::PrimitiveType::Double => "double",
            vlie_item_tree::PrimitiveType::Void => "void",
        }),
        TypeRef::Named { name, .. } => SmolStr::new(name.as_str()),
        _ => SmolStr::new_static("its element type"),
    }
}
