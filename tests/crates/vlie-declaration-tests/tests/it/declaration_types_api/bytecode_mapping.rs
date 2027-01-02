// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Class-file names, kinds, types and constants in the declaration model.

use vlie_binary_declarations::kotlin_model::{KotlinClassifier, KotlinType};
use vlie_binary_declarations::{
    ClassKind, ConstantValue, JavaTypeAnnotation, KotlinClassInfo, KotlinClassKind, KotlinVariance,
    MemberNullability, Modality, TypeArg, TypeRef as StubType, Visibility as StubVisibility,
};
use vlie_declaration_types::bytecode_mapping::{
    binary_class_segments, kotlin_metadata_type_is_inlinable, map_kotlin_variance,
    map_stub_constant, map_stub_kind, map_stub_modality, map_stub_visibility, named_type_ref,
    split_stub_fqn, stated_nullability, stub_fqn_to_def_fqn, stub_type_is_primitive_or_void,
    stub_type_ref_to_def_type_ref_with, with_top_level_nullability,
};
use vlie_declaration_types::{DeclKind, stub_type_ref_to_def_type_ref};
use vlie_item_tree::{
    Annotation, Modifiers, Name, PrimitiveType, TypeRef, Variance, Visibility, WildcardBound,
};
use vlie_salsa::FqName;
use vlie_type_model::Nullability;
use vlie_type_model::constant::Constant;

use super::{NULLNESS, class, names};

const PRIMITIVES: [(&str, PrimitiveType); 9] = [
    ("boolean", PrimitiveType::Boolean),
    ("byte", PrimitiveType::Byte),
    ("short", PrimitiveType::Short),
    ("int", PrimitiveType::Int),
    ("long", PrimitiveType::Long),
    ("char", PrimitiveType::Char),
    ("float", PrimitiveType::Float),
    ("double", PrimitiveType::Double),
    ("void", PrimitiveType::Void),
];

fn array(element: TypeRef, nullable: Nullability) -> TypeRef {
    TypeRef::Array {
        element: Box::new(element),
        nullable,
    }
}

fn variable(name: &str, nullable: Nullability) -> TypeRef {
    TypeRef::TypeVariable {
        name: Name::new(name),
        nullable,
    }
}

#[test]
fn a_binary_name_divides_at_its_last_dot() {
    for (fqn, package, simple) in [
        ("java.util.Map$Entry", "java.util", "Map$Entry"),
        ("A", "", "A"),
        ("", "", ""),
        ("p.", "p", ""),
    ] {
        assert_eq!(split_stub_fqn(fqn), (package, simple), "{fqn}");
        assert_eq!(
            stub_fqn_to_def_fqn(fqn),
            FqName::from_segments(package, &[simple]),
            "{fqn}"
        );
    }
}

/// `$` is legal in an identifier (JLS 3.8), and a member name is never
/// empty, so only a `$` between two other characters nests.
#[test]
fn a_dollar_nests_only_between_two_names() {
    for (simple, segments) in [
        ("Map", &["Map"][..]),
        ("Map$Entry", &["Map", "Entry"]),
        ("A$B$C", &["A", "B", "C"]),
        ("A$1", &["A", "1"]),
        ("$A", &["$A"]),
        ("A$", &["A$"]),
        ("A$$B", &["A$$B"]),
        ("A$$$B", &["A$$$B"]),
        ("$A$B$", &["$A", "B$"]),
        ("A$B$$C$D", &["A", "B$$C", "D"]),
        ("Ä$ß", &["Ä", "ß"]),
        ("$", &["$"]),
        ("$$", &["$$"]),
        ("", &[""]),
    ] {
        assert_eq!(
            binary_class_segments(simple).as_slice(),
            segments,
            "{simple}"
        );
    }
}

#[test]
fn each_visibility_modality_and_variance_has_one_counterpart() {
    for (stub, declared) in [
        (StubVisibility::Public, Visibility::Public),
        (StubVisibility::Internal, Visibility::Internal),
        (StubVisibility::Protected, Visibility::Protected),
        (StubVisibility::Package, Visibility::PackagePrivate),
        (StubVisibility::Private, Visibility::Private),
    ] {
        assert_eq!(map_stub_visibility(stub), declared);
    }
    for (stub, declared) in [
        (Modality::Abstract, Modifiers::ABSTRACT),
        (Modality::Final, Modifiers::FINAL),
        (Modality::Sealed, Modifiers::SEALED),
        (Modality::Open, Modifiers::EMPTY),
        (Modality::Concrete, Modifiers::EMPTY),
    ] {
        assert_eq!(map_stub_modality(stub), declared, "{stub:?}");
    }
    for (stub, declared) in [
        (KotlinVariance::Invariant, Variance::Invariant),
        (KotlinVariance::In, Variance::Contravariant),
        (KotlinVariance::Out, Variance::Covariant),
    ] {
        assert_eq!(map_kotlin_variance(stub), declared, "{stub:?}");
    }
}

/// The class file of a Kotlin declaration says less than its metadata, which
/// decides whenever there is any.
#[test]
fn the_kind_of_a_class_comes_from_its_metadata_first() {
    for (jvm, expected) in [
        (ClassKind::Class, DeclKind::Class),
        (ClassKind::Interface, DeclKind::Interface),
        (ClassKind::Enum, DeclKind::Enum),
        (ClassKind::Annotation, DeclKind::AnnotationDecl),
        (ClassKind::Object, DeclKind::Object),
    ] {
        assert_eq!(map_stub_kind(jvm, None), expected);
        for (kotlin, expected) in [
            (KotlinClassKind::Class, DeclKind::Class),
            (KotlinClassKind::Interface, DeclKind::Interface),
            (KotlinClassKind::EnumClass, DeclKind::Enum),
            (KotlinClassKind::EnumEntry, DeclKind::Enum),
            (KotlinClassKind::AnnotationClass, DeclKind::AnnotationDecl),
            (KotlinClassKind::Object, DeclKind::Object),
            (KotlinClassKind::CompanionObject, DeclKind::CompanionObject),
        ] {
            let info = KotlinClassInfo {
                kind: kotlin,
                ..KotlinClassInfo::default()
            };
            assert_eq!(map_stub_kind(jvm, Some(&info)), expected, "{info:?}");
        }
    }
    let value = KotlinClassInfo {
        is_value: true,
        ..KotlinClassInfo::default()
    };
    assert_eq!(
        map_stub_kind(ClassKind::Class, Some(&value)),
        DeclKind::ValueClass
    );
    let functional = KotlinClassInfo {
        kind: KotlinClassKind::Interface,
        is_fun: true,
        ..KotlinClassInfo::default()
    };
    assert_eq!(
        map_stub_kind(ClassKind::Interface, Some(&functional)),
        DeclKind::FunInterface
    );
}

/// JSpecify's `@NullnessUnspecified` and `@Nonnull(when = UNKNOWN)` keep a
/// type a platform type under `@NullMarked`. Annotations that say nothing
/// leave it to the class.
#[test]
fn a_member_states_its_nullability_or_leaves_it_to_the_class() {
    let annotated = |fqn: &str, when: Option<&str>| {
        vec![JavaTypeAnnotation {
            fqn: fqn.into(),
            when: when.map(Into::into),
        }]
    };
    let unspecified = annotated("org.jspecify.annotations.NullnessUnspecified", None);
    for (stated, annotations, expected) in [
        (
            MemberNullability::NonNull,
            vec![],
            Some(Nullability::NotNull),
        ),
        (
            MemberNullability::NonNull,
            unspecified.clone(),
            Some(Nullability::NotNull),
        ),
        (
            MemberNullability::Nullable,
            vec![],
            Some(Nullability::Nullable),
        ),
        (MemberNullability::Unknown, vec![], None),
        (
            MemberNullability::Unknown,
            unspecified.clone(),
            Some(Nullability::Unknown),
        ),
        (
            MemberNullability::Unknown,
            annotated("javax.annotation.Nonnull", Some("UNKNOWN")),
            Some(Nullability::Unknown),
        ),
        (
            MemberNullability::Unknown,
            annotated("a.Nullable", None),
            None,
        ),
        (MemberNullability::Checked, vec![], None),
        (MemberNullability::Checked, unspecified, None),
    ] {
        assert_eq!(
            stated_nullability(stated, &annotations),
            expected,
            "{stated:?} {annotations:?}"
        );
    }
}

/// The nullability of `String[]` is the array's own. Its elements keep
/// theirs, as the arguments of a class type do.
#[test]
fn a_stated_nullability_changes_the_outermost_type_alone() {
    let base = Nullability::Unknown;
    let string = || class(&["java", "lang", "String"], vec![], base);
    let function = |nullable| TypeRef::Function {
        context: Box::default(),
        receiver: None,
        params: Box::new([string()]),
        ret: Box::new(string()),
        suspend: false,
        nullable,
    };
    let annotated = |inner| TypeRef::Annotated {
        annotations: Box::new([Annotation {
            name: Name::new("A"),
            qualifier: None,
            arguments: Box::default(),
            use_site: None,
        }]),
        outward: 0,
        inner: Box::new(inner),
    };
    let list = |nullable| class(&["java", "util", "List"], vec![string()], nullable);
    for stated in NULLNESS {
        for (before, after) in [
            (list(base), list(stated)),
            (array(string(), base), array(string(), stated)),
            (
                array(array(string(), base), base),
                array(array(string(), base), stated),
            ),
            (variable("T", base), variable("T", stated)),
            (function(base), function(stated)),
            (annotated(list(base)), annotated(list(stated))),
        ] {
            assert_eq!(
                with_top_level_nullability(before, stated),
                after,
                "{stated:?}"
            );
        }
        for plain in [
            TypeRef::Primitive(PrimitiveType::Int),
            TypeRef::Wildcard { bound: None },
            TypeRef::Error,
        ] {
            assert_eq!(with_top_level_nullability(plain.clone(), stated), plain);
        }
    }
}

#[test]
fn a_name_is_a_primitive_a_class_or_a_nested_class() {
    for nullable in NULLNESS {
        for (name, primitive) in PRIMITIVES {
            assert_eq!(
                named_type_ref(name, Box::default(), nullable),
                TypeRef::Primitive(primitive)
            );
        }
        for (name, path) in [
            ("A", &["A"][..]),
            ("p.int", &["p", "int"]),
            ("Integer", &["Integer"]),
            ("java.util.Map$Entry", &["java", "util", "Map", "Entry"]),
            ("p.$A$B", &["p", "$A", "B"]),
            ("p.A$$B", &["p", "A$$B"]),
        ] {
            let argument = TypeRef::Primitive(PrimitiveType::Int);
            assert_eq!(
                named_type_ref(name, Box::new([argument.clone()]), nullable),
                class(path, vec![argument], nullable),
                "{name}"
            );
        }
    }
}

#[test]
fn a_signature_type_gives_each_part_the_nullability_of_its_class() {
    let string = || StubType::simple("java.lang.String");
    let list = StubType::generic(
        "java.util.List",
        vec![
            TypeArg::Type(StubType::TypeVariable("E".into())),
            TypeArg::Wildcard {
                bound: Some(string()),
            },
            TypeArg::Wildcard { bound: None },
            TypeArg::SuperWildcard {
                bound: StubType::array(string(), 1),
            },
        ],
    );
    for nullable in NULLNESS {
        let declared = || class(&["java", "lang", "String"], vec![], nullable);
        let bounded = |kind, ty| TypeRef::Wildcard {
            bound: Some((kind, Box::new(ty))),
        };
        for (stub, expected) in [
            (string(), declared()),
            (
                StubType::simple("int"),
                TypeRef::Primitive(PrimitiveType::Int),
            ),
            (StubType::TypeVariable("T".into()), variable("T", nullable)),
            // A type variable is never a primitive, whatever its name.
            (
                StubType::TypeVariable("int".into()),
                variable("int", nullable),
            ),
            (
                StubType::array(StubType::simple("int"), 2),
                array(
                    array(TypeRef::Primitive(PrimitiveType::Int), nullable),
                    nullable,
                ),
            ),
            (StubType::array(string(), 0), declared()),
            (
                list.clone(),
                class(
                    &["java", "util", "List"],
                    vec![
                        variable("E", nullable),
                        bounded(WildcardBound::Extends, declared()),
                        TypeRef::Wildcard { bound: None },
                        bounded(WildcardBound::Super, array(declared(), nullable)),
                    ],
                    nullable,
                ),
            ),
        ] {
            assert_eq!(
                stub_type_ref_to_def_type_ref_with(&stub, nullable),
                expected,
                "{stub:?}"
            );
            if nullable == Nullability::Unknown {
                assert_eq!(
                    stub_type_ref_to_def_type_ref(&stub),
                    expected,
                    "a JVM signature holds platform types"
                );
            }
        }
    }
}

/// `p.Outer<String>.Mid.Inner<Integer>` has the binary name
/// `p.Outer$Mid$Inner`, and the arguments of each class go on its segment.
#[test]
fn the_arguments_of_an_enclosing_type_stand_on_its_segment() {
    let arg = |name: &str| TypeArg::Type(StubType::simple(name));
    let ty = |name: &str| {
        let path: Vec<&str> = name.split('.').collect();
        class(&path, vec![], Nullability::Unknown)
    };
    let nested = |path: &[&str], args: Vec<TypeRef>, per_segment: &[&[TypeRef]]| {
        let TypeRef::Named {
            qualifier,
            name,
            type_args,
            nullable,
            ..
        } = class(path, args, Nullability::Unknown)
        else {
            unreachable!("a class type");
        };
        TypeRef::Named {
            qualifier,
            name,
            type_args,
            qualifier_args: per_segment.iter().map(|args| (*args).into()).collect(),
            nullable,
        }
    };
    let outer = || StubType::generic("p.Outer", vec![arg("A")]);
    let raw_outer = || StubType::simple("p.Outer");
    let mid = |outer| StubType::inner("p.Outer$Mid", vec![], Some(outer));
    let inner = |outer| StubType::inner("p.Outer$Mid$Inner", vec![arg("B")], Some(outer));
    let inner_path = ["p", "Outer", "Mid", "Inner"];
    let mid_path = ["p", "Outer", "Mid"];
    for (source, stub, expected) in [
        (
            "p.Outer<A>.Mid",
            mid(outer()),
            nested(&mid_path, vec![], &[&[], &[ty("A")]]),
        ),
        (
            "p.Outer<A>.Mid.Inner<B>",
            inner(mid(outer())),
            nested(&inner_path, vec![ty("B")], &[&[], &[ty("A")], &[]]),
        ),
        (
            "p.Outer<A>.Mid<C>.Inner<B>",
            inner(StubType::inner(
                "p.Outer$Mid",
                vec![arg("C")],
                Some(outer()),
            )),
            nested(&inner_path, vec![ty("B")], &[&[], &[ty("A")], &[ty("C")]]),
        ),
        (
            "a raw p.Outer.Mid",
            mid(raw_outer()),
            nested(&mid_path, vec![], &[]),
        ),
        (
            "an enclosing type two levels out",
            inner(outer()),
            nested(&inner_path, vec![ty("B")], &[]),
        ),
        (
            "an enclosing type that is no class",
            mid(StubType::array(outer(), 1)),
            nested(&mid_path, vec![], &[]),
        ),
        (
            "a primitive name with an enclosing type",
            StubType::inner("int", vec![], Some(outer())),
            TypeRef::Primitive(PrimitiveType::Int),
        ),
    ] {
        assert_eq!(stub_type_ref_to_def_type_ref(&stub), expected, "{source}");
    }
}

/// kotlinc 2.4.20 takes `kotlin.jvm.functions.Function0` for no function
/// type, and a nullable or a `KFunction0` parameter isn't inlined either.
#[test]
fn a_metadata_parameter_is_inlinable_when_its_type_is_a_function_class() {
    for name in [
        "kotlin.Function0",
        "kotlin.Function22",
        "kotlin.coroutines.SuspendFunction1",
    ] {
        let mut ty = KotlinType::class(name);
        assert!(kotlin_metadata_type_is_inlinable(&ty), "{name}");
        ty.nullable = true;
        assert!(!kotlin_metadata_type_is_inlinable(&ty), "{name}?");
    }
    for name in [
        "kotlin.Function",
        "kotlin.FunctionN",
        "kotlin.Function1x",
        "kotlin.Function01",
        "kotlin.Function+1",
        "kotlin.coroutines.SuspendFunction01",
        "kotlin.Int",
        "kotlin.jvm.functions.Function0",
        "kotlin.reflect.KFunction0",
        "p.Function0",
        "",
    ] {
        let ty = KotlinType::class(name);
        assert!(!kotlin_metadata_type_is_inlinable(&ty), "{name}");
    }
    let parameter = KotlinClassifier::TypeParameter {
        id: 0,
        name: "T".into(),
    };
    for (classifier, nullable, expected) in [
        (parameter, false, false),
        (KotlinClassifier::TypeAlias("p.Block".into()), false, true),
        (KotlinClassifier::TypeAlias("p.Block".into()), true, false),
        (KotlinClassifier::Unresolved, false, true),
    ] {
        let ty = KotlinType {
            classifier,
            nullable,
            ..KotlinType::class("")
        };
        assert_eq!(kotlin_metadata_type_is_inlinable(&ty), expected, "{ty:?}");
    }
}

#[test]
fn only_a_bare_primitive_or_void_is_a_primitive_type() {
    for (name, _) in PRIMITIVES {
        let bare = StubType::simple(name);
        assert!(stub_type_is_primitive_or_void(&bare), "{name}");
        for other in [
            StubType::array(bare, 1),
            StubType::TypeVariable(name.into()),
            StubType::generic(name, vec![]),
        ] {
            assert!(!stub_type_is_primitive_or_void(&other), "{other:?}");
        }
    }
    for name in ["java.lang.Integer", "Int", "p.int", ""] {
        assert!(!stub_type_is_primitive_or_void(&StubType::simple(name)));
    }
}

/// `ConstantValue` (JVMS 4.7.2) stores the small integral types as an `int`.
/// One out of the range of the field's type makes a bad class file.
#[test]
fn a_field_constant_has_to_fit_the_type_of_its_field() {
    use ConstantValue::{Double, Float, Int, Long, String as Text};
    for (ty, value, expected) in [
        ("boolean", Int(0), Constant::Boolean(false)),
        ("boolean", Int(1), Constant::Boolean(true)),
        ("byte", Int(-128), Constant::Byte(i8::MIN)),
        ("byte", Int(127), Constant::Byte(i8::MAX)),
        ("short", Int(-32_768), Constant::Short(i16::MIN)),
        ("short", Int(32_767), Constant::Short(i16::MAX)),
        ("char", Int(0), Constant::Char(0)),
        ("char", Int(65_535), Constant::Char(u16::MAX)),
        ("int", Int(i32::MIN), Constant::Int(i32::MIN)),
        ("long", Long(i64::MIN), Constant::Long(i64::MIN)),
        ("float", Float(0x8000_0000), Constant::Float(-0.0)),
        ("float", Float(0x3fc0_0000), Constant::Float(1.5)),
        (
            "double",
            Double(0x3ff8_0000_0000_0000),
            Constant::Double(1.5),
        ),
        (
            "java.lang.String",
            Text("a\u{1f600}".into()),
            Constant::String("a\u{1f600}".to_owned().into()),
        ),
    ] {
        assert_eq!(
            map_stub_constant(ty, &value),
            Some(expected),
            "{ty} {value:?}"
        );
    }
    for (ty, value) in [
        ("boolean", Int(2)),
        ("boolean", Int(-1)),
        ("byte", Int(128)),
        ("byte", Int(-129)),
        ("short", Int(32_768)),
        ("short", Int(-32_769)),
        ("char", Int(-1)),
        ("char", Int(65_536)),
        ("int", Long(1)),
        ("long", Int(1)),
        ("float", Double(0)),
        ("double", Float(0)),
        ("double", Int(0)),
        ("java.lang.String", Int(0)),
        ("int", Text("1".into())),
        ("String", Text("a".into())),
        ("java.lang.Object", Text("a".into())),
        ("java.lang.Integer", Int(1)),
        ("void", Int(0)),
    ] {
        assert_eq!(map_stub_constant(ty, &value), None, "{ty} {value:?}");
    }
}

#[test]
fn a_qualified_name_keeps_its_package_segments() {
    assert_eq!(
        named_type_ref("a.b.c.D", Box::default(), Nullability::Unknown),
        TypeRef::named(names(&["a", "b", "c"]), Name::new("D"))
    );
}
