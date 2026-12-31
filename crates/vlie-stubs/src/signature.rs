// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! JVM generic signature parser.
//!
//! Parses the `Signature` attribute (JVM Spec §4.7.9.1):
//! - `ClassSignature`: type params + superclass + interfaces
//! - `MethodSignature`: type params + param types + return type + throws
//! - `FieldSignature`: generic field type

use crate::class_stub::{TypeArg, TypeParam, TypeRef};
use smol_str::SmolStr;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum SignatureError {
    #[error("unexpected end of signature")]
    UnexpectedEnd,
    #[error("expected '{0}'")]
    ExpectedChar(char),
    #[error("unknown type char: {0}")]
    UnknownTypeChar(char),
    #[error("invalid signature: {0}")]
    InvalidSignature(String),
}

/// The deepest that a type may nest in the arguments of others, and the most
/// types that may enclose one. Only a class file's 65,535 bytes for a string
/// bound it otherwise, while a stub's types are read, stored and dropped by
/// recursion, some of it on a thread with the default 2 MiB stack.
const MAX_NESTING: usize = 128;

fn too_deep() -> SignatureError {
    SignatureError::InvalidSignature(format!("types nest more than {MAX_NESTING} deep"))
}

/// A parsed `ClassSignature`: type parameters, superclass and interfaces.
type ClassSignature = (Vec<TypeParam>, Option<TypeRef>, Vec<TypeRef>);

/// A parsed `MethodSignature`: type parameters, parameter types, return type
/// and thrown types.
type MethodSignature = (Vec<TypeParam>, Vec<TypeRef>, Option<TypeRef>, Vec<TypeRef>);

pub fn parse_class_signature(sig: &str) -> Result<ClassSignature, SignatureError> {
    let mut chars = sig.chars().peekable();
    let mut type_params = Vec::new();

    if chars.peek() == Some(&'<') {
        chars.next();
        // TypeParameters := TypeParameter+
        // TypeParameter  := Identifier ClassBound InterfaceBound*
        // ClassBound     := ':' FieldTypeSignature?
        // InterfaceBound := ':' FieldTypeSignature
        while chars.peek() != Some(&'>') && chars.peek().is_some() {
            // Identifier: read up to the ':' that starts the bounds — do NOT
            // consume the ':' (a `take_while` would, desyncing the parser and
            // dropping every type parameter's bounds).
            let mut name = String::new();
            while let Some(&c) = chars.peek() {
                if c == ':' {
                    break;
                }
                name.push(c);
                chars.next();
            }
            let mut bounds = Vec::new();
            // ClassBound: ':' then an optional field type (empty when a type
            // variable has only interface bounds, e.g. `T::Ljava/lang/Runnable;`).
            if chars.peek() == Some(&':') {
                chars.next();
                if !matches!(chars.peek(), Some(&':') | Some(&'>') | None) {
                    bounds.push(parse_type_signature(&mut chars, 0)?);
                }
                // InterfaceBound*: each introduced by a further ':'.
                while chars.peek() == Some(&':') {
                    chars.next();
                    bounds.push(parse_type_signature(&mut chars, 0)?);
                }
            }
            type_params.push(TypeParam {
                name: SmolStr::from(name),
                bounds,
            });
        }
        if chars.peek() == Some(&'>') {
            chars.next();
        }
    }

    let superclass = if chars.peek().is_some() {
        Some(parse_type_signature(&mut chars, 0)?)
    } else {
        None
    };

    let mut interfaces = Vec::new();
    while chars.peek().is_some() {
        interfaces.push(parse_type_signature(&mut chars, 0)?);
    }

    Ok((type_params, superclass, interfaces))
}

pub fn parse_method_signature(sig: &str) -> Result<MethodSignature, SignatureError> {
    let mut chars = sig.chars().peekable();
    let mut type_params = Vec::new();

    if chars.peek() == Some(&'<') {
        chars.next();
        // `chars.peek().is_some()` guards against a malformed/desynced
        // signature that never produces a closing `>` — without it,
        // `take_while` on an already-exhausted iterator returns an empty
        // string every iteration and the loop condition (`peek() !=
        // Some('>')`) stays true forever (`None != Some('>')`), hanging.
        while chars.peek() != Some(&'>') && chars.peek().is_some() {
            // Read up to (not consuming) the ':' that starts the bounds —
            // `take_while` would consume the ':' along with the name
            // (the first element for which its predicate is false is still
            // pulled from the underlying iterator, just not yielded),
            // desyncing every subsequent bounds check and dropping the rest
            // of the signature (see `parse_class_signature`'s identical fix).
            let mut name = String::new();
            while let Some(&c) = chars.peek() {
                if c == ':' {
                    break;
                }
                name.push(c);
                chars.next();
            }
            // ClassBound: ':' then an optional field type (empty when a type
            // variable has only interface bounds, e.g. `T::Ljava/lang/Runnable;`).
            // InterfaceBound*: each introduced by a further ':'. Mirrors
            // `parse_class_signature`'s identical structure — an earlier
            // version looped on "peek isn't '>' or end" alone, so once this
            // type parameter's own bound(s) were consumed, it kept trying to
            // parse the *next* type parameter's name (`R` in `<A:...;R:...;>`)
            // as if it were another bound, which isn't a valid
            // `FieldTypeSignature` discriminant and failed the whole method
            // signature. This silently discarded every type-parameter,
            // parameter, and return-type detail for any bytecode generic
            // method declaring two or more of its own type parameters
            // (`<A,R> R collect(Collector<? super T,A,R> collector)`, an
            // ordinary JDK generic method), falling back to the fully erased
            // descriptor instead.
            let mut bounds = Vec::new();
            if chars.peek() == Some(&':') {
                chars.next();
                if !matches!(chars.peek(), Some(&':') | Some(&'>') | None) {
                    bounds.push(parse_type_signature(&mut chars, 0)?);
                }
                while chars.peek() == Some(&':') {
                    chars.next();
                    bounds.push(parse_type_signature(&mut chars, 0)?);
                }
            }
            type_params.push(TypeParam {
                name: SmolStr::from(name),
                bounds,
            });
        }
        if chars.peek() == Some(&'>') {
            chars.next();
        }
    }

    if chars.peek() != Some(&'(') {
        return Err(SignatureError::InvalidSignature(format!(
            "expected '(' in method signature, got: {}",
            sig
        )));
    }
    chars.next();

    let mut param_types = Vec::new();
    while chars.peek() != Some(&')') && chars.peek().is_some() {
        param_types.push(parse_type_signature(&mut chars, 0)?);
    }

    if chars.peek() == Some(&')') {
        chars.next();
    }

    // `parse_type_signature` already handles `V` (void) itself — no need for
    // a separate branch, and no reason to advance `chars` before calling it
    // (an extra unconditional `chars.next()` here previously ate the return
    // type's own leading discriminant character, e.g. the `T` of a type-
    // variable return like `TE;`, before `parse_type_signature` ever saw it).
    let return_type = match chars.peek() {
        Some(_) => Some(parse_type_signature(&mut chars, 0)?),
        None => None,
    };

    let mut throws = Vec::new();
    while chars.peek().is_some() {
        if chars.peek() == Some(&'^') {
            chars.next();
            let t = parse_type_signature(&mut chars, 0)?;
            throws.push(t);
        } else {
            break;
        }
    }

    Ok((type_params, param_types, return_type, throws))
}

pub fn parse_field_signature(sig: &str) -> Result<TypeRef, SignatureError> {
    let mut chars = sig.chars().peekable();
    parse_type_signature(&mut chars, 0)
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
/// wildcard (`*` unbounded, `+`/`-` bounded); empty when none follow. They
/// belong to a type `depth` types deep.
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
                let bound = parse_type_signature(chars, depth + 1)?;
                args.push(TypeArg::Wildcard { bound: Some(bound) });
            }
            Some(&'-') => {
                chars.next();
                let bound = parse_type_signature(chars, depth + 1)?;
                args.push(TypeArg::SuperWildcard { bound });
            }
            _ => args.push(TypeArg::Type(parse_type_signature(chars, depth + 1)?)),
        }
    }
    if chars.peek() == Some(&'>') {
        chars.next();
    }
    Ok(args)
}

/// Reads a type `depth` types deep in its signature.
fn parse_type_signature(
    chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
    depth: usize,
) -> Result<TypeRef, SignatureError> {
    if depth > MAX_NESTING {
        return Err(too_deep());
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
            let mut args = parse_type_arguments(chars, depth)?;
            let mut outer: Option<TypeRef> = None;
            // The enclosing types, each of which holds the one before it.
            let mut enclosing_types = 0;
            loop {
                match chars.next() {
                    Some(';') => break,
                    Some('.') => {
                        let enclosing = class_name.replace('/', ".");
                        outer = match (outer.take(), args.is_empty()) {
                            (None, true) => None,
                            (enclosing_outer, _) => Some(TypeRef::inner(
                                enclosing,
                                std::mem::take(&mut args),
                                enclosing_outer,
                            )),
                        };
                        class_name.push('$');
                        class_name.push_str(&read_class_segment(chars));
                        enclosing_types += 1;
                        if enclosing_types > MAX_NESTING {
                            return Err(too_deep());
                        }
                        args = parse_type_arguments(chars, depth + enclosing_types)?;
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
                dims = dims.checked_add(1).ok_or_else(|| {
                    SignatureError::InvalidSignature("an array has over 255 dimensions".into())
                })?;
            }
            let inner = parse_type_signature(chars, depth + 1)?;
            Ok(TypeRef::array(inner, dims))
        }
        // TypeVariableSignature: `T` Identifier `;`, a reference to a
        // declared type parameter (`TE;` for `E`), distinct from a
        // ClassTypeSignature (`L...;`).
        'T' => {
            let name: String = chars.by_ref().take_while(|c| *c != ';').collect();
            Ok(TypeRef::TypeVariable(name.into()))
        }
        '*' => Ok(TypeRef::simple("java.lang.Object")),
        '+' => {
            let inner = parse_type_signature(chars, depth + 1)?;
            Ok(TypeRef::simple(inner.display_name()))
        }
        '-' => {
            let inner = parse_type_signature(chars, depth + 1)?;
            Ok(TypeRef::simple(inner.display_name()))
        }
        _ => Err(SignatureError::UnknownTypeChar(c)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let parsed = parse_type_signature(&mut chars, 0).unwrap();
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
        let result = parse_field_signature("V");
        assert!(result.is_ok());
    }

    #[test]
    fn parse_object_signature_returns_class_ref() {
        let result = parse_field_signature("Ljava/lang/Object;");
        assert!(result.is_ok());
        assert_eq!(result.unwrap().display_name(), "java.lang.Object");
    }

    #[test]
    fn parse_array_signature_returns_array_type() {
        let result = parse_field_signature("[[ILjava/lang/String;");
        assert!(result.is_ok());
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
    fn parse_class_signature_with_type_variable_argument_preserves_it() {
        // Regression test: a class type signature's `<...>` type-argument
        // list used to be entirely skipped (only the erased base name was
        // kept) — `Ljava/lang/Class<TT;>;` (the parameter type of Mockito's
        // `<T> T mock(Class<T> classToMock)`, or `java.sql.Wrapper`'s
        // `<T> T unwrap(Class<T> iface)`) lost its own `T`, so nothing was
        // left to bind the call's actual type argument against, and the
        // resolved return type fell back to `Object`.
        let result = parse_field_signature("Ljava/lang/Class<TT;>;").unwrap();
        match result {
            TypeRef::Generic { base, args, .. } => {
                assert_eq!(base, "java.lang.Class");
                assert_eq!(args.len(), 1);
                assert!(matches!(&args[0], TypeArg::Type(t) if t.display_name() == "T"));
            }
            other => panic!("expected TypeRef::Generic, got {other:?}"),
        }
    }

    #[test]
    fn parse_class_signature_with_wildcard_argument() {
        let result = parse_field_signature("Ljava/util/List<*>;").unwrap();
        match result {
            TypeRef::Generic { args, .. } => {
                assert_eq!(args.len(), 1);
                assert!(matches!(&args[0], TypeArg::Wildcard { bound: None }));
            }
            other => panic!("expected TypeRef::Generic, got {other:?}"),
        }
    }

    #[test]
    fn parse_class_signature_with_nested_class_type_argument() {
        // A nested class inside a generic signature's type argument
        // (`Collector$MetricFamilySamples`, io.prometheus.client's real
        // shape) keeps its binary `$` separator here — `stub_type_ref_to_def_type_ref`
        // (vlie-def) is responsible for splitting it into a proper nested
        // reference so it resolves to the same `TypeId` a dotted source
        // reference to the same class would.
        let result = parse_field_signature(
            "Ljava/util/Enumeration<Lio/prometheus/client/Collector$MetricFamilySamples;>;",
        )
        .unwrap();
        match result {
            TypeRef::Generic { base, args, .. } => {
                assert_eq!(base, "java.util.Enumeration");
                assert_eq!(args.len(), 1);
                assert!(matches!(&args[0], TypeArg::Type(t)
                    if t.display_name() == "io.prometheus.client.Collector$MetricFamilySamples"));
            }
            other => panic!("expected TypeRef::Generic, got {other:?}"),
        }
    }

    /// An array parameter ends at its element type, so the next array
    /// parameter's `[` is its own dimension, as in jakarta.validation's
    /// `validateConstructorParameters(Constructor<? extends T>, Object[],
    /// Class<?>...)`.
    #[test]
    fn parse_method_signature_with_consecutive_array_params() {
        let (_, params, _, _) =
            parse_method_signature("([Ljava/lang/Object;[Ljava/lang/Class<*>;[[I)V").unwrap();
        assert_eq!(params.len(), 3);
        assert_eq!(
            params[0],
            TypeRef::array(TypeRef::simple("java.lang.Object"), 1)
        );
        assert_eq!(
            params[1],
            TypeRef::array(
                TypeRef::inner(
                    "java.lang.Class".to_string(),
                    vec![TypeArg::Wildcard { bound: None }],
                    None
                ),
                1
            )
        );
        assert_eq!(params[2], TypeRef::array(TypeRef::simple("int"), 2));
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
    fn parse_method_signature_with_bounded_type_param_and_type_variable_return() {
        // Regression test for two compounding bugs, both only ever exercised
        // by a *non-void*, bounded generic method signature (the only
        // previous test here used `(II)V`, an unbounded, void-returning
        // shape that happened to sidestep both):
        //
        // 1. The type-parameter name was read with `take_while(|c| *c !=
        //    ':')`, which also *consumes* the terminating `:` (the first
        //    element failing the predicate is still pulled from the
        //    iterator, just not yielded) — every bounded type parameter
        //    desynced the parser and the rest of the signature failed to
        //    parse (`InvalidSignature`), falling back to the erasure-only
        //    descriptor.
        // 2. The non-`void` return type branch advanced `chars` by one
        //    *before* calling `parse_type_signature`, eating the return
        //    type's own leading discriminant character (here `T`, from the
        //    type-variable reference `TT;`).
        //
        // This is exactly Mockito's `<T> T verify(T mock)`, whose signature
        // is `<T:Ljava/lang/Object;>(TT;)TT;`.
        let result = parse_method_signature("<T:Ljava/lang/Object;>(TT;)TT;");
        let (type_params, param_types, return_type, _throws) =
            result.expect("a bounded generic method signature must parse");
        assert_eq!(type_params.len(), 1);
        assert_eq!(type_params[0].name, "T");
        assert_eq!(type_params[0].bounds.len(), 1);
        assert_eq!(type_params[0].bounds[0].display_name(), "java.lang.Object");
        assert_eq!(param_types.len(), 1);
        assert_eq!(param_types[0].display_name(), "T");
        assert_eq!(return_type.map(|r| r.display_name()).as_deref(), Some("T"));
    }

    #[test]
    fn parse_method_signature_with_two_bounded_type_params() {
        // Regression test: unlike `parse_class_signature`, whose type-param
        // loop only parses another bound when the next char is actually `:`
        // (see `parse_class_signature_multiple_type_params`, which already
        // covered this for class signatures), `parse_method_signature`'s own
        // (separately implemented) loop looped again unconditionally once
        // `chars.peek()` wasn't `>` or end — so after parsing the *first*
        // type parameter's one class bound, it tried to parse the *second*
        // type parameter's own name (`R`) as if it were another bound of the
        // first, which isn't a valid field-type-signature discriminant and
        // failed the whole method signature with `UnknownTypeChar('R')`. This
        // silently discarded every type-parameter, parameter, and
        // return-type detail for any bytecode generic method declaring two or
        // more of its own type parameters, falling back to the fully erased
        // descriptor — exactly `java.util.stream.Stream`'s `<A,R> R
        // collect(Collector<? super T,A,R> collector)`.
        let sig = "<A:Ljava/lang/Object;R:Ljava/lang/Object;>(Ljava/util/stream/Collector<-TT;TA;TR;>;)TR;";
        let (type_params, param_types, return_type, _throws) =
            parse_method_signature(sig).expect("a two-type-param method signature must parse");
        let names: Vec<&str> = type_params.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["A", "R"]);
        assert_eq!(param_types.len(), 1);
        match &param_types[0] {
            TypeRef::Generic { base, args, .. } => {
                assert_eq!(base, "java.util.stream.Collector");
                assert_eq!(args.len(), 3);
                assert!(matches!(&args[0], TypeArg::SuperWildcard { bound: t }
                    if t.display_name() == "T"));
                assert!(matches!(&args[1], TypeArg::Type(t) if t.display_name() == "A"));
                assert!(matches!(&args[2], TypeArg::Type(t) if t.display_name() == "R"));
            }
            other => panic!("expected TypeRef::Generic, got {other:?}"),
        }
        assert_eq!(return_type.map(|r| r.display_name()).as_deref(), Some("R"));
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

    #[test]
    fn parse_class_signature_multiple_type_params() {
        // `java.util.function.BiFunction<T,U,R>` — three type parameters, each
        // with a `java.lang.Object` class bound. A previous parser consumed the
        // `:` name/bound separator with `take_while`, desyncing the stream so it
        // returned `Err` (and every generic classpath type looked non-generic,
        // wrongly triggering J09005 `TypeDoesNotTakeParameters`).
        let sig =
            "<T:Ljava/lang/Object;U:Ljava/lang/Object;R:Ljava/lang/Object;>Ljava/lang/Object;";
        let (type_params, superclass, _) = parse_class_signature(sig).expect("must parse");
        let names: Vec<&str> = type_params.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["T", "U", "R"]);
        assert!(superclass.is_some());
    }

    #[test]
    fn parse_class_signature_bounded_and_interface_bounds() {
        // `<T:LFoo;:LBar;>` — a class bound plus an interface bound on one param.
        let (type_params, _, _) =
            parse_class_signature("<T:LFoo;:LBar;>Ljava/lang/Object;").expect("must parse");
        assert_eq!(type_params.len(), 1);
        assert_eq!(type_params[0].name.as_str(), "T");
        assert_eq!(type_params[0].bounds.len(), 2);
    }

    #[test]
    fn parse_class_signature_with_generic_interface() {
        // `java.util.List<E>` — its superinterface `Collection<E>` carries a type
        // argument whose `;` must not terminate the enclosing class name early.
        let sig = "<E:Ljava/lang/Object;>Ljava/lang/Object;Ljava/util/Collection<TE;>;";
        let (type_params, _, interfaces) = parse_class_signature(sig).expect("must parse");
        assert_eq!(
            type_params
                .iter()
                .map(|t| t.name.as_str())
                .collect::<Vec<_>>(),
            ["E"]
        );
        assert_eq!(interfaces.len(), 1);
        // The type argument (`E`, the class's own type variable) is preserved,
        // not discarded — see `parse_type_signature`'s `TypeRef::Generic` case.
        assert_eq!(interfaces[0].display_name(), "java.util.Collection<E>");
    }

    /// Regression test: the F-bounded builder-pattern shape (Prometheus's
    /// `Summary$Builder extends SimpleCollector$Builder<Summary$Builder,
    /// Summary>` — a subclass with *no* type parameters of its own,
    /// supplying concrete/self-referencing type arguments to its generic
    /// superclass) must preserve the superclass's own type arguments, not
    /// just its erased base name. Without this, every inherited fluent
    /// builder method's return type substituted to nothing and poisoned the
    /// whole call chain.
    #[test]
    fn parse_class_signature_with_f_bounded_builder_superclass() {
        let sig = "Lio/prometheus/client/SimpleCollector$Builder<Lio/prometheus/client/Summary$Builder;Lio/prometheus/client/Summary;>;";
        let (type_params, superclass, _) = parse_class_signature(sig).expect("must parse");
        assert!(type_params.is_empty());
        let superclass = superclass.expect("must have a superclass");
        assert_eq!(
            superclass.display_name(),
            "io.prometheus.client.SimpleCollector$Builder<io.prometheus.client.Summary$Builder, io.prometheus.client.Summary>"
        );
    }

    #[test]
    fn parse_field_signature_returns_type_ref() {
        let result = parse_field_signature("Ljava/util/List<Ljava/lang/String;>;");
        assert!(result.is_ok());
    }
}
