// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What an unresolved type reference answers about itself.

use proptest::prelude::*;
use vlie_core::Language;
use vlie_declarations_kotlin::expand_type_alias;
use vlie_item_tree::item_tree::Nullability::{self, NotNull, Nullable, Unknown};
use vlie_item_tree::{Annotation, Item, Name, PrimitiveType, TypeRef, WildcardBound};
use vlie_salsa::TestDb;

use super::{names, simple, tree_of};

fn annotated(outward: u32, inner: TypeRef) -> TypeRef {
    TypeRef::Annotated {
        annotations: Box::new([Annotation {
            name: Name::new("A"),
            qualifier: None,
            arguments: Box::default(),
            use_site: None,
        }]),
        outward,
        inner: Box::new(inner),
    }
}

fn array(element: TypeRef, nullable: Nullability) -> TypeRef {
    TypeRef::Array {
        element: Box::new(element),
        nullable,
    }
}

fn function(params: &[&str], ret: &str, nullable: Nullability) -> TypeRef {
    TypeRef::Function {
        context: Box::default(),
        receiver: None,
        params: params.iter().map(|name| simple(name, NotNull)).collect(),
        ret: Box::new(simple(ret, NotNull)),
        suspend: false,
        nullable,
    }
}

fn variable(nullable: Nullability) -> TypeRef {
    TypeRef::TypeVariable {
        name: Name::new("T"),
        nullable,
    }
}

/// The type the parameter `p` of `text`'s first function declares.
fn written(text: &str) -> TypeRef {
    let tree = tree_of(&format!("fun <T> f(p: {text}) {{}}"), Language::Kotlin);
    let Item::Function(function) = &tree.items[0] else {
        panic!("no function: {text}");
    };
    function.params[0].type_ref.clone()
}

/// kotlinc reads `List<T?>` with `T & Any` for `T` as `List<T?>`, and accepts
/// `null` as its element.
#[test]
fn a_nullable_use_makes_every_kind_of_type_nullable() {
    let int = TypeRef::Primitive(PrimitiveType::Int);
    for (ty, expected) in [
        (simple("A", NotNull), simple("A", Nullable)),
        (simple("A", Unknown), simple("A", Nullable)),
        (
            function(&["A"], "R", NotNull),
            function(&["A"], "R", Nullable),
        ),
        (array(int.clone(), NotNull), array(int.clone(), Nullable)),
        (variable(Unknown), variable(Nullable)),
        (
            TypeRef::DefinitelyNonNull(Box::new(simple("T", NotNull))),
            simple("T", Nullable),
        ),
        (
            annotated(
                0,
                TypeRef::DefinitelyNonNull(Box::new(annotated(1, simple("T", NotNull)))),
            ),
            annotated(0, annotated(1, simple("T", Nullable))),
        ),
        // A primitive, an intersection and an error have no nullable form.
        (int.clone(), int),
        (
            TypeRef::Intersection(Box::new([simple("A", NotNull)])),
            TypeRef::Intersection(Box::new([simple("A", NotNull)])),
        ),
        (TypeRef::Error, TypeRef::Error),
    ] {
        assert_eq!(ty.clone().or_nullable(Nullable), expected, "{ty:?}");
        for other in [NotNull, Unknown] {
            assert_eq!(ty.clone().or_nullable(other), ty, "{other:?}: {ty:?}");
        }
    }
}

/// `L<T & Any>` is `List<T?>` in kotlinc: the alias's own `?` wins over the
/// argument's `& Any`.
#[test]
fn an_alias_makes_a_definitely_non_null_argument_nullable() {
    let mut db = TestDb::new();
    let (_, file) = db.add_kotlin("package p\nclass Box<T>\ntypealias L<T> = Box<T?>\n");
    db.seal_workspace();
    for (argument, expected) in [
        ("T & Any", simple("T", Nullable)),
        ("T", simple("T", Nullable)),
    ] {
        let expanded = expand_type_alias(db.db(), file, &written(&format!("L<{argument}>")));
        let Some(TypeRef::Named {
            name, type_args, ..
        }) = expanded
        else {
            panic!("{argument}: {expanded:?}");
        };
        assert_eq!(name.as_str(), "Box", "{argument}");
        assert_eq!(&*type_args, [expected], "{argument}");
    }
}

/// kotlinc 2.4.20 rejects `(T & Any)?`, and the parameter stays `T & Any`: it
/// reports no mismatch where the value goes to one.
#[test]
fn a_written_question_mark_leaves_a_definitely_non_null_type_alone() {
    let expected = TypeRef::DefinitelyNonNull(Box::new(simple("T", NotNull)));
    assert_eq!(written("(T & Any)?"), expected);
    assert_eq!(written("T & Any"), expected);
    assert_eq!(written("(T)?"), simple("T", Nullable));
}

#[test]
fn annotations_hide_neither_a_type_nor_an_arrays_element() {
    let int = TypeRef::Primitive(PrimitiveType::Int);
    let plain = simple("A", NotNull);
    let nested = array(
        annotated(0, array(annotated(0, int.clone()), Unknown)),
        Unknown,
    );
    let list = written("List<A>");
    for (ty, unannotated, element) in [
        (plain.clone(), plain.clone(), plain.clone()),
        (
            annotated(1, annotated(0, plain.clone())),
            plain.clone(),
            plain,
        ),
        (
            annotated(0, array(array(int.clone(), Unknown), Unknown)),
            array(array(int.clone(), Unknown), Unknown),
            int.clone(),
        ),
        (nested.clone(), nested, int),
        // The argument of a list isn't the element of an array.
        (list.clone(), list.clone(), list),
    ] {
        assert_eq!(ty.unannotated(), &unannotated, "{ty:?}");
        assert_eq!(ty.innermost_element(), &element, "{ty:?}");
    }
}

#[test]
fn a_change_beneath_annotations_keeps_them() {
    let mut ty = annotated(1, annotated(0, simple("A", NotNull)));
    *ty.unannotated_mut() = simple("B", Unknown);
    assert_eq!(ty, annotated(1, annotated(0, simple("B", Unknown))));
    let mut bare = simple("A", NotNull);
    *bare.unannotated_mut() = TypeRef::Error;
    assert_eq!(bare, TypeRef::Error);
}

/// The Kotlin specification gives a function type the class `FunctionN` of
/// its context, receiver and value parameters, and `SuspendFunctionN` when it
/// suspends.
#[test]
fn a_function_type_applies_its_function_class() {
    for (text, class, arguments, nullable) in [
        ("() -> R", "kotlin.Function0", &["R"][..], NotNull),
        ("(A, B) -> R", "kotlin.Function2", &["A", "B", "R"], NotNull),
        ("A.(B) -> R", "kotlin.Function2", &["A", "B", "R"], NotNull),
        ("((A) -> R)?", "kotlin.Function1", &["A", "R"], Nullable),
        (
            "suspend (A) -> R",
            "kotlin.coroutines.SuspendFunction1",
            &["A", "R"],
            NotNull,
        ),
        (
            "context(C) A.(B) -> R",
            "kotlin.Function3",
            &["C", "A", "B", "R"],
            NotNull,
        ),
        ("@A (A) -> R", "kotlin.Function1", &["A", "R"], NotNull),
    ] {
        let (package, name) = class.rsplit_once('.').unwrap();
        let expected = TypeRef::Named {
            qualifier: names(&package.split('.').collect::<Vec<_>>()),
            name: Name::new(name),
            type_args: arguments.iter().map(|name| simple(name, NotNull)).collect(),
            qualifier_args: Box::default(),
            nullable,
        };
        assert_eq!(written(text).function_class(), Some(expected), "{text}");
    }
    for text in ["Function1<A, R>", "T & Any", "A?"] {
        assert_eq!(written(text).function_class(), None, "{text}");
    }
}

/// JLS 14.4.1: only the lone name `var` asks for inference.
#[test]
fn only_the_lone_name_var_asks_for_inference() {
    let var = || TypeRef::named([], Name::new("var"));
    assert!(var().is_var());
    assert!(annotated(0, var()).is_var());
    for (case, ty) in [
        ("another name", TypeRef::named([], Name::new("Var"))),
        ("qualified", TypeRef::named(names(&["p"]), Name::new("var"))),
        ("an array of it", array(var(), Unknown)),
        (
            "with arguments",
            TypeRef::Named {
                qualifier: Box::default(),
                name: Name::new("var"),
                type_args: Box::new([TypeRef::Error]),
                qualifier_args: Box::default(),
                nullable: Unknown,
            },
        ),
        ("a type variable", variable(Unknown)),
    ] {
        assert!(!ty.is_var(), "{case}");
    }
}

/// The qualifier of a written name is the type that writing the qualifier
/// alone gives, down to where its arguments stand.
#[test]
fn a_qualifier_reads_as_the_type_it_writes() {
    for (text, qualifier) in [
        ("Out.In", "Out"),
        ("Out<String>.In", "Out<String>"),
        ("p.Out<String>.In<Int>", "p.Out<String>"),
        ("Out<String>.Mid.In", "Out<String>.Mid"),
        ("p.q.Out.In<Int>", "p.q.Out"),
    ] {
        let expected = written(qualifier);
        assert_eq!(
            written(text).qualifier_type_ref().as_ref(),
            Some(&expected),
            "{text}"
        );
        assert_eq!(
            annotated(0, written(text)).qualifier_type_ref(),
            Some(expected),
            "{text}"
        );
    }
    for text in ["In", "In<Int>", "(A) -> R"] {
        assert_eq!(written(text).qualifier_type_ref(), None, "{text}");
    }
}

fn nullability() -> impl Strategy<Value = Nullability> {
    prop::sample::select(vec![NotNull, Nullable, Unknown])
}

/// Any type reference, nested up to four levels.
pub(super) fn any_type_ref() -> impl Strategy<Value = TypeRef> {
    let leaf = prop_oneof![
        ("[A-Z][a-z]{0,30}", nullability()).prop_map(|(name, nullable)| simple(&name, nullable)),
        nullability().prop_map(variable),
        Just(TypeRef::Primitive(PrimitiveType::Long)),
        Just(TypeRef::Wildcard { bound: None }),
        Just(TypeRef::Error),
    ];
    leaf.prop_recursive(4, 32, 3, |inner| {
        let list = || prop::collection::vec(inner.clone(), 0..3);
        prop_oneof![
            (list(), list(), nullability()).prop_map(|(args, outer, nullable)| TypeRef::Named {
                qualifier: names(&["p", "Out"]),
                name: Name::new("In"),
                type_args: args.into(),
                qualifier_args: Box::new([Box::default(), outer.into()]),
                nullable,
            }),
            (inner.clone(), nullability()).prop_map(|(element, nullable)| array(element, nullable)),
            (
                list(),
                prop::option::of(inner.clone()),
                list(),
                inner.clone(),
                any::<bool>(),
                nullability()
            )
                .prop_map(|(context, receiver, params, ret, suspend, nullable)| {
                    TypeRef::Function {
                        context: context.into(),
                        receiver: receiver.map(Box::new),
                        params: params.into(),
                        ret: Box::new(ret),
                        suspend,
                        nullable,
                    }
                }),
            (inner.clone(), any::<bool>()).prop_map(|(ty, upper)| TypeRef::Wildcard {
                bound: Some((
                    if upper {
                        WildcardBound::Extends
                    } else {
                        WildcardBound::Super
                    },
                    Box::new(ty),
                )),
            }),
            inner
                .clone()
                .prop_map(|ty| TypeRef::DefinitelyNonNull(Box::new(ty))),
            (inner.clone(), 0_u32..3).prop_map(|(ty, outward)| annotated(outward, ty)),
            list().prop_map(|parts| TypeRef::Intersection(parts.into())),
        ]
    })
}

proptest! {
    /// A second `?` adds nothing to the first, and annotations stay.
    #[test]
    fn making_a_type_nullable_twice_is_making_it_nullable_once(ty in any_type_ref()) {
        let once = ty.clone().or_nullable(Nullable);
        prop_assert_eq!(&once.clone().or_nullable(Nullable), &once);
        prop_assert!(!matches!(once.unannotated(), TypeRef::DefinitelyNonNull(_)));
        if matches!(ty, TypeRef::Annotated { .. }) {
            let kept = matches!(once, TypeRef::Annotated { .. });
            prop_assert!(kept);
        }
    }

    /// What is beneath the annotations is never an annotated type, and an
    /// innermost element is never an array.
    #[test]
    fn a_type_beneath_annotations_has_none(ty in any_type_ref()) {
        let annotated = matches!(ty.unannotated(), TypeRef::Annotated { .. });
        prop_assert!(!annotated);
        let element = ty.innermost_element();
        let wrapped = matches!(element, TypeRef::Annotated { .. } | TypeRef::Array { .. });
        prop_assert!(!wrapped);
        let mut copy = ty.clone();
        prop_assert_eq!(&*copy.unannotated_mut(), ty.unannotated());
    }
}
