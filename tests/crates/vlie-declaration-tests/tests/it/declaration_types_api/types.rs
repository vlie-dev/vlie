// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The value types of declarations and the decisions they make on their own.

use std::sync::Arc;

use vlie_declaration_types::types::{synthetic_enum_entries_decl, synthetic_enum_entries_type_ref};
use vlie_declaration_types::{
    DeclKind, FieldScope, InlineParamKind, ItemLoc, MemberDecl, MemberDeclKind,
    SYNTHETIC_ENUM_ENTRIES_INDEX, SupertypeTypeArg, inline_param, inline_param_kind,
};
use vlie_item_tree::{
    Annotation, ClassKind, FunctionItem, Modifiers, Name, ParamItem, PrimitiveType, TypeParam,
    TypeRef, Variance, Visibility,
};
use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};
use vlie_type_model::Nullability;

use super::class;

const KINDS: [DeclKind; 10] = [
    DeclKind::Class,
    DeclKind::Interface,
    DeclKind::Enum,
    DeclKind::Record,
    DeclKind::AnnotationDecl,
    DeclKind::Object,
    DeclKind::CompanionObject,
    DeclKind::ValueClass,
    DeclKind::FunInterface,
    DeclKind::Error,
];

fn member(kind: MemberDeclKind, modifiers: Modifiers) -> MemberDecl {
    MemberDecl {
        name: Name::new("m"),
        kind,
        visibility: Visibility::Public,
        modifiers,
        annotations: Box::default(),
        member_index: 0,
        source_location: None,
        setter_visibility: None,
    }
}

/// Kotlin gives every enum `entries: EnumEntries<E>` in its static scope.
#[test]
fn the_entries_of_an_enum_are_a_static_read_only_property_of_its_own_type() {
    let entries = synthetic_enum_entries_decl();
    assert_eq!(
        entries,
        MemberDecl {
            name: Name::new("entries"),
            kind: MemberDeclKind::Property {
                is_var: false,
                has_custom_getter: false,
                has_custom_setter: false,
                has_delegate: false,
                receiver_type_index: None,
            },
            member_index: SYNTHETIC_ENUM_ENTRIES_INDEX,
            ..member(
                MemberDeclKind::EnumConstant,
                Modifiers::STATIC | Modifiers::SYNTHETIC
            )
        }
    );
    assert!(FieldScope::StaticOnly.allows_member(DeclKind::Enum, &entries));
    assert!(!FieldScope::InstanceOnly.allows_member(DeclKind::Enum, &entries));

    for (package, path, owner) in [
        ("p.q", &["E"][..], &["p", "q", "E"][..]),
        ("p", &["Outer", "Mid", "E"], &["p", "Outer", "Mid", "E"]),
        ("", &["E"], &["E"]),
        ("", &["Outer", "E"], &["Outer", "E"]),
        // A name without a class is no enum's.
        ("p", &[], &["p", "Error"]),
    ] {
        assert_eq!(
            synthetic_enum_entries_type_ref(&FqName::from_segments(package, path)),
            class(
                &["kotlin", "enums", "EnumEntries"],
                vec![class(owner, vec![], Nullability::NotNull)],
                Nullability::NotNull
            ),
            "{package} {path:?}"
        );
    }
}

/// A table keyed by location is searched in halves, so the order has to be
/// that of the file.
#[test]
fn locations_are_ordered_as_the_file_nests_its_classes() {
    let top = ItemLoc::top_level;
    let in_order = [
        top(0),
        top(0).nested(0),
        top(0).nested(0).nested(5),
        top(0).nested(2),
        top(0).nested(2).nested(0),
        top(0).nested(10),
        top(1),
        top(1).nested(0),
        top(10),
    ];
    for (i, a) in in_order.iter().enumerate() {
        for (j, b) in in_order.iter().enumerate() {
            assert_eq!(a.cmp(b), i.cmp(&j), "{a:?} and {b:?}");
        }
    }
    let nested = top(3).nested(1).nested(4);
    assert_eq!(nested.top_level, 3);
    assert_eq!(*nested.nesting, [1, 4], "outermost first");
}

#[test]
fn a_source_class_kind_has_one_declaration_kind() {
    for (source, expected, interface_like, class_like) in [
        (ClassKind::Class, DeclKind::Class, false, true),
        (ClassKind::Interface, DeclKind::Interface, true, false),
        (ClassKind::Enum, DeclKind::Enum, false, false),
        (ClassKind::Record, DeclKind::Record, false, false),
        (
            ClassKind::AnnotationDecl,
            DeclKind::AnnotationDecl,
            false,
            false,
        ),
        (ClassKind::Object, DeclKind::Object, false, false),
        (
            ClassKind::CompanionObject,
            DeclKind::CompanionObject,
            false,
            false,
        ),
    ] {
        let kind = DeclKind::from(source);
        assert_eq!(kind, expected);
        assert_eq!(kind.is_interface_like(), interface_like, "{kind:?}");
        assert_eq!(kind.is_class_like(), class_like, "{kind:?}");
    }
    // No source class kind gives these: a modifier or a class file does.
    assert!(DeclKind::FunInterface.is_interface_like() && !DeclKind::FunInterface.is_class_like());
    assert!(DeclKind::ValueClass.is_class_like() && !DeclKind::ValueClass.is_interface_like());
    assert!(!DeclKind::Error.is_class_like() && !DeclKind::Error.is_interface_like());
}

/// A scope, and whether it takes an instance and a static value.
const SCOPES: [(FieldScope, bool, bool); 3] = [
    (FieldScope::Any, true, true),
    (FieldScope::InstanceOnly, true, false),
    (FieldScope::StaticOnly, false, true),
];

/// An object's property may have a static field on the JVM, and is a member
/// of the object all the same.
#[test]
fn a_scope_takes_value_members_by_whether_they_are_static() {
    let plain_property = MemberDeclKind::Property {
        is_var: false,
        has_custom_getter: false,
        has_custom_setter: false,
        has_delegate: false,
        receiver_type_index: None,
    };
    for (scope, of_instance, of_class) in SCOPES {
        for (modifiers, by_field) in [
            (Modifiers::EMPTY, of_instance),
            (Modifiers::FINAL | Modifiers::CONST, of_instance),
            (Modifiers::STATIC, of_class),
            (Modifiers::STATIC | Modifiers::FINAL, of_class),
        ] {
            let case = format!("{scope:?} {modifiers:?}");
            assert_eq!(scope.allows_field(modifiers), by_field, "{case}");
            let field = member(MemberDeclKind::Field { is_const: false }, modifiers);
            let property = member(plain_property.clone(), modifiers);
            for owner in KINDS {
                let by_property = match owner {
                    DeclKind::Object | DeclKind::CompanionObject => of_instance,
                    _ => by_field,
                };
                let case = format!("{case} in {owner:?}");
                assert_eq!(
                    scope.allows_property(owner, modifiers),
                    by_property,
                    "{case}"
                );
                assert_eq!(scope.allows_member(owner, &property), by_property, "{case}");
                assert_eq!(scope.allows_member(owner, &field), by_field, "{case}");
            }
        }
    }
}

/// An enum constant is static without a modifier that says so, and no scope
/// of values decides about methods and constructors.
#[test]
fn an_enum_constant_is_static_and_a_callable_is_in_every_scope() {
    let constant = member(MemberDeclKind::EnumConstant, Modifiers::EMPTY);
    for (scope, _, of_class) in SCOPES {
        assert_eq!(
            scope.allows_member(DeclKind::Enum, &constant),
            of_class,
            "{scope:?}"
        );
        for kind in [
            MemberDeclKind::Method {
                params: Box::default(),
                receiver_type_index: None,
                is_default: false,
            },
            MemberDeclKind::Constructor {
                params: Box::default(),
            },
        ] {
            for modifiers in [Modifiers::EMPTY, Modifiers::STATIC] {
                let callable = member(kind.clone(), modifiers);
                assert!(scope.allows_member(DeclKind::Class, &callable), "{scope:?}");
            }
        }
    }
}

/// A Kotlin clause says of each type whether it holds `null`. A projection
/// says it of its bound, and an unknown type of nothing.
#[test]
fn a_kotlin_supertype_argument_states_its_nullability_once() {
    let db = TestDb::new();
    let owner = TypeId::new(
        db.db(),
        DeclOrigin::Bytecode,
        FqName::from_segments("p", &["A"]),
    );
    let concrete = || SupertypeTypeArg::Concrete(owner, Arc::from([]), None);
    let stated = |nullable, ty| SupertypeTypeArg::Stated {
        nullable,
        ty: Arc::new(ty),
    };
    for nullable in [false, true] {
        for ty in [
            concrete(),
            SupertypeTypeArg::Array(Arc::new(concrete())),
            SupertypeTypeArg::Function {
                receiver: None,
                params: Arc::from([]),
                ret: Arc::new(concrete()),
                suspend: false,
            },
        ] {
            assert_eq!(ty.clone().stated(nullable), stated(nullable, ty));
        }
        for ty in [
            SupertypeTypeArg::Primitive(PrimitiveType::Int),
            SupertypeTypeArg::Extends(Arc::new(concrete())),
            SupertypeTypeArg::Super(Arc::new(concrete())),
            SupertypeTypeArg::Wildcard,
            SupertypeTypeArg::Unresolved,
        ] {
            assert_eq!(ty.clone().stated(nullable), ty);
        }
        for inner in [false, true] {
            assert_eq!(
                stated(inner, concrete()).stated(nullable),
                stated(inner || nullable, concrete()),
                "an alias for a type that is nullable {inner}, written nullable {nullable}"
            );
        }
    }
    // `T` may be nullable by its bound, so only `T?` states something.
    for parameter in [
        SupertypeTypeArg::OwnTypeParam(0),
        SupertypeTypeArg::EnclosingTypeParam { owner, index: 1 },
    ] {
        assert_eq!(parameter.clone().stated(false), parameter);
        assert_eq!(parameter.clone().stated(true), stated(true, parameter));
    }
}

fn parameter(ty: TypeRef, modifiers: Modifiers) -> ParamItem {
    ParamItem {
        name: Name::new("f"),
        type_ref: ty,
        has_default: false,
        annotations: Box::default(),
        modifiers,
    }
}

fn function(inline: bool, params: Vec<ParamItem>) -> FunctionItem {
    FunctionItem {
        modifiers: if inline {
            Modifiers::INLINE
        } else {
            Modifiers::EMPTY
        },
        params: params.into(),
        type_params: Box::new([TypeParam {
            name: Name::new("T"),
            bounds: Box::default(),
            variance: Variance::Invariant,
            is_reified: false,
            annotations: Box::default(),
        }]),
        ..super::function("g")
    }
}

fn functional(nullable: Nullability) -> TypeRef {
    TypeRef::Function {
        context: Box::default(),
        receiver: None,
        params: Box::default(),
        ret: Box::new(class(&["Unit"], vec![], Nullability::NotNull)),
        suspend: false,
        nullable,
    }
}

fn annotated(inner: TypeRef) -> TypeRef {
    TypeRef::Annotated {
        annotations: Box::new([Annotation {
            name: Name::new("A"),
            qualifier: None,
            arguments: Box::default(),
            use_site: None,
        }]),
        outward: 0,
        inner: Box::new(inner),
    }
}

/// kotlinc inlines a parameter of a non-null function type. Another class
/// name may be an alias of one, which the name alone doesn't tell.
#[test]
fn a_parameter_of_an_inline_function_is_inlined_by_its_type_and_modifier() {
    use InlineParamKind::{Crossinline, Inline, Noinline, NonInline};
    let named = |name| class(&[name], vec![], Nullability::NotNull);
    let callable = || functional(Nullability::NotNull);
    let mut extension = callable();
    if let TypeRef::Function {
        receiver, params, ..
    } = &mut extension
    {
        *receiver = Some(Box::new(named("String")));
        *params = Box::new([TypeRef::Primitive(PrimitiveType::Int)]);
    }
    for (ty, flags, expected) in [
        (callable(), Modifiers::EMPTY, Inline),
        (extension, Modifiers::EMPTY, Inline),
        (annotated(callable()), Modifiers::EMPTY, Inline),
        (named("Block"), Modifiers::EMPTY, Inline),
        (
            class(&["p", "T"], vec![], Nullability::NotNull),
            Modifiers::EMPTY,
            Inline,
        ),
        (
            class(
                &["kotlin", "Function0"],
                vec![named("Unit")],
                Nullability::NotNull,
            ),
            Modifiers::EMPTY,
            Inline,
        ),
        (callable(), Modifiers::CROSSINLINE, Crossinline),
        (named("Block"), Modifiers::CROSSINLINE, Crossinline),
        (callable(), Modifiers::NOINLINE, Noinline),
        (named("T"), Modifiers::NOINLINE, Noinline),
        (
            functional(Nullability::Nullable),
            Modifiers::EMPTY,
            NonInline,
        ),
        (
            class(&["Block"], vec![], Nullability::Nullable),
            Modifiers::EMPTY,
            NonInline,
        ),
        (named("T"), Modifiers::EMPTY, NonInline),
        (annotated(named("T")), Modifiers::EMPTY, NonInline),
        (
            TypeRef::DefinitelyNonNull(Box::new(named("T"))),
            Modifiers::EMPTY,
            NonInline,
        ),
        (named("T"), Modifiers::CROSSINLINE, NonInline),
    ] {
        let parameter = parameter(ty, flags);
        let item = function(true, vec![parameter.clone()]);
        assert_eq!(inline_param_kind(&item, 0), Some(expected), "{parameter:?}");
        assert_eq!(
            inline_param(&item, 0),
            Some(expected == Inline),
            "{parameter:?}"
        );

        let item = function(false, vec![parameter.clone()]);
        assert_eq!(
            inline_param_kind(&item, 0),
            Some(NonInline),
            "{parameter:?}"
        );
        assert_eq!(inline_param(&item, 0), Some(false), "{parameter:?}");
    }
}

#[test]
fn a_type_that_is_no_class_name_is_never_inlined() {
    let inlined = |type_ref: TypeRef| {
        let item = function(true, vec![parameter(type_ref, Modifiers::EMPTY)]);
        inline_param_kind(&item, 0)
    };
    let int = || TypeRef::Primitive(PrimitiveType::Int);
    for type_ref in [
        int(),
        TypeRef::Array {
            element: Box::new(int()),
            nullable: Nullability::NotNull,
        },
        TypeRef::Wildcard { bound: None },
        TypeRef::Intersection(Box::default()),
        TypeRef::TypeVariable {
            name: Name::new("U"),
            nullable: Nullability::NotNull,
        },
    ] {
        assert_eq!(
            inlined(type_ref.clone()),
            Some(InlineParamKind::NonInline),
            "{type_ref:?}"
        );
    }
    assert_eq!(
        inlined(TypeRef::Error),
        Some(InlineParamKind::Inline),
        "an unreadable type isn't known to be no function type"
    );
}

/// An index counts the value parameters, without the receiver.
#[test]
fn an_index_past_the_value_parameters_has_no_answer() {
    let mut item = function(
        true,
        vec![
            parameter(
                class(&["Int"], vec![], Nullability::Nullable),
                Modifiers::EMPTY,
            ),
            parameter(functional(Nullability::NotNull), Modifiers::EMPTY),
        ],
    );
    item.receiver_type = Some(functional(Nullability::NotNull));
    assert_eq!(
        inline_param_kind(&item, 0),
        Some(InlineParamKind::NonInline)
    );
    assert_eq!(inline_param_kind(&item, 1), Some(InlineParamKind::Inline));
    assert_eq!(inline_param_kind(&item, 2), None);
    assert_eq!(inline_param(&item, 2), None);
    assert_eq!(inline_param(&function(false, vec![]), 0), None);
}
