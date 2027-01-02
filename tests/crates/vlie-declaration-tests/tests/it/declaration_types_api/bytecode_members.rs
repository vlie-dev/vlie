// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Class-file members and their Kotlin metadata as declared members.

use vlie_binary_declarations::kotlin_model::{
    JvmPropertySignature, KotlinAccessor, KotlinAnnotation, KotlinAnnotationValue,
    KotlinConstructor, KotlinFunction, KotlinMemberInfo, KotlinMemberKind, KotlinModality,
    KotlinModifiers, KotlinProperty, KotlinPropertyRole, KotlinType, KotlinValueParameter,
    KotlinVisibility,
};
use vlie_binary_declarations::{MemberKind, MemberStub, Modality, Visibility as StubVisibility};
use vlie_declaration_types::bytecode_mapping::{decoded_annotations, map_stub_member};
use vlie_declaration_types::{MemberDecl, MemberDeclKind, ParamDecl};
use vlie_item_tree::{Annotation, AnnotationArgument, Modifiers, Name, Visibility};

use super::names;

const METHOD: MemberKind = MemberKind::Method {
    is_static: false,
    is_default: false,
    is_vararg: false,
};

fn property_kind(is_var: bool) -> MemberKind {
    MemberKind::Property {
        is_static: false,
        is_var,
        is_const: false,
        is_lateinit: false,
        getter: None,
        setter: None,
        backing_field: None,
    }
}

fn member(kind: MemberKind, kotlin_info: Option<KotlinMemberInfo>) -> MemberStub {
    MemberStub {
        name: "m".into(),
        kind,
        kotlin_info,
        ..MemberStub::default()
    }
}

fn function() -> KotlinFunction {
    KotlinFunction {
        name: "m".into(),
        visibility: KotlinVisibility::Public,
        modality: KotlinModality::Final,
        member_kind: KotlinMemberKind::Declaration,
        modifiers: KotlinModifiers::default(),
        type_parameters: Vec::new(),
        receiver: None,
        context_receivers: Vec::new(),
        context_parameters: Vec::new(),
        value_parameters: Vec::new(),
        return_type: KotlinType::class("kotlin.Unit"),
        contract: None,
        jvm_signature: None,
        annotations: Vec::new(),
        hidden_api_since: None,
    }
}

fn property() -> KotlinProperty {
    KotlinProperty {
        name: "m".into(),
        visibility: KotlinVisibility::Public,
        modality: KotlinModality::Final,
        member_kind: KotlinMemberKind::Declaration,
        modifiers: KotlinModifiers::default(),
        type_parameters: Vec::new(),
        receiver: None,
        context_receivers: Vec::new(),
        context_parameters: Vec::new(),
        return_type: KotlinType::class("kotlin.Int"),
        getter: None,
        getter_contract: None,
        setter: None,
        setter_parameter: None,
        jvm: JvmPropertySignature::default(),
        annotations: Vec::new(),
        hidden_api_since: None,
    }
}

fn constructor() -> KotlinConstructor {
    KotlinConstructor {
        visibility: KotlinVisibility::Public,
        is_secondary: false,
        value_parameters: Vec::new(),
        jvm_signature: None,
        annotations: Vec::new(),
        hidden_api_since: None,
    }
}

fn accessor(visibility: KotlinVisibility) -> KotlinAccessor {
    KotlinAccessor {
        visibility,
        modality: KotlinModality::Final,
        is_not_default: false,
        is_external: false,
        is_inline: false,
        annotations: Vec::new(),
    }
}

fn annotation(class: &str) -> KotlinAnnotation {
    KotlinAnnotation {
        class: class.into(),
        arguments: Vec::new(),
    }
}

fn of_function(function: KotlinFunction) -> Option<KotlinMemberInfo> {
    Some(KotlinMemberInfo::Function(Box::new(function)))
}

fn of_property(property: KotlinProperty) -> Option<KotlinMemberInfo> {
    Some(KotlinMemberInfo::Property(Box::new(property)))
}

fn of_constructor(constructor: KotlinConstructor) -> Option<KotlinMemberInfo> {
    Some(KotlinMemberInfo::Constructor(Box::new(constructor)))
}

fn kind_and_modifiers(kind: MemberKind) -> (MemberDeclKind, Modifiers) {
    let declared = map_stub_member(&member(kind, None), 0);
    (declared.kind, declared.modifiers)
}

fn plain_method(is_default: bool) -> MemberDeclKind {
    MemberDeclKind::Method {
        params: Box::default(),
        receiver_type_index: None,
        is_default,
    }
}

fn plain_property(is_var: bool) -> MemberDeclKind {
    MemberDeclKind::Property {
        is_var,
        has_custom_getter: false,
        has_custom_setter: false,
        has_delegate: false,
        receiver_type_index: None,
    }
}

#[test]
fn a_java_member_keeps_its_name_index_visibility_and_modality() {
    let stub = MemberStub {
        name: "close".into(),
        visibility: StubVisibility::Package,
        modality: Modality::Abstract,
        ..MemberStub::default()
    };
    assert_eq!(
        map_stub_member(&stub, 7),
        MemberDecl {
            name: Name::new("close"),
            kind: plain_method(false),
            visibility: Visibility::PackagePrivate,
            modifiers: Modifiers::ABSTRACT,
            annotations: Box::default(),
            member_index: 7,
            source_location: None,
            setter_visibility: None,
        }
    );
}

/// `ACC_VARARGS` is a flag of the method on the JVM (JVMS 4.6).
#[test]
fn the_class_file_flags_of_a_member_become_modifiers() {
    let method = |is_static, is_default, is_vararg| MemberKind::Method {
        is_static,
        is_default,
        is_vararg,
    };
    let field = |is_static, is_volatile| MemberKind::Field {
        is_static,
        is_volatile,
    };
    let plain_field = || MemberDeclKind::Field { is_const: false };
    let plain_constructor = || MemberDeclKind::Constructor {
        params: Box::default(),
    };
    let property = |is_static, is_const, is_lateinit| MemberKind::Property {
        is_static,
        is_var: is_lateinit,
        is_const,
        is_lateinit,
        getter: None,
        setter: None,
        backing_field: None,
    };
    for (kind, expected, modifiers) in [
        (METHOD, plain_method(false), Modifiers::EMPTY),
        (
            method(true, false, false),
            plain_method(false),
            Modifiers::STATIC,
        ),
        (
            method(false, true, false),
            plain_method(true),
            Modifiers::EMPTY,
        ),
        (
            method(false, false, true),
            plain_method(false),
            Modifiers::VARARG,
        ),
        (
            method(true, false, true),
            plain_method(false),
            Modifiers::STATIC | Modifiers::VARARG,
        ),
        (
            MemberKind::Constructor { is_vararg: false },
            plain_constructor(),
            Modifiers::EMPTY,
        ),
        (
            MemberKind::Constructor { is_vararg: true },
            plain_constructor(),
            Modifiers::VARARG,
        ),
        (field(false, false), plain_field(), Modifiers::EMPTY),
        (field(true, false), plain_field(), Modifiers::STATIC),
        (field(false, true), plain_field(), Modifiers::VOLATILE),
        (
            MemberKind::EnumConstant,
            MemberDeclKind::EnumConstant,
            Modifiers::EMPTY,
        ),
        (
            property(false, false, false),
            plain_property(false),
            Modifiers::EMPTY,
        ),
        (
            property(true, false, false),
            plain_property(false),
            Modifiers::STATIC,
        ),
        (
            property(false, true, false),
            plain_property(false),
            Modifiers::CONST,
        ),
        (
            property(false, false, true),
            plain_property(true),
            Modifiers::LATEINIT,
        ),
    ] {
        assert_eq!(
            kind_and_modifiers(kind.clone()),
            (expected, modifiers),
            "{kind:?}"
        );
    }
}

#[test]
fn a_kotlin_modifier_is_read_from_a_function_and_from_a_property() {
    for (flag, modifier) in [
        (KotlinModifiers::SUSPEND, Modifiers::SUSPEND),
        (KotlinModifiers::OPERATOR, Modifiers::OPERATOR),
        (KotlinModifiers::INFIX, Modifiers::INFIX),
        (KotlinModifiers::INLINE, Modifiers::INLINE),
        (KotlinModifiers::TAILREC, Modifiers::TAILREC),
        (KotlinModifiers::EXTERNAL, Modifiers::EXTERNAL),
        (KotlinModifiers::EXPECT, Modifiers::EXPECT),
        // The class-file record of a property says these itself.
        (KotlinModifiers::VAR, Modifiers::EMPTY),
        (KotlinModifiers::HAS_CONSTANT, Modifiers::EMPTY),
    ] {
        let of_fun = of_function(KotlinFunction {
            modifiers: flag,
            ..function()
        });
        let of_val = of_property(KotlinProperty {
            modifiers: flag,
            ..property()
        });
        for (kind, info) in [(METHOD, of_fun), (property_kind(false), of_val)] {
            let declared = map_stub_member(&member(kind, info), 0);
            assert_eq!(declared.modifiers, modifier, "{flag:?}");
        }
    }
    let both = of_function(KotlinFunction {
        modifiers: KotlinModifiers::INFIX.with(KotlinModifiers::OPERATOR, true),
        ..function()
    });
    assert_eq!(
        map_stub_member(&member(METHOD, both), 0).modifiers,
        Modifiers::INFIX | Modifiers::OPERATOR
    );
}

/// A smart cast of a property depends on whether a subclass can override it.
#[test]
fn only_an_open_property_is_marked_open() {
    for modality in [
        KotlinModality::Final,
        KotlinModality::Open,
        KotlinModality::Abstract,
        KotlinModality::Sealed,
    ] {
        let info = of_property(KotlinProperty {
            modality,
            ..property()
        });
        let declared = map_stub_member(&member(property_kind(false), info), 0);
        assert_eq!(
            declared.modifiers.contains(Modifiers::OPEN),
            modality == KotlinModality::Open,
            "{modality:?}"
        );
    }
    let info = of_function(KotlinFunction {
        modality: KotlinModality::Open,
        ..function()
    });
    let declared = map_stub_member(&member(METHOD, info), 0);
    assert_eq!(declared.modifiers, Modifiers::EMPTY);
}

#[test]
fn the_parameters_of_a_function_and_a_constructor_come_from_metadata() {
    let parameter = |name: &str, vararg: bool, declares_default| KotlinValueParameter {
        name: name.into(),
        ty: KotlinType::class("kotlin.Int"),
        vararg_element_type: vararg.then(|| KotlinType::class("kotlin.Int")),
        declares_default,
        crossinline: false,
        noinline: false,
        annotations: Vec::new(),
    };
    let written = || {
        vec![
            parameter("a", false, false),
            parameter("b", false, true),
            parameter("c", true, false),
        ]
    };
    let expected = [("a", false, false), ("b", true, false), ("c", false, true)].map(
        |(name, has_default, is_vararg)| ParamDecl {
            name: Name::new(name),
            has_default,
            is_vararg,
        },
    );
    let of_fun = of_function(KotlinFunction {
        value_parameters: written(),
        ..function()
    });
    let of_new = of_constructor(KotlinConstructor {
        value_parameters: written(),
        ..constructor()
    });
    for (kind, info) in [
        (METHOD, of_fun),
        (MemberKind::Constructor { is_vararg: false }, of_new),
    ] {
        match map_stub_member(&member(kind, info), 0).kind {
            MemberDeclKind::Method { params, .. } | MemberDeclKind::Constructor { params } => {
                assert_eq!(*params, expected);
            }
            other => panic!("a callable member: {other:?}"),
        }
    }
    // The bridge of default arguments and an accessor have parameters that
    // no Kotlin declaration names.
    for info in [
        KotlinMemberInfo::DefaultBridge { of: "m".into() },
        KotlinMemberInfo::PropertyPart {
            property: "p".into(),
            role: KotlinPropertyRole::Getter,
        },
    ] {
        let declared = map_stub_member(&member(METHOD, Some(info)), 0);
        assert_eq!(declared.kind, plain_method(false));
        assert!(declared.annotations.is_empty());
    }
}

#[test]
fn an_extension_member_has_a_receiver() {
    let receiver = || Some(KotlinType::class("kotlin.String"));
    let of_fun = of_function(KotlinFunction {
        receiver: receiver(),
        ..function()
    });
    let of_val = of_property(KotlinProperty {
        receiver: receiver(),
        ..property()
    });
    for (kind, info) in [(METHOD, of_fun), (property_kind(false), of_val)] {
        match map_stub_member(&member(kind, info), 0).kind {
            MemberDeclKind::Method {
                receiver_type_index,
                ..
            }
            | MemberDeclKind::Property {
                receiver_type_index,
                ..
            } => assert_eq!(receiver_type_index, Some(0)),
            other => panic!("a function or property: {other:?}"),
        }
    }
}

#[test]
fn a_property_reads_its_accessors_and_delegate_from_metadata() {
    let custom = || {
        Some(KotlinAccessor {
            is_not_default: true,
            ..accessor(KotlinVisibility::Public)
        })
    };
    let default = || Some(accessor(KotlinVisibility::Public));
    let delegated = KotlinModifiers::DELEGATED;
    for (getter, setter, modifiers, expected) in [
        (None, None, KotlinModifiers::default(), [false; 3]),
        (default(), default(), KotlinModifiers::default(), [false; 3]),
        (
            custom(),
            default(),
            KotlinModifiers::default(),
            [true, false, false],
        ),
        (
            default(),
            custom(),
            KotlinModifiers::default(),
            [false, true, false],
        ),
        (default(), None, delegated, [false, false, true]),
    ] {
        let info = of_property(KotlinProperty {
            getter,
            setter,
            modifiers,
            ..property()
        });
        let [has_custom_getter, has_custom_setter, has_delegate] = expected;
        assert_eq!(
            map_stub_member(&member(property_kind(true), info), 0).kind,
            MemberDeclKind::Property {
                is_var: true,
                has_custom_getter,
                has_custom_setter,
                has_delegate,
                receiver_type_index: None,
            }
        );
    }
}

#[test]
fn a_setter_has_a_visibility_of_its_own() {
    for (written, expected) in [
        (KotlinVisibility::Public, Visibility::Public),
        (KotlinVisibility::Internal, Visibility::Internal),
        (KotlinVisibility::Protected, Visibility::Protected),
        (KotlinVisibility::Private, Visibility::Private),
        (KotlinVisibility::PrivateToThis, Visibility::Private),
        (KotlinVisibility::Local, Visibility::Private),
    ] {
        let info = of_property(KotlinProperty {
            getter: Some(accessor(KotlinVisibility::Public)),
            setter: Some(accessor(written)),
            ..property()
        });
        let declared = map_stub_member(&member(property_kind(true), info), 0);
        assert_eq!(declared.setter_visibility, Some(expected), "{written:?}");
        assert_eq!(declared.visibility, Visibility::Public);
    }
    let read_only = of_property(KotlinProperty {
        getter: Some(accessor(KotlinVisibility::Private)),
        ..property()
    });
    let declared = map_stub_member(&member(property_kind(false), read_only), 0);
    assert_eq!(declared.setter_visibility, None);
}

fn annotation_names(member: &MemberDecl) -> Vec<&str> {
    member.annotations.iter().map(|a| a.name.as_str()).collect()
}

/// A property shows an annotation of its getter as its own, once, and never
/// one of its setter.
#[test]
fn a_member_has_the_annotations_of_its_declaration() {
    let all = |names: &[&str]| names.iter().copied().map(annotation).collect::<Vec<_>>();
    let getter = KotlinAccessor {
        annotations: all(&["p.Both", "p.Getter", "q.Own"]),
        ..accessor(KotlinVisibility::Public)
    };
    let setter = KotlinAccessor {
        annotations: all(&["p.Setter"]),
        ..accessor(KotlinVisibility::Public)
    };
    let of_val = of_property(KotlinProperty {
        annotations: all(&["p.Own", "p.Both"]),
        getter: Some(getter),
        setter: Some(setter),
        ..property()
    });
    let declared = map_stub_member(&member(property_kind(true), of_val), 0);
    assert_eq!(
        annotation_names(&declared),
        ["Own", "Both", "Getter", "Own"]
    );
    assert_eq!(
        declared.annotations[3].qualifier,
        Some(names(&["q"])),
        "q.Own is another annotation than p.Own"
    );

    let of_fun = of_function(KotlinFunction {
        annotations: all(&["p.A", "p.B"]),
        ..function()
    });
    let of_new = of_constructor(KotlinConstructor {
        annotations: all(&["p.A", "p.B"]),
        ..constructor()
    });
    for (kind, info) in [
        (METHOD, of_fun),
        (MemberKind::Constructor { is_vararg: false }, of_new),
    ] {
        let declared = map_stub_member(&member(kind, info), 0);
        assert_eq!(annotation_names(&declared), ["A", "B"]);
    }
}

#[test]
fn an_annotation_name_is_split_into_its_package_and_binary_name() {
    for (class, qualifier, name) in [
        ("kotlin.Deprecated", Some(names(&["kotlin"])), "Deprecated"),
        ("a.b.C", Some(names(&["a", "b"])), "C"),
        ("Top", None, "Top"),
        // A lookup by binary name takes the nested class as it is written.
        ("p.Outer$Marker", Some(names(&["p"])), "Outer$Marker"),
    ] {
        assert_eq!(
            *decoded_annotations(&[annotation(class)]),
            [Annotation {
                name: Name::new(name),
                qualifier,
                arguments: Box::default(),
                use_site: None,
            }],
            "{class}"
        );
    }
    assert!(decoded_annotations(&[]).is_empty());
}

#[test]
fn an_annotation_argument_keeps_the_one_kind_of_value_it_has() {
    use KotlinAnnotationValue as Value;
    let empty = || AnnotationArgument {
        name: Some(Name::new("value")),
        class_literal: None,
        enum_constant: None,
        boolean: None,
        number: None,
        string_value: None,
        elements: None,
        annotation: None,
    };
    let class = |array_dimensions| Value::Class {
        class: "p.A".into(),
        array_dimensions,
    };
    for (value, expected) in [
        (
            Value::Enum {
                class: "kotlin.DeprecationLevel".into(),
                entry: "ERROR".into(),
            },
            AnnotationArgument {
                enum_constant: Some(Name::new("ERROR")),
                ..empty()
            },
        ),
        (
            class(0),
            AnnotationArgument {
                class_literal: Some(names(&["p", "A"])),
                ..empty()
            },
        ),
        // `Array<A>::class` isn't the class `A`.
        (class(1), empty()),
        (
            Value::Boolean(false),
            AnnotationArgument {
                boolean: Some(false),
                ..empty()
            },
        ),
        (
            Value::String("text".into()),
            AnnotationArgument {
                string_value: Some("text".into()),
                ..empty()
            },
        ),
    ] {
        let written = KotlinAnnotation {
            arguments: vec![("value".into(), value.clone())],
            ..annotation("p.Marker")
        };
        let decoded = decoded_annotations(&[written]);
        assert_eq!(*decoded[0].arguments, [expected], "{value:?}");
    }
    let several = KotlinAnnotation {
        arguments: vec![
            ("one".into(), Value::Boolean(true)),
            ("two".into(), Value::String("2".into())),
        ],
        ..annotation("p.Marker")
    };
    let decoded = decoded_annotations(&[several]);
    let order: Vec<_> = decoded[0]
        .arguments
        .iter()
        .map(|a| a.name.clone())
        .collect();
    assert_eq!(order, ["one", "two"].map(|name| Some(Name::new(name))));
}
