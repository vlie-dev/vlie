// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_binary_declarations::{TypeArg, TypeRef};
use vlie_class_file::signature::*;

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
