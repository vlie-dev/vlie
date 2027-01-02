// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java types, type parameters and the helpers other crates read them by.

use vlie_item_tree::{
    PrimitiveType, TypeRef, java_array_of, java_dimensions, java_named_type, java_type_arg_list,
    java_type_params, java_type_ref, java_variable_arity, primitive_from_name,
};
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::Nullability;

use super::{class, field_type, full_root, list, node, root, ty, type_params};

#[track_caller]
fn check(cases: &[(&str, &str)]) {
    for (written, expected) in cases {
        assert_eq!(ty(&field_type(written)), *expected, "{written}");
    }
}

#[test]
fn a_type_keeps_what_is_written() {
    check(&[
        ("int", "int"),
        ("String", "String"),
        ("java.lang.String", "java.lang.String"),
        ("List<String>", "List<String>"),
        ("java.util.Map<K, List<V>>", "java.util.Map<K, List<V>>"),
        ("int[]", "[int]"),
        ("String[][]", "[[String]]"),
        ("List<int[]>", "List<[int]>"),
        ("List<String[]>[]", "[List<[String]>]"),
        ("java . /* c */ util\n.List", "java.util.List"),
    ]);
}

#[test]
fn each_primitive_keyword_is_its_type() {
    for (name, expected) in [
        ("boolean", PrimitiveType::Boolean),
        ("byte", PrimitiveType::Byte),
        ("short", PrimitiveType::Short),
        ("int", PrimitiveType::Int),
        ("long", PrimitiveType::Long),
        ("float", PrimitiveType::Float),
        ("double", PrimitiveType::Double),
        ("char", PrimitiveType::Char),
    ] {
        assert_eq!(field_type(name), TypeRef::Primitive(expected), "{name}");
        assert_eq!(primitive_from_name(name), Some(expected), "{name}");
    }
    assert_eq!(primitive_from_name("void"), Some(PrimitiveType::Void));
    for name in ["Int", "integer", "", "int ", "String"] {
        assert_eq!(primitive_from_name(name), None, "{name:?}");
    }
}

#[test]
fn a_comment_before_a_primitive_type_is_no_part_of_it() {
    super::check_members(&[(
        "interface I { /** doc */ boolean a(); /* c */ int b(); // d\n long c(); }",
        &[
            "public abstract boolean a()",
            "public abstract int b()",
            "public abstract long c()",
        ],
    )]);
}

#[test]
fn a_wildcard_keeps_its_bound() {
    check(&[
        ("List<?>", "List<?>"),
        ("List<? extends Number>", "List<? extends Number>"),
        ("List<? super Integer>", "List<? super Integer>"),
        ("List<? extends int[]>", "List<? extends [int]>"),
        (
            "Map<?, ? super List<? extends T>>",
            "Map<?, ? super List<? extends T>>",
        ),
        ("List<@A ?>", "List<@A ?>"),
        ("List<@A ? extends @B T>", "List<@A ? extends @B T>"),
        // Below Java 10 a class can be named `var`.
        ("List<? extends var>", "List<? extends var>"),
        ("List<? super var>", "List<? super var>"),
        // A bound that isn't written bounds nothing.
        ("List<? extends>", "List<?>"),
    ]);
}

#[test]
fn a_type_argument_stays_with_its_own_class() {
    check(&[
        ("Outer<String>.Inner", "Outer<String>.Inner"),
        ("Outer.Inner<String>", "Outer.Inner<String>"),
        ("Outer<A>.Inner<B>", "Outer<A>.Inner<B>"),
        ("p.Outer<A>.Mid.Inner<B, C>", "p.Outer<A>.Mid.Inner<B, C>"),
    ]);
    let TypeRef::Named { qualifier_args, .. } = field_type("p.Outer.Inner<A>") else {
        panic!("a class type");
    };
    assert!(
        qualifier_args.is_empty(),
        "a qualifier without arguments takes no room: {qualifier_args:?}"
    );
}

#[test]
fn a_type_annotation_stands_on_the_class_it_precedes() {
    // JLS 9.7.4. `^1` is the class one outward of the type.
    check(&[
        ("java.util.@A List", "@A java.util.List"),
        ("List<@A String>", "List<@A String>"),
        ("List<@A @p.B String>", "List<@A @p.B String>"),
        ("List<@A int[]>", "List<[@A int]>"),
        ("Outer.@A Inner", "@A Outer.Inner"),
        ("p.@A Outer.Inner", "@A^1 p.Outer.Inner"),
        ("p.@A Outer.@B Inner", "@A^1 @B p.Outer.Inner"),
        ("p.@A Outer<X>.Mid.@B Inner", "@A^2 @B p.Outer<X>.Mid.Inner"),
        ("List<p.@A X>[]", "[List<@A p.X>]"),
    ]);
}

#[test]
fn an_annotation_on_brackets_stands_on_that_array() {
    check(&[
        ("int @A []", "@A [int]"),
        ("int @A [] @B []", "@A [@B [int]]"),
        ("int [] @B []", "[@B [int]]"),
        ("int @A @B [][]", "@A @B [[int]]"),
        ("java.util.@C List<X> @A []", "@A [@C java.util.List<X>]"),
    ]);
}

#[test]
fn a_declarations_annotation_is_not_its_types() {
    let text = "class C { @A String f; @A java.util.@B List g; }";
    super::check_members(&[(text, &["@A String f", "@A @B java.util.List g"])]);
}

#[test]
fn a_java_type_states_no_nullability() {
    for written in ["String", "String[]", "var"] {
        let (TypeRef::Named { nullable, .. } | TypeRef::Array { nullable, .. }) =
            field_type(written)
        else {
            panic!("a class or array type");
        };
        assert_eq!(nullable, Nullability::Unknown, "{written}");
    }
}

#[test]
fn var_is_kept_as_the_name_written() {
    check(&[
        ("var", "var"),
        ("var[]", "[var]"),
        ("var<String>", "var<String>"),
        ("List<var>", "List<var>"),
        ("p.var", "p.var"),
    ]);
    assert!(field_type("var").is_var());
    assert!(!field_type("p.var").is_var());
}

#[test]
fn an_argument_that_cannot_be_read_is_left_out() {
    check(&[
        ("List<>", "List"),
        ("Map<String, >", "Map<String>"),
        ("Map<@A, String>", "Map<String>"),
    ]);
}

#[test]
fn a_type_parameter_keeps_its_bounds_and_annotations() {
    for (written, expected) in [
        ("<T>", "<T>"),
        ("<T, U>", "<T, U>"),
        ("<T extends A>", "<T extends A>"),
        ("<T extends A & p.B<T> & C>", "<T extends A & p.B<T> & C>"),
        ("<@A @B T extends @C D>", "<@A @B T extends @C D>"),
        ("<T extends Object & @A B>", "<T extends Object & @A B>"),
        // Below Java 10 a class can be named `var`.
        ("<T extends var>", "<T extends var>"),
        ("<T extends A & var>", "<T extends A & var>"),
        ("<T extends int[]>", "<T extends [int]>"),
        ("<T extends >", "<T>"),
        ("<int>", "<>"),
        ("<@A>", "<@A>"),
        ("<T, , U>", "<T, , U>"),
    ] {
        let params = class(&format!("class C{written} {{}}")).type_params;
        assert_eq!(type_params(&params), expected, "{written}");
        assert!(params.iter().all(|p| !p.is_reified), "{written}");
    }
}

#[test]
fn two_bounds_are_one_intersection() {
    let params = class("class C<T extends A & B, U extends A, V> {}").type_params;
    let bounds: Vec<usize> = params.iter().map(|p| p.bounds.len()).collect();
    assert_eq!(bounds, [1, 1, 0]);
    assert!(matches!(&params[0].bounds[0], TypeRef::Intersection(both) if both.len() == 2));
}

#[test]
fn type_parameters_come_only_from_their_list() {
    let root = root("class C<T> {}");
    let params = node(&root, SyntaxKind::TYPE_PARAM_LIST);
    assert_eq!(java_type_params(&params).len(), 1);
    let class = node(&root, SyntaxKind::CLASS_DECL);
    assert!(java_type_params(&class).is_empty());
}

#[test]
fn a_type_argument_list_gives_each_type() {
    let root = root("class C { Map<String, ? extends int[]> f; }");
    let arguments = node(&root, SyntaxKind::TYPE_ARG_LIST);
    assert_eq!(
        list(&java_type_arg_list(&arguments)),
        "String, ? extends [int]"
    );
}

#[test]
fn a_node_that_is_no_type_is_an_error_type() {
    let root = root("class C { }");
    let class = node(&root, SyntaxKind::CLASS_DECL);
    assert_eq!(java_type_ref(&class), TypeRef::Error);
}

/// The initializer of `Object f = written;`, parsed in full.
fn expression(written: &str) -> SyntaxNode {
    let root = full_root(&format!("class C {{ Object f = {written}; }}"));
    node(&root, SyntaxKind::DECLARATOR)
        .children()
        .last()
        .expect("an initializer")
}

#[test]
fn an_expression_shaped_name_gives_the_type_it_spells() {
    for (written, expected) in [
        ("Foo", Some("Foo")),
        ("a.b.Foo", Some("a.b.Foo")),
        ("1", None),
        ("this", None),
    ] {
        let found = java_named_type(&expression(written));
        assert_eq!(found.as_ref().map(ty).as_deref(), expected, "{written}");
    }
}

#[test]
fn an_array_constructor_reference_names_its_array_type() {
    for (written, expected) in [
        ("Foo[]::new", "[Foo]"),
        ("a.b.Foo[]::new", "[a.b.Foo]"),
        ("a.b.Foo[][]::new", "[[a.b.Foo]]"),
        ("a.b.Foo<X>[]::new", "[a.b.Foo<X>]"),
        ("int[]::new", "[int]"),
    ] {
        let array = node(&expression(written), SyntaxKind::ARRAY_TYPE);
        assert_eq!(ty(&java_type_ref(&array)), expected, "{written}");
    }
}

#[test]
fn dimensions_are_the_outermost_first() {
    let root = root("class C { int f @A [] [] @B @C []; }");
    let written = node(&root, SyntaxKind::DIMENSIONS);
    let dimensions = java_dimensions(written.children_with_tokens());
    let annotations: Vec<usize> = dimensions.iter().map(|d| d.len()).collect();
    assert_eq!(annotations, [1, 0, 2]);
    let int = TypeRef::Primitive(PrimitiveType::Int);
    assert_eq!(
        ty(&java_array_of(int.clone(), &dimensions)),
        "@A [[@B @C [int]]]"
    );
    assert_eq!(java_array_of(int.clone(), &[]), int, "no dimension");
}

#[test]
fn only_an_ellipsis_makes_a_parameter_variable_arity() {
    let int = TypeRef::Primitive(PrimitiveType::Int);
    for (written, expected) in [
        ("int... a", Some("[int]")),
        ("int @A ... a", Some("@A [int]")),
        ("int a", None),
        ("int[] a", None),
        ("int a[]", None),
    ] {
        let root = root(&format!("class C {{ void m({written}) {{}} }}"));
        let parameter = node(&root, SyntaxKind::PARAM);
        let found = java_variable_arity(&int, &parameter);
        assert_eq!(found.as_ref().map(ty).as_deref(), expected, "{written}");
    }
}
