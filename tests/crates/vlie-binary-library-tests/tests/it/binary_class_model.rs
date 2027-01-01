// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use vlie_binary_declarations::{
    ArrayParamElement, ClassKind, ClassStub, MemberKind, Nullability, ReadNotes, TypeRef,
    Visibility, is_signature_polymorphic,
};

#[test]
fn type_ref_simple() {
    let t = TypeRef::simple("java.lang.String");
    assert_eq!(t.display_name(), "java.lang.String");
}

#[test]
fn type_ref_array() {
    let t = TypeRef::array(TypeRef::simple("int"), 2);
    assert_eq!(t.display_name(), "int[][]");
}

#[test]
fn class_stub_new() {
    let stub = ClassStub::new(SmolStr::from("java.lang.String"));
    assert_eq!(stub.fqn.as_str(), "java.lang.String");
    assert_eq!(stub.kind, ClassKind::Class);
}

#[test]
fn member_kind_default() {
    let mk = MemberKind::default();
    match mk {
        MemberKind::Method {
            is_static,
            is_default,
            ..
        } => {
            assert!(!is_static);
            assert!(!is_default);
        }
        _ => panic!("expected Method variant"),
    }
}

#[test]
fn visibility_ordering() {
    assert!(Visibility::Public < Visibility::Internal);
    assert!(Visibility::Internal < Visibility::Protected);
    assert!(Visibility::Public < Visibility::Protected);
    assert!(Visibility::Protected < Visibility::Package);
    assert!(Visibility::Package < Visibility::Private);
}

#[test]
fn nullability_default() {
    assert_eq!(Nullability::default(), Nullability::Unknown);
}

/// REQ-9472: a class file's version is judged against the javac that
/// reads it, which reads one major version past its own unless the
/// class file uses preview features.
#[test]
fn a_class_version_is_judged_by_the_compiling_jdk() {
    let notes = |major, minor| ReadNotes {
        major,
        minor,
        ..ReadNotes::default()
    };
    let at = |java_compiler: u8, major: u16, minor: u16| {
        let versions = vlie_core::TargetVersions {
            java_compiler: vlie_core::JavaVersion(java_compiler),
            ..Default::default()
        };
        ClassStub {
            read_notes: notes(major, minor),
            ..ClassStub::new(SmolStr::new("a.B"))
        }
        .rejected_at(&versions)
    };
    assert_eq!(at(25, 69, 0), None);
    assert_eq!(at(25, 70, 0), None);
    assert_eq!(
        at(25, 71, 0).as_deref(),
        Some("class file has wrong version 71.0, should be 69.0")
    );
    assert_eq!(at(27, 71, 0), None);
    assert_eq!(at(27, 72, 0), None);
    assert!(at(27, 72, ReadNotes::PREVIEW_MINOR).is_some());
    assert!(at(27, 73, 0).is_some());
    assert!(at(27, 45, 2).is_some());
    // A stub built without a class file records no version.
    assert_eq!(at(25, 0, 0), None);
}

#[test]
fn signature_polymorphic_predicate_matches_javac_rule() {
    assert!(is_signature_polymorphic(
        "java.lang.invoke",
        "MethodHandle",
        true,
        Some(ArrayParamElement::Binary("java.lang.Object")),
    ));
    assert!(is_signature_polymorphic(
        "java.lang.invoke",
        "VarHandle",
        true,
        Some(ArrayParamElement::Unqualified("Object")),
    ));
    assert!(is_signature_polymorphic(
        "java.lang.invoke",
        "VarHandle",
        true,
        Some(ArrayParamElement::Qualified(&["java", "lang"], "Object")),
    ));
    // Non-native, wrong owner, nested owner, unnamed-package bytecode `Object`,
    // wrong qualifier, wrong element type, or missing sole array parameter.
    assert!(!is_signature_polymorphic(
        "java.lang.invoke",
        "MethodHandle",
        false,
        Some(ArrayParamElement::Binary("java.lang.Object")),
    ));
    assert!(!is_signature_polymorphic(
        "java.lang.invoke",
        "MethodHandle$Inner",
        true,
        Some(ArrayParamElement::Binary("java.lang.Object")),
    ));
    assert!(!is_signature_polymorphic(
        "com.example",
        "MethodHandle",
        true,
        Some(ArrayParamElement::Binary("java.lang.Object")),
    ));
    assert!(!is_signature_polymorphic(
        "java.lang.invoke",
        "MethodHandle",
        true,
        Some(ArrayParamElement::Binary("Object")),
    ));
    assert!(!is_signature_polymorphic(
        "java.lang.invoke",
        "VarHandle",
        true,
        Some(ArrayParamElement::Qualified(&["com", "example"], "Object")),
    ));
    assert!(!is_signature_polymorphic(
        "java.lang.invoke",
        "VarHandle",
        true,
        Some(ArrayParamElement::Unqualified("String")),
    ));
    assert!(!is_signature_polymorphic(
        "java.lang.invoke",
        "MethodHandle",
        true,
        None,
    ));
}
