// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! JVM generic signature parser.
//!
//! Parses the `Signature` attribute (JVM Spec §4.7.9.1):
//! - `ClassSignature`: type params + superclass + interfaces
//! - `MethodSignature`: type params + param types + return type + throws
//! - `FieldSignature`: generic field type

use vlie_binary_declarations::class_stub::{TypeArg, TypeParam, TypeRef};
use thiserror::Error;

/// Backstop on recursive type structure read from an untrusted signature.
const MAX_TYPE_DEPTH: usize = 128;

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
type ClassSignature = (Vec<TypeParam>, Option<TypeRef>, Vec<TypeRef>);

/// A parsed `MethodSignature`: type parameters, parameter types, return type
/// and thrown types.
type MethodSignature = (Vec<TypeParam>, Vec<TypeRef>, Option<TypeRef>, Vec<TypeRef>);

type Characters<'a> = std::iter::Peekable<std::str::Chars<'a>>;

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

fn parse_type_signature(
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn class_read_guard_rejects_malformed_signature_positions() {
        for signature in ["", "<T:Ljava/lang/Object;>", "I", "Ljava/lang/Object;TT;"] {
            assert!(parse_class_signature(signature).is_err(), "{signature}");
        }
        for signature in ["(V)V", "(*)V", "()V^I", "([V)V", "<:LA;>()V", "<T:I>()V"] {
            assert!(parse_method_signature(signature).is_err(), "{signature}");
        }
        for signature in ["L;", "T;", "LA<>;", "LA<I>;", "LA<+*>;", "Lpkg//A;", "LA.;"] {
            assert!(parse_field_signature(signature).is_err(), "{signature}");
        }
    }

    #[test]
    fn signature_dimensions_are_checked_at_the_jvm_limit() {
        // Each parameter has its own dimension count.
        let valid = format!("{}I", "[".repeat(255));
        let (_, params, _, _) = parse_method_signature(&format!("({valid}[I)V")).unwrap();
        assert_eq!(
            params,
            [
                TypeRef::array(TypeRef::simple("int"), 255),
                TypeRef::array(TypeRef::simple("int"), 1)
            ]
        );
        assert!(parse_method_signature(&format!("([{valid})V")).is_err());
    }

    #[test]
    fn signature_recursion_and_enclosing_types_have_a_bound() {
        let nested = format!(
            "{}TT;{}",
            "LA<".repeat(MAX_TYPE_DEPTH),
            ">;".repeat(MAX_TYPE_DEPTH)
        );
        assert!(matches!(
            parse_field_signature(&nested),
            Err(SignatureError::TooDeep)
        ));
        let outer = format!("LA<TT;>{};", ".A<TT;>".repeat(MAX_TYPE_DEPTH));
        assert!(matches!(
            parse_field_signature(&outer),
            Err(SignatureError::TooDeep)
        ));
    }

    #[test]
    fn malformed_method_signature_does_not_replace_the_descriptor() {
        for signature in ["()Q", "(I", "()", "()Vjunk", "()TT"] {
            assert!(parse_method_signature(signature).is_err(), "{signature}");
        }
        assert!(parse_field_signature("Ljava/lang/String;I").is_err());
    }

    /// An inner class of a generic class is the inner class with its own
    /// arguments, and keeps its enclosing type's: `Outer<String>.Inner<Integer>`
    /// is `p.Outer$Inner<Integer>` enclosed by `p.Outer<String>`, and what
    /// follows the signature still parses. An enclosing type that carries
    /// nothing is left out, so `p.Outer.Inner` is the plain inner class.
    #[test]
    fn inner_class_suffix_keeps_its_enclosing_type() {
        let mut chars = "Lp/Outer<Ljava/lang/String;>.Inner<Ljava/lang/Integer;>;I"
            .chars()
            .peekable();
        let parsed = parse_type_signature(&mut chars).unwrap();
        assert_eq!(
            parsed,
            TypeRef::inner(
                "p.Outer$Inner",
                vec![TypeArg::Type(TypeRef::simple("java.lang.Integer"))],
                Some(TypeRef::generic(
                    "p.Outer",
                    vec![TypeArg::Type(TypeRef::simple("java.lang.String"))]
                )),
            )
        );
        assert_eq!(chars.collect::<String>(), "I");

        let raw_inner = parse_field_signature("Lp/Outer<TT;>.Inner;").unwrap();
        assert_eq!(
            raw_inner,
            TypeRef::inner(
                "p.Outer$Inner",
                vec![],
                Some(TypeRef::generic(
                    "p.Outer",
                    vec![TypeArg::Type(TypeRef::TypeVariable("T".into()))]
                )),
            )
        );

        let plain = parse_field_signature("Lp/Outer.Inner<TU;>;").unwrap();
        assert_eq!(
            plain,
            TypeRef::generic(
                "p.Outer$Inner",
                vec![TypeArg::Type(TypeRef::TypeVariable("U".into()))]
            )
        );
    }

    #[test]
    fn parse_void_signature_returns_void() {
        let (_, _, result, _) = parse_method_signature("()V").unwrap();
        assert_eq!(result, Some(TypeRef::simple("void")));
        assert!(parse_field_signature("V").is_err());
    }

    #[test]
    fn parse_object_signature_returns_class_ref() {
        let result = parse_field_signature("Ljava/lang/Object;");
        assert!(result.is_ok());
        assert_eq!(result.unwrap().display_name(), "java.lang.Object");
    }

    #[test]
    fn parse_array_signature_returns_array_type() {
        assert_eq!(
            parse_field_signature("[[I").unwrap(),
            TypeRef::array(TypeRef::simple("int"), 2)
        );
        assert!(parse_field_signature("[[ILjava/lang/String;").is_err());
    }

    /// JVM Spec 4.3.2: an array type has at most 255 dimensions.
    #[test]
    fn an_array_signature_has_at_most_255_dimensions() {
        let deepest = format!("{}I", "[".repeat(255));
        assert_eq!(
            parse_field_signature(&deepest).unwrap(),
            TypeRef::array(TypeRef::simple("int"), 255)
        );
        assert!(parse_field_signature(&format!("[{deepest}")).is_err());
        // A malformed return type makes the whole signature so, and the method
        // keeps the types of its descriptor instead of returning `void`.
        assert!(parse_method_signature(&format!("()[{deepest}")).is_err());
    }

    /// The class file bounds a signature's length alone, and the types it
    /// spells are read, stored and dropped by recursion on threads with small
    /// stacks, so one nested deeper than any compiler writes is malformed.
    #[test]
    fn a_deeply_nested_signature_is_malformed() {
        let nested = |depth| format!("{}LA;{}", "LA<".repeat(depth), ">;".repeat(depth));
        assert!(parse_field_signature(&nested(100)).is_ok());
        for signature in [
            nested(13_000),
            format!("{}LA;", "+".repeat(65_000)),
            format!("LA<TT;>{};", ".B<TT;>".repeat(9_000)),
        ] {
            assert!(
                parse_field_signature(&signature).is_err(),
                "{}",
                &signature[..20]
            );
        }
    }

    #[test]
    fn parse_method_signature_with_params_and_return() {
        let result = parse_method_signature("(II)V");
        assert!(result.is_ok());
        let (type_params, param_types, return_type, throws) = result.unwrap();
        assert!(type_params.is_empty());
        assert_eq!(param_types.len(), 2);
        assert_eq!(
            return_type.map(|r| r.display_name()).as_deref(),
            Some("void")
        );
        assert!(throws.is_empty());
    }

    #[test]
    fn parse_class_signature_with_super_and_interfaces() {
        let result = parse_class_signature("Ljava/lang/Object;");
        assert!(result.is_ok());
        let (type_params, superclass, interfaces) = result.unwrap();
        assert!(type_params.is_empty());
        assert!(superclass.is_some());
        assert!(interfaces.is_empty());
    }

}
