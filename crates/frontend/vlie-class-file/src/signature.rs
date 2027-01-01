// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! JVM generic signature parser.
//!
//! Parses the `Signature` attribute (JVM Spec §4.7.9.1):
//! - `ClassSignature`: type params + superclass + interfaces
//! - `MethodSignature`: type params + param types + return type + throws
//! - `FieldSignature`: generic field type

use thiserror::Error;
use vlie_binary_declarations::class_stub::{TypeArg, TypeParam, TypeRef};

/// Backstop on recursive type structure read from an untrusted signature.
pub const MAX_TYPE_DEPTH: usize = 128;

#[derive(Debug, Error)]
pub enum SignatureError {
    #[error("unexpected end of signature")]
    UnexpectedEnd,
    #[error("expected '{0}'")]
    ExpectedChar(char),
    #[error("unknown type char: {0}")]
    UnknownTypeChar(char),
    #[error("signature type nests too deeply")]
    TooDeep,
    #[error("invalid signature: {0}")]
    InvalidSignature(String),
}

/// A parsed `ClassSignature`: type parameters, superclass and interfaces.
pub type ClassSignature = (Vec<TypeParam>, Option<TypeRef>, Vec<TypeRef>);

/// A parsed `MethodSignature`: type parameters, parameter types, return type
/// and thrown types.
pub type MethodSignature = (Vec<TypeParam>, Vec<TypeRef>, Option<TypeRef>, Vec<TypeRef>);

/// Cursor over a JVM signature.
pub type Characters<'a> = std::iter::Peekable<std::str::Chars<'a>>;

fn identifier(name: &str) -> bool {
    !name.is_empty() && !name.contains(['.', ';', '[', '/', '<', '>', ':'])
}

/// Class and method signatures share the same type-parameter grammar.
/// Each parameter has a colon, an optional reference class bound and
/// zero or more colon-prefixed interface bounds.
fn type_parameters(chars: &mut Characters<'_>) -> Result<Vec<TypeParam>, SignatureError> {
    let mut params = Vec::new();
    if chars.next_if_eq(&'<').is_none() {
        return Ok(params);
    }
    loop {
        let name: String = std::iter::from_fn(|| chars.next_if(|c| *c != ':')).collect();
        if !identifier(&name) || chars.next() != Some(':') {
            return Err(SignatureError::InvalidSignature(
                "invalid type parameter".into(),
            ));
        }
        let mut bounds = Vec::new();
        if matches!(chars.peek(), Some('L' | 'T' | '[')) {
            bounds.push(reference_type(chars, 0)?);
        }
        while chars.next_if_eq(&':').is_some() {
            bounds.push(reference_type(chars, 0)?);
        }
        params.push(TypeParam {
            name: name.into(),
            bounds,
        });
        if chars.next_if_eq(&'>').is_some() {
            return Ok(params);
        }
    }
}

fn reference_type(chars: &mut Characters<'_>, depth: usize) -> Result<TypeRef, SignatureError> {
    if !matches!(chars.peek(), Some('L' | 'T' | '[')) {
        return Err(SignatureError::InvalidSignature(
            "expected reference type".into(),
        ));
    }
    parse_type_at(chars, depth)
}

pub fn parse_class_signature(sig: &str) -> Result<ClassSignature, SignatureError> {
    let mut chars = sig.chars().peekable();
    let type_params = type_parameters(&mut chars)?;
    if chars.peek() != Some(&'L') {
        return Err(SignatureError::ExpectedChar('L'));
    }
    let superclass = parse_type_signature(&mut chars)?;
    let mut interfaces = Vec::new();
    while chars.peek().is_some() {
        if chars.peek() != Some(&'L') {
            return Err(SignatureError::ExpectedChar('L'));
        }
        interfaces.push(parse_type_signature(&mut chars)?);
    }
    Ok((type_params, Some(superclass), interfaces))
}

pub fn parse_method_signature(sig: &str) -> Result<MethodSignature, SignatureError> {
    let mut chars = sig.chars().peekable();
    let type_params = type_parameters(&mut chars)?;
    if chars.next() != Some('(') {
        return Err(SignatureError::ExpectedChar('('));
    }
    let mut param_types = Vec::new();
    while chars.peek() != Some(&')') && chars.peek().is_some() {
        if chars.peek() == Some(&'V') {
            return Err(SignatureError::UnknownTypeChar('V'));
        }
        param_types.push(parse_type_signature(&mut chars)?);
    }

    if chars.next() != Some(')') {
        return Err(SignatureError::ExpectedChar(')'));
    }

    let return_type = Some(parse_type_signature(&mut chars)?);
    let mut throws = Vec::new();
    while chars.peek().is_some() {
        if chars.next() != Some('^') {
            return Err(SignatureError::ExpectedChar('^'));
        }
        if !matches!(chars.peek(), Some('L' | 'T')) {
            return Err(SignatureError::InvalidSignature(
                "invalid throws type".into(),
            ));
        }
        throws.push(parse_type_signature(&mut chars)?);
    }

    Ok((type_params, param_types, return_type, throws))
}

pub fn parse_field_signature(sig: &str) -> Result<TypeRef, SignatureError> {
    let mut chars = sig.chars().peekable();
    let ty = reference_type(&mut chars, 0)?;
    if chars.peek().is_some() {
        return Err(SignatureError::InvalidSignature(
            "trailing field signature".into(),
        ));
    }
    Ok(ty)
}

/// One segment of a class type signature's name, up to its type arguments, a
/// `.` inner-class suffix or the closing `;`.
fn read_class_segment(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> String {
    let mut segment = String::new();
    while let Some(&c) = chars.peek() {
        if c == '<' || c == ';' || c == '.' {
            break;
        }
        segment.push(c);
        chars.next();
    }
    segment
}

/// `TypeArguments := '<' TypeArgument+ '>'`, each a type signature or a
/// wildcard (`*` unbounded, `+`/`-` bounded); empty when none follow.
fn parse_type_arguments(
    chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
    depth: usize,
) -> Result<Vec<TypeArg>, SignatureError> {
    let mut args = Vec::new();
    if chars.peek() != Some(&'<') {
        return Ok(args);
    }
    chars.next();
    while chars.peek() != Some(&'>') && chars.peek().is_some() {
        match chars.peek() {
            Some(&'*') => {
                chars.next();
                args.push(TypeArg::Wildcard { bound: None });
            }
            Some(&'+') => {
                chars.next();
                let bound = reference_type(chars, depth + 1)?;
                args.push(TypeArg::Wildcard { bound: Some(bound) });
            }
            Some(&'-') => {
                chars.next();
                let bound = reference_type(chars, depth + 1)?;
                args.push(TypeArg::SuperWildcard { bound });
            }
            _ => args.push(TypeArg::Type(reference_type(chars, depth + 1)?)),
        }
    }
    if args.is_empty() || chars.next() != Some('>') {
        return Err(SignatureError::ExpectedChar('>'));
    }
    Ok(args)
}

/// Parse a single type, leaving subsequent signature text in the cursor.
pub fn parse_type_signature(
    chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
) -> Result<TypeRef, SignatureError> {
    parse_type_at(chars, 0)
}

fn parse_type_at(
    chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
    mut depth: usize,
) -> Result<TypeRef, SignatureError> {
    if depth >= MAX_TYPE_DEPTH {
        return Err(SignatureError::TooDeep);
    }
    let c = chars.next().ok_or(SignatureError::UnexpectedEnd)?;

    match c {
        'B' => Ok(TypeRef::simple("byte")),
        'C' => Ok(TypeRef::simple("char")),
        'D' => Ok(TypeRef::simple("double")),
        'F' => Ok(TypeRef::simple("float")),
        'I' => Ok(TypeRef::simple("int")),
        'J' => Ok(TypeRef::simple("long")),
        'S' => Ok(TypeRef::simple("short")),
        'Z' => Ok(TypeRef::simple("boolean")),
        'V' => Ok(TypeRef::simple("void")),
        'L' => {
            // ClassTypeSignature: `L` name TypeArguments? (`.` name TypeArguments?)* `;`.
            // An inner class of a generic class follows its outer class as a
            // `.Inner` suffix (`Lp/Outer<TT;>.Inner<TU;>;`): the class is
            // `p.Outer$Inner` with its own arguments, and the type before
            // the `.` is its enclosing type (ADR-0405).
            let mut class_name = read_class_segment(chars);
            if !class_name.split('/').all(identifier) {
                return Err(SignatureError::InvalidSignature(
                    "invalid class name".into(),
                ));
            }
            let mut args = parse_type_arguments(chars, depth)?;
            let mut outer: Option<TypeRef> = None;
            loop {
                match chars.next() {
                    Some(';') => break,
                    Some('.') => {
                        depth += 1;
                        if depth >= MAX_TYPE_DEPTH {
                            return Err(SignatureError::TooDeep);
                        }
                        outer = match (outer.take(), args.is_empty()) {
                            (None, true) => None,
                            (enclosing_outer, _) => Some(TypeRef::inner(
                                class_name.replace('/', "."),
                                std::mem::take(&mut args),
                                enclosing_outer,
                            )),
                        };
                        class_name.push('$');
                        let nested = read_class_segment(chars);
                        if !identifier(&nested) {
                            return Err(SignatureError::InvalidSignature(
                                "invalid nested class name".into(),
                            ));
                        }
                        class_name.push_str(&nested);
                        args = parse_type_arguments(chars, depth)?;
                    }
                    Some(_) => return Err(SignatureError::ExpectedChar(';')),
                    None => return Err(SignatureError::UnexpectedEnd),
                }
            }

            Ok(TypeRef::inner(class_name.replace('/', "."), args, outer))
        }
        // ArrayTypeSignature: each dimension's `[` precedes the element type,
        // so a `[` after the element starts the next parameter:
        // `([Ljava/lang/Object;[Ljava/lang/Class<*>;)V` is `Object[]` and
        // `Class<?>[]`, not `Object[][]` and `Class<?>`.
        '[' => {
            let mut dims = 1u8;
            while chars.peek() == Some(&'[') {
                chars.next();
                // JVMS 4.3.2 permits at most 255 array dimensions.
                dims = dims.checked_add(1).ok_or_else(|| {
                    SignatureError::InvalidSignature("more than 255 array dimensions".into())
                })?;
            }
            if chars.peek() == Some(&'V') {
                return Err(SignatureError::UnknownTypeChar('V'));
            }
            let inner = parse_type_at(chars, depth + 1)?;
            Ok(TypeRef::array(inner, dims))
        }
        // TypeVariableSignature: `T` Identifier `;`, a reference to a
        // declared type parameter (`TE;` for `E`), distinct from a
        // ClassTypeSignature (`L...;`).
        'T' => {
            let name: String = std::iter::from_fn(|| chars.next_if(|c| *c != ';')).collect();
            if !identifier(&name) || chars.next() != Some(';') {
                return Err(SignatureError::ExpectedChar(';'));
            }
            Ok(TypeRef::TypeVariable(name.into()))
        }
        _ => Err(SignatureError::UnknownTypeChar(c)),
    }
}
