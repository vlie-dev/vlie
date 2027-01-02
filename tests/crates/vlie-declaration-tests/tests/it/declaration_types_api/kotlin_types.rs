// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin metadata types as source-level declaration types.

use vlie_binary_declarations::kotlin_model::{
    KotlinAnnotation, KotlinAnnotationValue, KotlinClassifier, KotlinType, KotlinTypeParameter,
    KotlinTypeProjection, KotlinVariance,
};
use vlie_declaration_types::kotlin_types::{is_suspend_function_type, parameter};
use vlie_declaration_types::{
    TypeParamDecl, decode_function_type_parts, decode_raw_class_id, kotlin_metadata_type_ref,
};
use vlie_item_tree::{Name, TypeRef, Variance, WildcardBound};
use vlie_type_model::Nullability;

use super::class;

fn projected(variance: KotlinVariance, ty: KotlinType) -> KotlinTypeProjection {
    KotlinTypeProjection::Type { variance, ty }
}

fn invariant(name: &str) -> KotlinTypeProjection {
    projected(KotlinVariance::Invariant, KotlinType::class(name))
}

fn applied(name: &str, arguments: Vec<KotlinTypeProjection>) -> KotlinType {
    KotlinType {
        arguments,
        ..KotlinType::class(name)
    }
}

fn classified(classifier: KotlinClassifier) -> KotlinType {
    KotlinType {
        classifier,
        ..KotlinType::class("")
    }
}

fn type_parameter(name: &str) -> KotlinType {
    classified(KotlinClassifier::TypeParameter {
        id: 0,
        name: name.into(),
    })
}

fn annotation(class: &str, arguments: &[(&str, KotlinAnnotationValue)]) -> KotlinAnnotation {
    KotlinAnnotation {
        class: class.into(),
        arguments: arguments
            .iter()
            .map(|(name, value)| ((*name).into(), value.clone()))
            .collect(),
    }
}

fn extension() -> KotlinAnnotation {
    annotation("kotlin.ExtensionFunctionType", &[])
}

fn context_count(value: KotlinAnnotationValue) -> KotlinAnnotation {
    annotation("kotlin.ContextFunctionTypeParams", &[("count", value)])
}

/// The non-null class type `name` without arguments.
fn plain(name: &str) -> TypeRef {
    let path: Vec<&str> = name.split('.').collect();
    class(&path, Vec::new(), Nullability::NotNull)
}

#[test]
fn a_raw_class_id_splits_at_slashes_and_dots_but_not_at_dollars() {
    for (raw, package, classes) in [
        ("A", &[][..], &["A"][..]),
        ("p/A", &["p"], &["A"]),
        ("p/q/A.B", &["p", "q"], &["A", "B"]),
        ("p/Outer$1.Inner$2", &["p"], &["Outer$1", "Inner$2"]),
        ("$", &[], &["$"]),
        // A leading dot marks a local class.
        (".Local$1", &[], &["Local$1"]),
        (".p/A$1", &["p"], &["A$1"]),
        ("//p//A..B.", &["p"], &["A", "B"]),
    ] {
        assert_eq!(
            decode_raw_class_id(raw),
            Some((package.to_vec(), classes.to_vec())),
            "{raw}"
        );
    }
    for raw in ["", ".", "..", "/", "p/", "p/.", ".p/"] {
        assert_eq!(decode_raw_class_id(raw), None, "{raw}");
    }
}

#[test]
fn a_type_states_the_nullability_its_metadata_gives() {
    let boxed = || Some(Box::new(KotlinType::class("kotlin.String")));
    for (nullable, upper_bound, expected) in [
        (false, None, Nullability::NotNull),
        (true, None, Nullability::Nullable),
        // `String!` has a bound of its own and is a platform type.
        (false, boxed(), Nullability::Unknown),
        (true, boxed(), Nullability::Unknown),
    ] {
        let flags = |ty: KotlinType| KotlinType {
            nullable,
            flexible_upper_bound: upper_bound.clone(),
            ..ty
        };
        for (ty, path) in [
            (
                KotlinType::class("kotlin.String"),
                &["kotlin", "String"][..],
            ),
            (type_parameter("T"), &["T"]),
            (
                classified(KotlinClassifier::TypeAlias("p.Alias".into())),
                &["p", "Alias"],
            ),
        ] {
            assert_eq!(
                kotlin_metadata_type_ref(&flags(ty)),
                class(path, Vec::new(), expected),
                "{path:?}, nullable {nullable}"
            );
        }
        let function = flags(applied("kotlin.Function0", vec![invariant("kotlin.Unit")]));
        assert!(
            matches!(
                kotlin_metadata_type_ref(&function),
                TypeRef::Function { nullable, .. } if nullable == expected
            ),
            "{function:?}"
        );
    }
}

#[test]
fn a_type_without_a_name_is_an_error() {
    let with_raw = |raw: &str| KotlinType {
        raw_class_id: Some(Box::new(raw.into())),
        ..KotlinType::class("p.A")
    };
    for ty in [
        classified(KotlinClassifier::Unresolved),
        KotlinType::class(""),
        KotlinType::class("p."),
        type_parameter(""),
        with_raw(""),
        with_raw("p/"),
    ] {
        assert_eq!(kotlin_metadata_type_ref(&ty), TypeRef::Error, "{ty:?}");
    }
    assert_eq!(kotlin_metadata_type_ref(&with_raw("p/A")), plain("p.A"));
}

/// The raw class ID tells `A.B` from a class that is named `A$B`. The binary
/// name alone reads `$` as a nesting.
#[test]
fn a_nested_class_is_qualified_by_its_enclosing_classes() {
    let ty = |binary: &str, raw: Option<&str>| KotlinType {
        raw_class_id: raw.map(|raw| Box::new(raw.into())),
        ..KotlinType::class(binary)
    };
    for (written, expected) in [
        (
            ty("kotlin.collections.Map$Entry", None),
            &["kotlin", "collections", "Map", "Entry"][..],
        ),
        (ty("Outer$Inner", None), &["Outer", "Inner"]),
        (ty("p.A$", None), &["p", "A$"]),
        (ty("p.A$B", Some("p/A$B")), &["p", "A$B"]),
        (ty("p.A$B", Some("p/A.B")), &["p", "A", "B"]),
        (ty("p.q.A$B$C", Some("p/q/A$B.C")), &["p", "q", "A$B", "C"]),
    ] {
        assert_eq!(
            kotlin_metadata_type_ref(&written),
            class(expected, Vec::new(), Nullability::NotNull),
            "{written:?}"
        );
    }
}

#[test]
fn a_projection_is_a_bounded_wildcard_and_a_star_an_unbounded_one() {
    let string = || KotlinType::class("kotlin.String");
    let bounded = |kind| TypeRef::Wildcard {
        bound: Some((kind, Box::new(plain("kotlin.String")))),
    };
    let ty = applied(
        "p.Four",
        vec![
            projected(KotlinVariance::Invariant, string()),
            projected(KotlinVariance::In, string()),
            projected(KotlinVariance::Out, string()),
            KotlinTypeProjection::Star,
        ],
    );
    assert_eq!(
        kotlin_metadata_type_ref(&ty),
        class(
            &["p", "Four"],
            vec![
                plain("kotlin.String"),
                bounded(WildcardBound::Super),
                bounded(WildcardBound::Extends),
                TypeRef::Wildcard { bound: None },
            ],
            Nullability::NotNull
        )
    );
}

#[test]
fn a_definitely_non_null_type_parameter_keeps_the_type_it_wraps() {
    let mut ty = type_parameter("T");
    ty.definitely_non_null = true;
    assert_eq!(
        kotlin_metadata_type_ref(&ty),
        TypeRef::DefinitelyNonNull(Box::new(plain("T")))
    );
}

#[test]
fn the_arguments_of_enclosing_classes_stand_on_their_own_segments() {
    let qualifier_args = |ty: &KotlinType| match kotlin_metadata_type_ref(ty) {
        TypeRef::Named {
            qualifier_args,
            type_args,
            ..
        } => (qualifier_args, type_args),
        other => panic!("a class type: {other:?}"),
    };
    let outer = applied("p.A", vec![invariant("kotlin.Int")]);
    let middle = KotlinType {
        outer: Some(Box::new(outer.clone())),
        ..KotlinType::class("p.A$B")
    };
    let inner = KotlinType {
        outer: Some(Box::new(middle)),
        ..applied("p.A$B$C", vec![invariant("kotlin.Long")])
    };
    let int: Box<[TypeRef]> = Box::new([plain("kotlin.Int")]);
    let long: Box<[TypeRef]> = Box::new([plain("kotlin.Long")]);
    let none: Box<[TypeRef]> = Box::default();
    assert_eq!(
        qualifier_args(&inner),
        (Box::from([none.clone(), int.clone(), none]), long),
        "p.A<Int>.B.C<Long>"
    );
    assert_eq!(
        qualifier_args(&outer),
        (Box::default(), int.clone()),
        "a class without an enclosing type has no list at all"
    );
    // More enclosing types than the name has segments: the rest is dropped.
    let crowded = KotlinType {
        outer: Some(Box::new(KotlinType {
            outer: Some(Box::new(applied("B", vec![invariant("kotlin.Long")]))),
            ..applied("A", vec![invariant("kotlin.Int")])
        })),
        ..KotlinType::class("A$C")
    };
    assert_eq!(
        qualifier_args(&crowded),
        (Box::from([int]), Box::default()),
        "A<Int>.C"
    );
}

/// The parts of a Kotlin function type as its source writes them.
#[derive(Debug, PartialEq)]
struct Function {
    context: Vec<TypeRef>,
    receiver: Option<TypeRef>,
    params: Vec<TypeRef>,
    ret: TypeRef,
    suspend: bool,
}

fn function_of(ty: &KotlinType) -> Option<Function> {
    match kotlin_metadata_type_ref(ty) {
        TypeRef::Function {
            context,
            receiver,
            params,
            ret,
            suspend,
            ..
        } => Some(Function {
            context: context.into_vec(),
            receiver: receiver.map(|ty| *ty),
            params: params.into_vec(),
            ret: *ret,
            suspend,
        }),
        _ => None,
    }
}

#[test]
fn a_function_type_divides_its_arguments_by_its_annotations() {
    let arguments = || ["p.A", "p.B", "p.C"].map(invariant).to_vec();
    let [a, b, c] = ["p.A", "p.B", "p.C"].map(plain);
    let count = |value| context_count(KotlinAnnotationValue::Int(value));
    type Case = (
        &'static str,
        Vec<KotlinAnnotation>,
        Vec<TypeRef>,
        Option<TypeRef>,
        Vec<TypeRef>,
    );
    let cases: Vec<Case> = vec![
        (
            "(A, B) -> C",
            vec![],
            vec![],
            None,
            vec![a.clone(), b.clone()],
        ),
        (
            "A.(B) -> C",
            vec![extension()],
            vec![],
            Some(a.clone()),
            vec![b.clone()],
        ),
        (
            "context(A) (B) -> C",
            vec![count(1)],
            vec![a.clone()],
            None,
            vec![b.clone()],
        ),
        (
            "context(A) B.() -> C",
            vec![extension(), count(1)],
            vec![a.clone()],
            Some(b.clone()),
            vec![],
        ),
        (
            "context(A, B) () -> C",
            vec![count(2)],
            vec![a.clone(), b.clone()],
            None,
            vec![],
        ),
        (
            "a count past the arguments",
            vec![extension(), count(9)],
            vec![a.clone(), b.clone()],
            None,
            vec![],
        ),
        (
            "a negative count",
            vec![count(-1)],
            vec![],
            None,
            vec![a.clone(), b.clone()],
        ),
        (
            "a count that is no Int",
            vec![context_count(KotlinAnnotationValue::Long(1))],
            vec![],
            None,
            vec![a.clone(), b.clone()],
        ),
        (
            "a count under another name",
            vec![annotation(
                "kotlin.ContextFunctionTypeParams",
                &[("value", KotlinAnnotationValue::Int(1))],
            )],
            vec![a.clone()],
            None,
            vec![b.clone()],
        ),
        (
            "`count` after another argument",
            vec![annotation(
                "kotlin.ContextFunctionTypeParams",
                &[
                    ("other", KotlinAnnotationValue::Int(2)),
                    ("count", KotlinAnnotationValue::Int(1)),
                ],
            )],
            vec![a.clone()],
            None,
            vec![b.clone()],
        ),
        (
            "no count",
            vec![annotation("kotlin.ContextFunctionTypeParams", &[])],
            vec![],
            None,
            vec![a.clone(), b.clone()],
        ),
        (
            "an annotation of another name",
            vec![annotation(
                "p.ContextFunctionTypeParams",
                &[("count", KotlinAnnotationValue::Int(1))],
            )],
            vec![],
            None,
            vec![a, b],
        ),
    ];
    for (source, annotations, context, receiver, params) in cases {
        let ty = KotlinType {
            annotations,
            ..applied("kotlin.Function2", arguments())
        };
        assert_eq!(
            function_of(&ty),
            Some(Function {
                context,
                receiver,
                params,
                ret: c.clone(),
                suspend: false,
            }),
            "{source}"
        );
    }
}

/// `FunctionN` takes N parameters and a result. Another count of arguments,
/// or another class, is an ordinary class type.
#[test]
fn a_class_is_a_function_type_only_with_the_arguments_of_its_arity() {
    let arguments = |count: usize| vec![invariant("p.A"); count];
    for (name, count, suspend) in [
        ("kotlin.Function0", 1, false),
        ("kotlin.Function22", 23, false),
        ("kotlin.coroutines.SuspendFunction1", 2, true),
    ] {
        let function = function_of(&applied(name, arguments(count)));
        assert!(
            function.is_some_and(|f| f.params.len() == count - 1 && f.suspend == suspend),
            "{name}"
        );
    }
    for (name, count) in [
        ("kotlin.Function0", 0),
        ("kotlin.Function1", 1),
        ("kotlin.Function1", 3),
        ("kotlin.Function", 1),
        ("kotlin.FunctionX", 1),
        ("p.Function0", 1),
        ("kotlin.reflect.KFunction0", 1),
    ] {
        let ty = kotlin_metadata_type_ref(&applied(name, arguments(count)));
        assert!(
            matches!(&ty, TypeRef::Named { type_args, .. } if type_args.len() == count),
            "{name} with {count}: {ty:?}"
        );
    }
}

#[test]
fn a_projected_function_argument_stays_a_wildcard() {
    let ty = applied(
        "kotlin.Function1",
        vec![
            projected(KotlinVariance::In, KotlinType::class("p.A")),
            KotlinTypeProjection::Star,
        ],
    );
    let function = function_of(&ty).expect("a function type");
    assert_eq!(
        function.params,
        [TypeRef::Wildcard {
            bound: Some((WildcardBound::Super, Box::new(plain("p.A"))))
        }]
    );
    assert_eq!(function.ret, TypeRef::Wildcard { bound: None });
}

#[test]
fn a_suspend_function_type_is_flagged_or_named_so() {
    for (name, flag, expected) in [
        ("kotlin.Function1", false, false),
        ("kotlin.Function1", true, true),
        ("kotlin.coroutines.SuspendFunction1", false, true),
        ("p.SuspendFunction1", false, false),
    ] {
        let mut ty = KotlinType::class(name);
        ty.suspend = flag;
        assert_eq!(is_suspend_function_type(&ty), expected, "{name}, {flag}");
    }
    assert!(!is_suspend_function_type(&type_parameter("T")));
}

/// A caller lowers the arguments its own way, here to numbers.
#[test]
fn lowered_arguments_are_divided_without_reading_them() {
    let ty = |annotations| KotlinType {
        annotations,
        ..KotlinType::class("kotlin.Function4")
    };
    let both = ty(vec![
        extension(),
        context_count(KotlinAnnotationValue::Int(2)),
    ]);
    let parts = decode_function_type_parts(&both, vec![1, 2, 3, 4, 5]).expect("a result");
    assert_eq!(parts.context, [1, 2]);
    assert_eq!(parts.receiver, Some(3));
    assert_eq!(parts.params, [4]);
    assert_eq!(parts.ret, 5);
    assert!(!parts.suspend);

    let result_only = decode_function_type_parts(&both, vec![5]).expect("a result");
    assert!(result_only.context.is_empty());
    assert_eq!(result_only.receiver, None, "nothing is left to receive");
    assert!(result_only.params.is_empty());
    assert_eq!(result_only.ret, 5);

    assert!(decode_function_type_parts(&ty(Vec::new()), Vec::<u8>::new()).is_none());
}

#[test]
fn a_type_parameter_keeps_its_header() {
    let written = KotlinTypeParameter {
        id: 0,
        name: "T".into(),
        variance: KotlinVariance::Invariant,
        reified: false,
        upper_bounds: Vec::new(),
        annotations: Vec::new(),
    };
    let bare = TypeParamDecl {
        name: Name::new("T"),
        bounds: Box::default(),
        variance: Variance::Invariant,
        is_reified: false,
        is_only_input_types: false,
    };
    assert_eq!(parameter(&written), bare);

    let mut nullable = KotlinType::class("kotlin.Any");
    nullable.nullable = true;
    let bounded = KotlinTypeParameter {
        variance: KotlinVariance::In,
        reified: true,
        upper_bounds: vec![nullable, KotlinType::class("p.A")],
        annotations: vec![
            annotation("p.OnlyInputTypes", &[]),
            annotation("kotlin.internal.OnlyInputTypes", &[]),
        ],
        ..written.clone()
    };
    assert_eq!(
        parameter(&bounded),
        TypeParamDecl {
            bounds: Box::new([
                class(&["kotlin", "Any"], Vec::new(), Nullability::Nullable),
                plain("p.A"),
            ]),
            variance: Variance::Contravariant,
            is_reified: true,
            is_only_input_types: true,
            ..bare.clone()
        }
    );
    let covariant = KotlinTypeParameter {
        variance: KotlinVariance::Out,
        annotations: vec![annotation("p.OnlyInputTypes", &[])],
        ..written
    };
    assert_eq!(
        parameter(&covariant),
        TypeParamDecl {
            variance: Variance::Covariant,
            ..bare
        }
    );
}
