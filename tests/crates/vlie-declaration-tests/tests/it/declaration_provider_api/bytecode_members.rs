// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The signature and Kotlin facts of each class-file member.

use std::sync::Arc;

use vlie_binary_declarations::kotlin_model::{
    KotlinAccessor, KotlinAnnotation, KotlinAnnotationValue, KotlinContract, KotlinContractExpr,
    KotlinEffect, KotlinEffectKind, KotlinInvocationKind, KotlinMemberInfo, KotlinMemberKind,
    KotlinModality, KotlinModifiers, KotlinPropertyRole, KotlinType, KotlinVisibility,
};
use vlie_binary_declarations::{
    ClassStub, ConstantValue, JavaTypeAnnotation, MemberKind, MemberNullability, MemberSignature,
    MemberStub, TypeParam, TypeRef as StubRef,
};
use vlie_declaration_index::TypeDecl;
use vlie_declaration_index::decl_provider::{KotlinApiAvailability, SinceKotlinVersion};
use vlie_declaration_types::{ContractEffect, InlineParamKind};
use vlie_salsa::TestDb;

use super::{
    field, function_member, kotlin_constructor, kotlin_function, kotlin_parameter, kotlin_property,
    kotlin_stub, kt, method, property_kind, show, shown, stub, stub_decl,
};

fn java(members: Vec<MemberStub>) -> Arc<TypeDecl> {
    stub_decl(ClassStub {
        members,
        ..stub("p.C")
    })
}

fn kotlin(members: Vec<MemberStub>) -> Arc<TypeDecl> {
    stub_decl(ClassStub {
        members,
        ..kotlin_stub("p.C", |_| {})
    })
}

fn with_info(name: &str, info: KotlinMemberInfo) -> MemberStub {
    MemberStub {
        kotlin_info: Some(info),
        ..method(name)
    }
}

/// `<T extends p.B> p.A m(int first, p.A) throws p.E`
fn signature_member() -> MemberStub {
    MemberStub {
        signature: MemberSignature {
            type_params: vec![TypeParam {
                name: "T".into(),
                bounds: vec![StubRef::simple("p.B")],
            }],
            param_types: vec![StubRef::simple("int"), StubRef::simple("p.A")],
            param_names: Box::new([Some("first".into()), None]),
            return_type: Some(StubRef::simple("p.A")),
            throws: vec![StubRef::simple("p.E")],
        },
        ..method("m")
    }
}

#[test]
fn a_signature_is_read_part_by_part_and_ends_with_the_members() {
    let db = TestDb::new();
    let db = db.db();
    let decl = java(vec![signature_member(), method("<init>")]);

    assert_eq!(decl.member_param_count(db, 0), Some(2));
    assert_eq!(shown(&decl.member_param_type_refs(db, 0)), ["int", "p.A"]);
    assert_eq!(decl.member_param_names(0), [Some("first".into()), None]);
    assert_eq!(
        decl.member_type_ref(db, 0).as_ref().map(show).as_deref(),
        Some("p.A")
    );
    assert_eq!(
        decl.member_throws(db, 0).map(|t| shown(&t)),
        Some(vec!["p.E".to_owned()])
    );
    let own = decl
        .member_generic_signature(db, 0)
        .expect("type parameters");
    assert_eq!((own.len(), own[0].name.as_str()), (1, "T"));
    assert_eq!(shown(&own[0].bounds), ["p.B"]);
    assert!(!own[0].is_reified);

    // A member without any of the parts.
    assert_eq!(decl.member_param_count(db, 1), Some(0));
    assert!(decl.member_param_type_refs(db, 1).is_empty());
    assert!(decl.member_param_names(1).is_empty());
    assert_eq!(decl.member_type_ref(db, 1), None);
    assert_eq!(decl.member_throws(db, 1).as_deref(), Some(&[][..]));
    assert!(decl.member_generic_signature(db, 1).is_none());

    // No member at all.
    assert_eq!(decl.member_param_count(db, 2), None);
    assert!(decl.member_param_type_refs(db, 2).is_empty());
    assert!(decl.member_param_names(2).is_empty());
    assert_eq!(decl.member_type_ref(db, 2), None);
    assert_eq!(decl.member_throws(db, 2), None);
    assert!(decl.member_generic_signature(db, 2).is_none());
    assert!(decl.java_member_nullability_info(db, 2).is_none());
    assert_eq!(decl.member_constant(db, 2), None);
    assert!(!decl.member_is_kotlin_property(db, 2));
    assert!(!decl.member_is_kotlin_synthetic_or_property_part(db, 2));
    assert_eq!(decl.member_kotlin_param_shape(db, 2), None);
    assert!(decl.member_kotlin_value_params(db, 2).is_none());
    assert!(decl.member_contract(db, 2).is_empty());
    assert_eq!(decl.member_inline_param_kind(db, 2, 0), None);
    assert_eq!(
        decl.member_kotlin_api_availability(db, 2),
        KotlinApiAvailability::ALWAYS
    );
}

#[test]
fn a_stated_nullness_wins_over_the_default_of_the_class() {
    let db = TestDb::new();
    let db = db.db();
    // `@Nonnull(when = UNKNOWN)` takes the type out of the default.
    let unspecified = JavaTypeAnnotation {
        fqn: "javax.annotation.Nonnull".into(),
        when: Some("UNKNOWN".into()),
    };
    let read = |marked: bool, nullability, annotations: Vec<JavaTypeAnnotation>| {
        let mut member = signature_member();
        member.signature.param_types.push(StubRef::simple("p.A"));
        member.nullability = nullability;
        member.type_annotations = annotations.clone();
        member.param_nullability = vec![MemberNullability::Unknown, nullability];
        member.param_type_annotations = vec![Vec::new(), annotations];
        let mut class = stub("p.C");
        if marked {
            class.nullability_scope_annotations =
                vec!["org.jspecify.annotations.NullMarked".into()];
        }
        class.members = vec![member];
        let decl = stub_decl(class);
        let result = decl.member_type_ref(db, 0).expect("a return type");
        format!(
            "{}: {}",
            show(&result),
            shown(&decl.member_param_type_refs(db, 0)).join(", ")
        )
    };
    let plain = Vec::new;
    assert_eq!(
        read(false, MemberNullability::Unknown, plain()),
        "p.A: int, p.A, p.A"
    );
    assert_eq!(
        read(true, MemberNullability::Unknown, plain()),
        "p.A!: int, p.A!, p.A!"
    );
    assert_eq!(
        read(true, MemberNullability::Nullable, plain()),
        "p.A?: int, p.A?, p.A!"
    );
    assert_eq!(
        read(false, MemberNullability::NonNull, plain()),
        "p.A!: int, p.A!, p.A"
    );
    assert_eq!(
        read(true, MemberNullability::Checked, plain()),
        "p.A!: int, p.A!, p.A!"
    );
    assert_eq!(
        read(true, MemberNullability::Unknown, vec![unspecified]),
        "p.A: int, p.A, p.A!"
    );
}

#[test]
fn an_enum_constant_is_a_non_null_instance_of_its_enum() {
    let db = TestDb::new();
    let db = db.db();
    let constant = || MemberStub {
        kind: MemberKind::EnumConstant,
        ..field("A", StubRef::simple("p.Wrong"), true)
    };
    for decl in [java(vec![constant()]), kotlin(vec![constant()])] {
        let ty = decl.member_type_ref(db, 0).expect("a type");
        assert_eq!(show(&ty), "p.C!");
        assert!(decl.java_member_nullability_info(db, 0).is_none());
    }
}

#[test]
fn a_constant_needs_a_field_of_a_plain_type() {
    let db = TestDb::new();
    let db = db.db();
    let class = |member: MemberStub| {
        stub_decl(ClassStub {
            members: vec![member],
            field_constants: vec![("V".into(), ConstantValue::Int(1))],
            ..stub("p.C")
        })
    };
    let int = || StubRef::simple("int");
    assert!(
        class(field("V", int(), true))
            .member_constant(db, 0)
            .is_some()
    );
    for (case, member) in [
        ("another name", field("W", int(), true)),
        ("an array", field("V", StubRef::array(int(), 1), true)),
        ("a method", method("V")),
        (
            "a type of another constant",
            field("V", StubRef::simple("long"), true),
        ),
        (
            "no type",
            MemberStub {
                signature: MemberSignature::default(),
                ..field("V", int(), true)
            },
        ),
    ] {
        assert_eq!(class(member).member_constant(db, 0), None, "{case}");
    }
}

#[test]
fn only_a_java_member_reports_the_annotations_of_its_types() {
    let db = TestDb::new();
    let db = db.db();
    let annotation = JavaTypeAnnotation {
        fqn: "q.Nullable".into(),
        when: None,
    };
    let member = |result: Option<&str>| {
        let mut member = signature_member();
        member.signature.return_type = result.map(StubRef::simple);
        member.type_annotations = vec![annotation.clone()];
        member.param_type_annotations = vec![Vec::new(), vec![annotation.clone()]];
        member
    };
    let info = java(vec![member(Some("p.A"))])
        .java_member_nullability_info(db, 0)
        .expect("a Java member");
    assert_eq!(info.member.as_slice(), std::slice::from_ref(&annotation));
    assert_eq!(info.params, [Vec::new(), vec![annotation.clone()]]);
    assert!(!info.return_is_primitive);
    assert_eq!(info.params_are_primitive, [true, false]);

    for (result, primitive) in [
        (Some("void"), true),
        (Some("boolean"), true),
        (Some("java.lang.Integer"), false),
        (None, false),
    ] {
        let info = java(vec![member(result)])
            .java_member_nullability_info(db, 0)
            .expect("a Java member");
        assert_eq!(info.return_is_primitive, primitive, "{result:?}");
    }
    assert!(
        kotlin(vec![member(Some("p.A"))])
            .java_member_nullability_info(db, 0)
            .is_none()
    );
}

#[test]
fn a_field_is_a_property_when_a_property_names_it() {
    let db = TestDb::new();
    let db = db.db();
    let members = || {
        vec![
            MemberStub {
                name: "size".into(),
                kind: property_kind(false, Some("size$1")),
                ..MemberStub::default()
            },
            field("size$1", StubRef::simple("int"), false),
            field("other", StubRef::simple("int"), false),
            method("size$1"),
        ]
    };
    let answers = |decl: &TypeDecl| [0, 1, 2, 3].map(|i| decl.member_is_kotlin_property(db, i));
    assert_eq!(answers(&kotlin(members())), [true, true, false, false]);
    assert_eq!(answers(&java(members())), [false; 4]);
}

#[test]
fn accessors_and_synthesized_functions_are_no_source_functions() {
    let db = TestDb::new();
    let db = db.db();
    let mut synthesized = kotlin_function("copy");
    synthesized.member_kind = KotlinMemberKind::Synthesized;
    let mut delegated = kotlin_function("run");
    delegated.member_kind = KotlinMemberKind::Delegation;
    let decl = kotlin(vec![
        with_info(
            "getSize",
            KotlinMemberInfo::PropertyPart {
                property: "size".into(),
                role: KotlinPropertyRole::Getter,
            },
        ),
        function_member(synthesized),
        function_member(delegated),
        with_info(
            "f$default",
            KotlinMemberInfo::DefaultBridge { of: "f".into() },
        ),
        method("unlisted"),
    ]);
    assert_eq!(
        [0, 1, 2, 3, 4].map(|i| decl.member_is_kotlin_synthetic_or_property_part(db, i)),
        [true, true, false, false, false]
    );
}

#[test]
fn metadata_describes_the_value_parameters_of_functions_and_constructors() {
    let db = TestDb::new();
    let db = db.db();
    let mut with_default = kotlin_parameter("limit", kt("kotlin.Int"));
    with_default.declares_default = true;
    let mut rest = kotlin_parameter("rest", kt("kotlin.IntArray"));
    rest.vararg_element_type = Some(kt("kotlin.Int"));
    let mut function = kotlin_function("f");
    function.receiver = Some(kt("p.R"));
    function.value_parameters = vec![with_default.clone(), rest];
    let decl = kotlin(vec![
        function_member(function),
        with_info(
            "<init>",
            KotlinMemberInfo::Constructor(Box::new(kotlin_constructor(vec![with_default]))),
        ),
        with_info(
            "size",
            KotlinMemberInfo::Property(Box::new(kotlin_property("size", kt("kotlin.Int")))),
        ),
        function_member(kotlin_function("g")),
    ]);
    let parameters = |index| {
        decl.member_kotlin_value_params(db, index)
            .map(|parameters| {
                parameters
                    .iter()
                    .map(|p| format!("{} {} {}", p.name, p.has_default, p.is_vararg))
                    .collect::<Vec<_>>()
                    .join(", ")
            })
    };
    assert_eq!(
        parameters(0).as_deref(),
        Some("limit true false, rest false true")
    );
    assert_eq!(parameters(1).as_deref(), Some("limit true false"));
    assert_eq!(parameters(2), None);
    assert_eq!(parameters(3).as_deref(), Some(""));
    assert_eq!(
        [0, 1, 2, 3].map(|i| decl.member_kotlin_param_shape(db, i)),
        [Some((true, 2)), None, None, Some((false, 0))]
    );
}

#[test]
fn an_inline_parameter_is_a_non_null_function_of_an_inline_function() {
    let db = TestDb::new();
    let db = db.db();
    let kind = |inline: bool, ty: KotlinType, edit: fn(&mut bool, &mut bool), index| {
        let mut parameter = kotlin_parameter("block", ty);
        edit(&mut parameter.noinline, &mut parameter.crossinline);
        let mut function = kotlin_function("f");
        function.modifiers = KotlinModifiers(0).with(KotlinModifiers::INLINE, inline);
        function.value_parameters = vec![parameter];
        kotlin(vec![function_member(function)]).member_inline_param_kind(db, 0, index)
    };
    let block = || kt("kotlin.Function0");
    let plain: fn(&mut bool, &mut bool) = |_, _| {};
    let crossinline: fn(&mut bool, &mut bool) = |_, crossinline| *crossinline = true;
    let noinline: fn(&mut bool, &mut bool) = |noinline, _| *noinline = true;
    use InlineParamKind::{Crossinline, Inline, Noinline, NonInline};
    assert_eq!(kind(true, block(), plain, 0), Some(Inline));
    assert_eq!(kind(true, block(), crossinline, 0), Some(Crossinline));
    assert_eq!(kind(true, block(), noinline, 0), Some(Noinline));
    assert_eq!(kind(false, block(), plain, 0), Some(NonInline));
    assert_eq!(kind(true, kt("kotlin.Int"), plain, 0), Some(NonInline));
    assert_eq!(
        kind(true, super::kt_nullable("kotlin.Function0"), plain, 0),
        Some(NonInline)
    );
    assert_eq!(kind(true, block(), plain, 1), None, "past the parameters");
    let property = with_info(
        "size",
        KotlinMemberInfo::Property(Box::new(kotlin_property("size", kt("kotlin.Int")))),
    );
    assert_eq!(
        kotlin(vec![property]).member_inline_param_kind(db, 0, 0),
        None
    );
}

#[test]
fn a_contract_comes_from_a_function_or_a_getter() {
    let db = TestDb::new();
    let db = db.db();
    let contract = KotlinContract {
        effects: vec![KotlinEffect {
            kind: KotlinEffectKind::CallsInPlace,
            arguments: vec![KotlinContractExpr {
                value_parameter: Some(1),
                ..KotlinContractExpr::default()
            }],
            conclusion: None,
            invocation_kind: Some(KotlinInvocationKind::ExactlyOnce),
        }],
    };
    let mut function = kotlin_function("f");
    function.contract = Some(contract.clone());
    let mut property = kotlin_property("size", kt("kotlin.Int"));
    property.getter_contract = Some(contract);
    let decl = kotlin(vec![
        function_member(function),
        with_info("size", KotlinMemberInfo::Property(Box::new(property))),
        function_member(kotlin_function("g")),
        with_info(
            "<init>",
            KotlinMemberInfo::Constructor(Box::new(kotlin_constructor(Vec::new()))),
        ),
    ]);
    for index in [0, 1] {
        assert!(
            matches!(
                decl.member_contract(db, index).as_ref(),
                [ContractEffect::CallsInPlace { .. }]
            ),
            "member {index}"
        );
    }
    for index in [2, 3] {
        assert!(decl.member_contract(db, index).is_empty(), "member {index}");
    }
}

#[test]
fn each_kind_of_member_has_the_api_version_of_its_declaration() {
    let db = TestDb::new();
    let db = db.db();
    let since = |version: &str| {
        vec![KotlinAnnotation {
            class: "kotlin.SinceKotlin".into(),
            arguments: vec![(
                "version".into(),
                KotlinAnnotationValue::String(version.into()),
            )],
        }]
    };
    let accessor = |version: &str| {
        Some(KotlinAccessor {
            visibility: KotlinVisibility::Public,
            modality: KotlinModality::Final,
            is_not_default: false,
            is_external: false,
            is_inline: false,
            annotations: since(version),
        })
    };
    let mut function = kotlin_function("f");
    function.annotations = since("2.1");
    let mut constructor = kotlin_constructor(Vec::new());
    constructor.annotations = since("1.9");
    constructor.hidden_api_since = Some((2, 0, 20));
    let mut property = kotlin_property("size", kt("kotlin.Int"));
    property.annotations = since("1.3");
    property.hidden_api_since = Some((1, 2, 0));
    property.getter = accessor("1.4");
    property.setter = accessor("1.5");
    let decl = kotlin(vec![
        function_member(function),
        with_info(
            "<init>",
            KotlinMemberInfo::Constructor(Box::new(constructor)),
        ),
        with_info("size", KotlinMemberInfo::Property(Box::new(property))),
        with_info(
            "getSize",
            KotlinMemberInfo::PropertyPart {
                property: "size".into(),
                role: KotlinPropertyRole::Getter,
            },
        ),
        with_info(
            "f$default",
            KotlinMemberInfo::DefaultBridge { of: "f".into() },
        ),
        method("unlisted"),
    ]);
    let version = |major, minor, patch| Some(SinceKotlinVersion::new(major, minor, patch));
    let of = |index| decl.member_kotlin_api_availability(db, index);
    let always = KotlinApiAvailability::ALWAYS;
    assert_eq!(
        of(0),
        KotlinApiAvailability {
            property: version(2, 1, 0),
            ..always
        }
    );
    // The later of the annotation and the hidden requirement counts.
    assert_eq!(
        of(1),
        KotlinApiAvailability {
            property: version(2, 0, 20),
            ..always
        }
    );
    assert_eq!(
        of(2),
        KotlinApiAvailability {
            property: version(1, 3, 0),
            getter: version(1, 4, 0),
            setter: version(1, 5, 0),
            hidden_since: None,
        }
    );
    assert_eq!([of(3), of(4), of(5)], [always; 3]);
}
