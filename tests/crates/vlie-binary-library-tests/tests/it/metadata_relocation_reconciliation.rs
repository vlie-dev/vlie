// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit and compiled-bytecode tests for `@kotlin.Metadata` reconciliation
//! under package-prepend and package-replacement relocations.

use smol_str::SmolStr;

use super::metadata_reconcile_fixtures::{enrich_constructors, enrich_members};
use vlie_binary_declarations::class_stub::{
    ClassStub, MemberKind, MemberSignature, MemberStub, Modality, TypeRef, Visibility,
};
use vlie_binary_declarations::kotlin_model::{
    JvmMemberSignature, JvmPropertySignature, KotlinAccessor, KotlinConstructor, KotlinFunction,
    KotlinMemberInfo, KotlinMemberKind, KotlinModality, KotlinModifiers, KotlinProperty,
    KotlinPropertyRole, KotlinType, KotlinValueParameter, KotlinVisibility,
};
use vlie_metadata_kotlin::kotlin_metadata::{DiscardedJvmMethod, jvm_accessor_names};

fn method_stub(name: &str, desc: &str, params: Vec<TypeRef>) -> MemberStub {
    MemberStub {
        name: SmolStr::new(name),
        kind: MemberKind::Method {
            is_static: false,
            is_default: false,
            is_vararg: false,
        },
        visibility: Visibility::Public,
        modality: Modality::Final,
        signature: MemberSignature {
            param_types: params,
            return_type: Some(TypeRef::simple("void")),
            ..MemberSignature::default()
        },
        jvm_descriptor: SmolStr::new(desc),
        ..MemberStub::default()
    }
}

fn kt_fn(name: &str, jvm_name: &str, desc: &str, arity: usize) -> KotlinFunction {
    KotlinFunction {
        name: SmolStr::new(name),
        visibility: KotlinVisibility::Public,
        modality: KotlinModality::Final,
        member_kind: KotlinMemberKind::Declaration,
        modifiers: KotlinModifiers::default(),
        type_parameters: Vec::new(),
        receiver: None,
        context_receivers: Vec::new(),
        context_parameters: Vec::new(),
        value_parameters: (0..arity)
            .map(|i| KotlinValueParameter {
                name: SmolStr::new(format!("p{i}")),
                ty: KotlinType::class("kotlin.Any"),
                vararg_element_type: None,
                declares_default: false,
                crossinline: false,
                noinline: false,
                annotations: Vec::new(),
            })
            .collect(),
        return_type: KotlinType::class("kotlin.Unit"),
        contract: None,
        jvm_signature: Some(JvmMemberSignature {
            name: SmolStr::new(jvm_name),
            desc: SmolStr::new(desc),
        }),
        annotations: Vec::new(),
        hidden_api_since: None,
    }
}

fn kt_ctor(desc: &str, arity: usize) -> KotlinConstructor {
    KotlinConstructor {
        visibility: KotlinVisibility::Public,
        is_secondary: false,
        value_parameters: (0..arity)
            .map(|i| KotlinValueParameter {
                name: SmolStr::new(format!("p{i}")),
                ty: KotlinType::class("kotlin.Any"),
                vararg_element_type: None,
                declares_default: false,
                crossinline: false,
                noinline: false,
                annotations: Vec::new(),
            })
            .collect(),
        jvm_signature: Some(JvmMemberSignature {
            name: SmolStr::new("<init>"),
            desc: SmolStr::new(desc),
        }),
        annotations: Vec::new(),
        hidden_api_since: None,
    }
}

fn kt_prop(name: &str, var: bool, getter_desc: &str) -> KotlinProperty {
    let accessor = KotlinAccessor {
        visibility: KotlinVisibility::Public,
        modality: KotlinModality::Final,
        is_not_default: false,
        is_external: false,
        is_inline: false,
        annotations: Vec::new(),
    };
    let (get_name, _set_name) = jvm_accessor_names(name);
    KotlinProperty {
        name: SmolStr::new(name),
        visibility: KotlinVisibility::Public,
        modality: KotlinModality::Final,
        member_kind: KotlinMemberKind::Declaration,
        modifiers: KotlinModifiers::default().with(KotlinModifiers::VAR, var),
        type_parameters: Vec::new(),
        receiver: None,
        context_receivers: Vec::new(),
        context_parameters: Vec::new(),
        return_type: KotlinType::class("shaded.pkg.ErrorListener"),
        getter: Some(accessor.clone()),
        getter_contract: None,
        setter: var.then_some(accessor),
        setter_parameter: None,
        jvm: JvmPropertySignature {
            getter: Some(JvmMemberSignature {
                name: get_name,
                desc: SmolStr::new(getter_desc),
            }),
            setter: None,
            field: None,
            synthetic_method: None,
            delegate_method: None,
        },
        annotations: Vec::new(),
        hidden_api_since: None,
    }
}

/// Both relocated descriptors are viable, but neither establishes which
/// package the metadata's parameter came from. A same-name JVM sibling
/// whose parameter has an incompatible shape is not a recovery candidate.
#[test]
fn ambiguous_relocation_keeps_only_matching_candidates() {
    let mut stub = ClassStub::new("test.S".into());
    stub.members = vec![
        method_stub("f", "(Lfirst/Foo;)V", vec![TypeRef::simple("first.Foo")]),
        method_stub("f", "(Lsecond/Foo;)V", vec![TypeRef::simple("second.Foo")]),
        method_stub("f", "(I)V", vec![TypeRef::simple("int")]),
        method_stub("f", "(J)V", vec![TypeRef::simple("long")]),
    ];
    enrich_members(
        &mut stub,
        &[
            kt_fn("f", "f", "(Lorig/Foo;)V", 1),
            kt_fn("f", "f", "(J)V", 1),
        ],
        &[],
        false,
        &[],
    );
    assert_eq!(stub.ambiguous_kotlin_function_members, vec![0, 1]);
    assert_eq!(stub.members.len(), 4);
    assert!(
        stub.members[..3]
            .iter()
            .all(|member| member.kotlin_info.is_none())
    );
    assert!(matches!(
        stub.members[3].kotlin_info,
        Some(KotlinMemberInfo::Function(_))
    ));
}

/// Replacement relocation (`orig/pkg` -> `shaded/pkg`) on `fun <T : Int> f(t: T, x: Foo)`
/// compiles to `(ILshaded/pkg/Foo;)V` with unrelocated metadata `(ILorig/pkg/Foo;)V`.
#[test]
fn replacement_relocation_matches_primitive_bounded_type_param() {
    let mut stub = ClassStub::new(SmolStr::from("shaded.pkg.Host"));
    stub.members.push(method_stub(
        "f",
        "(ILshaded/pkg/Foo;)V",
        vec![TypeRef::simple("int"), TypeRef::simple("shaded.pkg.Foo")],
    ));
    let func = kt_fn("f", "f", "(ILorig/pkg/Foo;)V", 2);
    enrich_members(&mut stub, &[func], &[], false, &[]);

    assert_eq!(stub.members.len(), 1);
    assert!(matches!(
        &stub.members[0].kotlin_info,
        Some(KotlinMemberInfo::Function(f))
            if f.jvm_signature.as_ref().is_some_and(|s| s.desc == "(ILshaded/pkg/Foo;)V")
    ));
}

/// Replacement relocation on `fun <T> f(t: T, x: Foo) where T : Iface, T : Klass`
/// compiles to `(Lshaded/pkg/Klass;Lshaded/pkg/Foo;)V` (class bound beats interface bound).
#[test]
fn replacement_relocation_matches_class_and_interface_bounded_type_param() {
    let mut stub = ClassStub::new(SmolStr::from("shaded.pkg.Host"));
    stub.members.push(method_stub(
        "f",
        "(Lshaded/pkg/Klass;Lshaded/pkg/Foo;)V",
        vec![
            TypeRef::simple("shaded.pkg.Klass"),
            TypeRef::simple("shaded.pkg.Foo"),
        ],
    ));
    let func = kt_fn("f", "f", "(Lorig/pkg/Klass;Lorig/pkg/Foo;)V", 2);
    enrich_members(&mut stub, &[func], &[], false, &[]);

    assert_eq!(stub.members.len(), 1);
    assert!(matches!(
        &stub.members[0].kotlin_info,
        Some(KotlinMemberInfo::Function(f))
            if f.jvm_signature.as_ref().is_some_and(|s| s.desc == "(Lshaded/pkg/Klass;Lshaded/pkg/Foo;)V")
    ));
}

/// Replacement relocation on `fun f(xs: Array<in Foo>, y: Foo)` compiles to
/// `([Ljava/lang/Object;Lshaded/pkg/Foo;)V`.
#[test]
fn replacement_relocation_matches_contravariant_array() {
    let mut stub = ClassStub::new(SmolStr::from("shaded.pkg.Host"));
    stub.members.push(method_stub(
        "f",
        "([Ljava/lang/Object;Lshaded/pkg/Foo;)V",
        vec![
            TypeRef::array(TypeRef::simple("java.lang.Object"), 1),
            TypeRef::simple("shaded.pkg.Foo"),
        ],
    ));
    let func = kt_fn("f", "f", "([Ljava/lang/Object;Lorig/pkg/Foo;)V", 2);
    enrich_members(&mut stub, &[func], &[], false, &[]);

    assert_eq!(stub.members.len(), 1);
    assert!(matches!(
        &stub.members[0].kotlin_info,
        Some(KotlinMemberInfo::Function(f))
            if f.jvm_signature.as_ref().is_some_and(|s| s.desc == "([Ljava/lang/Object;Lshaded/pkg/Foo;)V")
    ));
}

/// Replacement relocation on a value-class parameter compiles to the underlying
/// primitive or relocated reference type under its mangled JVM name.
#[test]
fn replacement_relocation_matches_value_class_parameter() {
    let mut stub = ClassStub::new(SmolStr::from("shaded.pkg.Host"));
    stub.members.push(method_stub(
        "f-prim",
        "(ILshaded/pkg/Foo;)V",
        vec![TypeRef::simple("int"), TypeRef::simple("shaded.pkg.Foo")],
    ));
    stub.members.push(method_stub(
        "f-ref",
        "(Lshaded/pkg/Bar;Lshaded/pkg/Foo;)V",
        vec![
            TypeRef::simple("shaded.pkg.Bar"),
            TypeRef::simple("shaded.pkg.Foo"),
        ],
    ));
    let f_prim = kt_fn("f", "f-prim", "(ILorig/pkg/Foo;)V", 2);
    let f_ref = kt_fn("f", "f-ref", "(Lorig/pkg/Bar;Lorig/pkg/Foo;)V", 2);
    enrich_members(&mut stub, &[f_prim, f_ref], &[], false, &[]);

    assert_eq!(stub.members.len(), 2);
    assert!(matches!(
        &stub.members[0].kotlin_info,
        Some(KotlinMemberInfo::Function(f))
            if f.jvm_signature.as_ref().is_some_and(|s| s.desc == "(ILshaded/pkg/Foo;)V")
    ));
    assert!(matches!(
        &stub.members[1].kotlin_info,
        Some(KotlinMemberInfo::Function(f))
            if f.jvm_signature.as_ref().is_some_and(|s| s.desc == "(Lshaded/pkg/Bar;Lshaded/pkg/Foo;)V")
    ));
}

/// Replacement relocation on an inner class member returning the outer class's
/// bounded type parameter `T : Foo` compiles to `()Lshaded/pkg/Foo;`.
#[test]
fn replacement_relocation_matches_inner_class_member_using_outer_type_param() {
    let mut stub = ClassStub::new(SmolStr::from("shaded.pkg.Outer$Inner"));
    stub.is_inner = true;
    stub.members
        .push(method_stub("outerBound", "()Lshaded/pkg/Foo;", Vec::new()));
    let func = kt_fn("outerBound", "outerBound", "()Lorig/pkg/Foo;", 0);
    enrich_members(&mut stub, &[func], &[], false, &[]);

    assert_eq!(stub.members.len(), 1);
    assert!(matches!(
        &stub.members[0].kotlin_info,
        Some(KotlinMemberInfo::Function(f))
            if f.jvm_signature.as_ref().is_some_and(|s| s.desc == "()Lshaded/pkg/Foo;")
    ));
}

/// Replacement relocation on an inner class constructor matches the enclosing
/// instance parameter and declared parameters together and writes back the
/// relocated JVM descriptor.
#[test]
fn replacement_relocation_matches_inner_class_constructor() {
    let mut stub = ClassStub::new(SmolStr::from("shaded.pkg.Outer$Inner"));
    stub.is_inner = true;
    stub.members.push(MemberStub {
        name: SmolStr::from("<init>"),
        kind: MemberKind::Constructor { is_vararg: false },
        visibility: Visibility::Public,
        modality: Modality::Final,
        signature: MemberSignature {
            param_types: vec![
                TypeRef::simple("shaded.pkg.Outer"),
                TypeRef::simple("shaded.pkg.Foo"),
            ],
            ..MemberSignature::default()
        },
        jvm_descriptor: SmolStr::from("(Lshaded/pkg/Outer;Lshaded/pkg/Foo;)V"),
        ..MemberStub::default()
    });
    let mut ctor = kt_ctor("(Lorig/pkg/Outer;Lorig/pkg/Foo;)V", 1);
    ctor.value_parameters[0].name = SmolStr::from("x");
    enrich_constructors(&mut stub, vec![ctor]);

    assert_eq!(stub.members.len(), 1);
    assert!(matches!(
        &stub.members[0].kotlin_info,
        Some(KotlinMemberInfo::Constructor(c))
            if c.jvm_signature.as_ref().is_some_and(|s| s.desc == "(Lshaded/pkg/Outer;Lshaded/pkg/Foo;)V")
    ));
    assert_eq!(
        stub.members[0].signature.param_names.as_ref(),
        &[None, Some(SmolStr::from("x"))]
    );
}

/// Replacement relocation on a `suspend` function with boxed primitives and
/// relocated arrays matches cleanly.
#[test]
fn replacement_relocation_matches_suspend_arrays_and_boxed_primitives() {
    let mut stub = ClassStub::new(SmolStr::from("shaded.pkg.Host"));
    stub.members.push(method_stub(
        "fetch",
        "(Ljava/lang/Integer;[Lshaded/pkg/Foo;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;",
        vec![
            TypeRef::simple("java.lang.Integer"),
            TypeRef::array(TypeRef::simple("shaded.pkg.Foo"), 1),
            TypeRef::simple("kotlin.coroutines.Continuation"),
        ],
    ));
    let mut func = kt_fn(
        "fetch",
        "fetch",
        "(Ljava/lang/Integer;[Lorig/pkg/Foo;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;",
        2,
    );
    func.modifiers = func.modifiers.with(KotlinModifiers::SUSPEND, true);
    enrich_members(&mut stub, &[func], &[], false, &[]);

    assert_eq!(stub.members.len(), 1);
    assert!(matches!(
        &stub.members[0].kotlin_info,
        Some(KotlinMemberInfo::Function(f))
            if f.jvm_signature.as_ref().is_some_and(|s| {
                s.desc == "(Ljava/lang/Integer;[Lshaded/pkg/Foo;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;"
            })
    ));
}

/// A class cannot map the same source package (`orig/pkg`) to two conflicting
/// target packages (`shaded/pkg` and `other/pkg`) across its members.
#[test]
fn inconsistent_relocation_across_class_is_rejected() {
    let mut stub = ClassStub::new(SmolStr::from("shaded.pkg.Host"));
    stub.members.push(method_stub(
        "first",
        "(Lshaded/pkg/Foo;)V",
        vec![TypeRef::simple("shaded.pkg.Foo")],
    ));
    stub.members.push(method_stub(
        "second",
        "(Lother/pkg/Bar;)V",
        vec![TypeRef::simple("other.pkg.Bar")],
    ));
    let f1 = kt_fn("first", "first", "(Lorig/pkg/Foo;)V", 1);
    let f2 = kt_fn("second", "second", "(Lorig/pkg/Bar;)V", 1);
    enrich_members(&mut stub, &[f1, f2], &[], false, &[]);

    assert!(stub.members[0].kotlin_info.is_some());
    assert!(
        stub.members[1].kotlin_info.is_none(),
        "conflicting package relocation must not claim second method"
    );
}

/// In an ordinary non-relocated JAR, a deprecated synthetic overload whose
/// parameter package happens to prepend a prefix onto a visible overload's
/// package must not cause the visible overload to be dropped.
#[test]
fn ordinary_jar_visible_overload_not_dropped_by_hidden_prefix_sibling() {
    let mut stub = ClassStub::new(SmolStr::from("test.Hid"));
    stub.members.push(method_stub(
        "f",
        "(Lorig/pkg/Foo;)V",
        vec![TypeRef::simple("orig.pkg.Foo")],
    ));
    let discarded = vec![DiscardedJvmMethod {
        name: SmolStr::from("f"),
        jvm_descriptor: SmolStr::from("(Llegacy/orig/pkg/Foo;)V"),
        deprecated: true,
        annotations: Vec::new(),
    }];
    let visible = kt_fn("f", "f", "(Lorig/pkg/Foo;)V", 1);
    let hidden = kt_fn("f", "f", "(Llegacy/orig/pkg/Foo;)V", 1);
    enrich_members(&mut stub, &[visible, hidden], &[], false, &discarded);

    assert_eq!(stub.members.len(), 1);
    assert!(matches!(
        &stub.members[0].kotlin_info,
        Some(KotlinMemberInfo::Function(f))
            if f.jvm_signature.as_ref().is_some_and(|s| s.desc == "(Lorig/pkg/Foo;)V")
    ));
}

/// Relocated properties reconcile getter, setter, backing field, and synthetic
/// annotation method, writing the matched bytecode descriptors back into
/// `property.jvm.*`.
#[test]
fn relocated_jvm_descriptor_reconciles_property_accessors_field_and_synthetic_method() {
    let mut stub = ClassStub::new(SmolStr::from("shaded.pkg.Holder"));
    let relocated_ref = TypeRef::simple("shaded.pkg.ErrorListener");
    stub.members.push(MemberStub {
        name: SmolStr::from("listener"),
        kind: MemberKind::Field {
            is_static: false,
            is_volatile: false,
        },
        jvm_descriptor: SmolStr::from("Lshaded/pkg/ErrorListener;"),
        signature: MemberSignature {
            return_type: Some(relocated_ref.clone()),
            ..MemberSignature::default()
        },
        ..MemberStub::default()
    });
    stub.members.push(MemberStub {
        name: SmolStr::from("getListener"),
        kind: MemberKind::Method {
            is_static: false,
            is_default: false,
            is_vararg: false,
        },
        jvm_descriptor: SmolStr::from("()Lshaded/pkg/ErrorListener;"),
        signature: MemberSignature {
            return_type: Some(relocated_ref.clone()),
            ..MemberSignature::default()
        },
        ..MemberStub::default()
    });
    stub.members.push(MemberStub {
        name: SmolStr::from("setListener"),
        kind: MemberKind::Method {
            is_static: false,
            is_default: false,
            is_vararg: false,
        },
        jvm_descriptor: SmolStr::from("(Lshaded/pkg/ErrorListener;)V"),
        signature: MemberSignature {
            param_types: vec![relocated_ref],
            return_type: Some(TypeRef::simple("void")),
            ..MemberSignature::default()
        },
        ..MemberStub::default()
    });

    let discarded = vec![DiscardedJvmMethod {
        name: SmolStr::from("getListener$annotations"),
        jvm_descriptor: SmolStr::from("(Lshaded/pkg/Target;)V"),
        deprecated: false,
        annotations: Vec::new(),
    }];
    let mut prop = kt_prop("listener", true, "()Lorig/pkg/ErrorListener;");
    prop.jvm.setter = Some(JvmMemberSignature {
        name: SmolStr::from("setListener"),
        desc: SmolStr::from("(Lorig/pkg/ErrorListener;)V"),
    });
    prop.jvm.field = Some(JvmMemberSignature {
        name: SmolStr::from("listener"),
        desc: SmolStr::from("Lorig/pkg/ErrorListener;"),
    });
    prop.jvm.synthetic_method = Some(JvmMemberSignature {
        name: SmolStr::from("getListener$annotations"),
        desc: SmolStr::from("(Lorig/pkg/Target;)V"),
    });

    enrich_members(&mut stub, &[], &[prop], false, &discarded);

    assert!(matches!(
        &stub.members[0].kotlin_info,
        Some(KotlinMemberInfo::PropertyPart {
            property,
            role: KotlinPropertyRole::BackingField,
        }) if property == "listener"
    ));
    assert!(matches!(
        &stub.members[1].kotlin_info,
        Some(KotlinMemberInfo::PropertyPart {
            property,
            role: KotlinPropertyRole::Getter,
        }) if property == "listener"
    ));
    assert!(matches!(
        &stub.members[2].kotlin_info,
        Some(KotlinMemberInfo::PropertyPart {
            property,
            role: KotlinPropertyRole::Setter,
        }) if property == "listener"
    ));
    let KotlinMemberInfo::Property(reconciled) = stub.members[3]
        .kotlin_info
        .as_ref()
        .expect("property metadata")
    else {
        panic!("expected Property metadata");
    };
    assert_eq!(
        reconciled.jvm.getter.as_ref().map(|s| s.desc.as_str()),
        Some("()Lshaded/pkg/ErrorListener;")
    );
    assert_eq!(
        reconciled.jvm.setter.as_ref().map(|s| s.desc.as_str()),
        Some("(Lshaded/pkg/ErrorListener;)V")
    );
    assert_eq!(
        reconciled.jvm.field.as_ref().map(|s| s.desc.as_str()),
        Some("Lshaded/pkg/ErrorListener;")
    );
    assert_eq!(
        reconciled
            .jvm
            .synthetic_method
            .as_ref()
            .map(|s| s.desc.as_str()),
        Some("(Lshaded/pkg/Target;)V")
    );
}

/// A deprecated `ACC_SYNTHETIC` overload in a relocated JAR still matches its
/// discarded JVM descriptor and neither steals a visible sibling nor resurrects
/// as a metadata-only member.
#[test]
fn relocated_discarded_hidden_synthetic_does_not_claim_or_resurrect() {
    let mut stub = ClassStub::new(SmolStr::from("com.example.shaded.EventSources"));
    stub.members.push(method_stub(
        "createFactory",
        "(Lcom/example/shaded/Call$Factory;)V",
        vec![TypeRef::simple("com.example.shaded.Call$Factory")],
    ));
    let discarded = vec![DiscardedJvmMethod {
        name: SmolStr::from("createFactory"),
        jvm_descriptor: SmolStr::from("(Lcom/example/shaded/Client;)V"),
        deprecated: true,
        annotations: Vec::new(),
    }];
    let hidden = kt_fn("createFactory", "createFactory", "(Lorig/pkg/Client;)V", 1);
    let visible = kt_fn(
        "createFactory",
        "createFactory",
        "(Lorig/pkg/Call$Factory;)V",
        1,
    );

    enrich_members(&mut stub, &[hidden, visible], &[], false, &discarded);

    assert_eq!(stub.members.len(), 1);
    assert!(matches!(
        &stub.members[0].kotlin_info,
        Some(KotlinMemberInfo::Function(f))
            if f.jvm_signature.as_ref().is_some_and(|s| s.desc == "(Lcom/example/shaded/Call$Factory;)V")
    ));
}

/// Prefix-prepend relocation works identically even when `@kotlin.Metadata`
/// `d2` class names were not relocated.
#[test]
fn relocated_prefix_prepend_without_d2_relocation_reconciles_cleanly() {
    let mut stub = ClassStub::new(SmolStr::from("shaded.orig.pkg.Parser"));
    stub.members.push(method_stub(
        "listener",
        "()Lshaded/orig/pkg/Listener;",
        Vec::new(),
    ));
    let meta_listener = kt_fn("listener", "listener", "()Lorig/pkg/Listener;", 0);

    enrich_members(&mut stub, &[meta_listener], &[], false, &[]);

    assert_eq!(stub.members.len(), 1);
    assert!(matches!(
        &stub.members[0].kotlin_info,
        Some(KotlinMemberInfo::Function(f))
            if f.jvm_signature.as_ref().is_some_and(|s| s.desc == "()Lshaded/orig/pkg/Listener;")
    ));
}

/// Pass 1 claims exact `JvmMethodSignature` matches first so an omitted
/// overload cannot steal a sibling overload's bytecode method.
#[test]
fn two_pass_exact_match_prevents_missing_overload_from_stealing_sibling() {
    let mut stub = ClassStub::new(SmolStr::from("test.Api"));
    stub.members.push(method_stub(
        "accept",
        "(Lother/pkg/Foo;)V",
        vec![TypeRef::simple("other.pkg.Foo")],
    ));
    let missing = kt_fn("accept", "accept", "(Lorig/pkg/Foo;)V", 1);
    let present = kt_fn("accept", "accept", "(Lother/pkg/Foo;)V", 1);

    enrich_members(&mut stub, &[missing, present], &[], false, &[]);

    assert_eq!(stub.members.len(), 2);
    assert!(matches!(
        &stub.members[0].kotlin_info,
        Some(KotlinMemberInfo::Function(f))
            if f.jvm_signature.as_ref().is_some_and(|s| s.desc == "(Lother/pkg/Foo;)V")
    ));
    assert!(matches!(
        &stub.members[1].kotlin_info,
        Some(KotlinMemberInfo::Function(f))
            if f.jvm_signature.as_ref().is_some_and(|s| s.desc == "(Lorig/pkg/Foo;)V")
    ));
}
