// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_diagnostics::DiagnosticKind;

use super::{check_kotlin, check_kotlin_with_version};

#[test]
fn data_class_recovery_reports_no_parameter_that_is_not_there() {
    // A stray control character leaves a place where no parameter starts.
    let diags = check_kotlin(
        "data class Point(val x: I\u{1d}nt, val y: Int)",
        "KDataClassInvalidParameter",
    );
    assert_eq!(diags.len(), 1);
    assert!(!diags[0].range.is_empty());
}

#[test]
fn multiple_companion_objects_detected() {
    let diags = check_kotlin(
        "class Foo { companion object A {}; companion object B {} }",
        "KMultipleCompanionObjects",
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KMultipleCompanionObjects);
}

#[test]
fn single_companion_object_ok() {
    let diags = check_kotlin(
        "class Foo { companion object {} }",
        "KMultipleCompanionObjects",
    );
    assert!(diags.is_empty());
}

#[test]
fn companion_at_file_level_invalid() {
    let diags = check_kotlin(
        "companion object Foo {}",
        DiagnosticKind::KCompanionObjectInInvalidContext,
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(
        diags[0].kind,
        DiagnosticKind::KCompanionObjectInInvalidContext
    );
}

#[test]
fn companion_in_class_ok() {
    let diags = check_kotlin(
        "class C { companion object {} }",
        DiagnosticKind::KCompanionObjectInInvalidContext,
    );
    assert!(diags.is_empty());
}

// #334: companion objects in interfaces are legal at every version, so
// no version gates this.
#[test]
fn companion_in_interface_valid_at_floor_version() {
    let diags = check_kotlin_with_version(
        "interface I { companion object {} }",
        "KotlinObjectDeclCheck",
        vlie_core::TargetVersions {
            kotlin: vlie_core::KotlinVersion::MIN,
            ..Default::default()
        },
    );
    assert!(diags.is_empty());
}

#[test]
fn companion_in_class_ok_with_production_check() {
    let diags = check_kotlin("class C { companion object {} }", "KotlinObjectDeclCheck");
    assert!(diags.is_empty());
}

#[test]
fn companion_at_file_level_invalid_with_production_check() {
    let diags = check_kotlin("companion object Foo {}", "KotlinObjectDeclCheck");
    assert_eq!(diags.len(), 1);
    assert_eq!(
        diags[0].kind,
        DiagnosticKind::KCompanionObjectInInvalidContext
    );
}

#[test]
fn init_in_interface_invalid() {
    let diags = check_kotlin(
        "interface I { init {} }",
        DiagnosticKind::KInitBlockInInvalidContext,
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KInitBlockInInvalidContext);
}

#[test]
fn init_in_class_ok() {
    let diags = check_kotlin(
        "class C { init {} }",
        DiagnosticKind::KInitBlockInInvalidContext,
    );
    assert!(diags.is_empty());
}

#[test]
fn init_in_anonymous_object_ok() {
    // Regression: K24001 false positive — init blocks are valid in anonymous object expressions
    let diags = check_kotlin(
        "fun f() { val x = object { init { println(\"created\") } } }",
        "KotlinInitBlockContextCheck",
    );
    assert!(diags.is_empty());
}

#[test]
fn abstract_on_enum_detected() {
    let diags = check_kotlin(
        "abstract enum class E { A }",
        DiagnosticKind::KAbstractOrOpenModifierOnEnum,
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KAbstractOrOpenModifierOnEnum);
}

#[test]
fn enum_without_abstract_ok() {
    let diags = check_kotlin(
        "enum class E { A }",
        DiagnosticKind::KAbstractOrOpenModifierOnEnum,
    );
    assert!(diags.is_empty());
}

#[test]
fn data_class_without_primary_constructor_detected() {
    let diags = check_kotlin(
        "data class Foo {}",
        DiagnosticKind::KDataClassWithoutPrimaryConstructor,
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(
        diags[0].kind,
        DiagnosticKind::KDataClassWithoutPrimaryConstructor
    );
}

#[test]
fn data_class_with_primary_constructor_ok() {
    let diags = check_kotlin(
        "data class Foo(val x: Int)",
        DiagnosticKind::KDataClassWithoutPrimaryConstructor,
    );
    assert!(diags.is_empty());
}

#[test]
fn constructor_in_object_detected() {
    let diags = check_kotlin(
        "object O { constructor() }",
        "KConstructorInObjectOrInterface",
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(
        diags[0].kind,
        DiagnosticKind::KConstructorInObjectOrInterface
    );
}

#[test]
fn constructor_in_interface_detected() {
    let diags = check_kotlin(
        "interface I { constructor() }",
        "KConstructorInObjectOrInterface",
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(
        diags[0].kind,
        DiagnosticKind::KConstructorInObjectOrInterface
    );
}

#[test]
fn secondary_constructor_in_class_ok() {
    let diags = check_kotlin(
        "class C { constructor(n: Int) }",
        "KConstructorInObjectOrInterface",
    );
    assert!(diags.is_empty());
}

#[test]
fn primary_constructor_in_interface_detected() {
    let diags = check_kotlin("interface I(val x: Int)", "KConstructorInObjectOrInterface");
    assert_eq!(diags.len(), 1);
    assert_eq!(
        diags[0].kind,
        DiagnosticKind::KConstructorInObjectOrInterface
    );
}

#[test]
fn primary_constructor_in_object_detected() {
    let diags = check_kotlin("object O(x: Int)", "KConstructorInObjectOrInterface");
    assert_eq!(diags.len(), 1);
    assert_eq!(
        diags[0].kind,
        DiagnosticKind::KConstructorInObjectOrInterface
    );
}

#[test]
fn class_primary_constructor_ok() {
    let diags = check_kotlin("class C(val x: Int)", "KConstructorInObjectOrInterface");
    assert!(diags.is_empty());
}

#[test]
fn interface_without_constructor_ok() {
    let diags = check_kotlin("interface I { fun f() }", "KConstructorInObjectOrInterface");
    assert!(diags.is_empty());
}

#[test]
fn data_class_vararg_parameter_detected() {
    let diags = check_kotlin(
        "data class Box(vararg val xs: Int)",
        "KDataClassInvalidParameter",
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KDataClassInvalidParameter);
}

#[test]
fn data_class_non_property_parameter_detected() {
    let diags = check_kotlin(
        "data class Pair(x: Int, y: Int)",
        "KDataClassInvalidParameter",
    );
    assert_eq!(diags.len(), 2);
    assert!(
        diags
            .iter()
            .all(|d| d.kind == DiagnosticKind::KDataClassInvalidParameter)
    );
}

#[test]
fn data_class_all_properties_ok() {
    let diags = check_kotlin(
        "data class Point(val x: Int, var y: Int)",
        "KDataClassInvalidParameter",
    );
    assert!(diags.is_empty());
}

#[test]
fn fun_interface_two_abstract_methods_detected() {
    let diags = check_kotlin(
        "fun interface F { fun a(); fun b() }",
        "KFunInterfaceInvalidMembers",
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KFunInterfaceInvalidMembers);
}

#[test]
fn fun_interface_zero_abstract_methods_detected() {
    let diags = check_kotlin(
        "fun interface F { fun a() { } }",
        "KFunInterfaceInvalidMembers",
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KFunInterfaceInvalidMembers);
}

#[test]
fn fun_interface_single_abstract_method_ok() {
    let diags = check_kotlin(
        "fun interface Parser { fun parse(s: String): Int }",
        "KFunInterfaceInvalidMembers",
    );
    assert!(diags.is_empty());
}

#[test]
fn fun_interface_inheriting_sam_from_supertype_ok() {
    let diags = check_kotlin(
        "fun interface Base { fun run() }\nfun interface Sub : Base\nfun interface Fn : () -> Int",
        "KFunInterfaceInvalidMembers",
    );
    assert!(diags.is_empty(), "{diags:?}");
}

#[test]
fn data_class_overloaded_copy_and_component_ok_while_conflicting_flagged() {
    let clean = check_kotlin(
        "data class E(val i: Int, val s: String) { fun copy() = E(i, s); fun component1(x: Int) = i + x }",
        "KDataClassOwnMemberConflict",
    );
    assert!(clean.is_empty(), "{clean:?}");

    let conflicting = check_kotlin(
        "data class E(val i: Int, val s: String) { fun copy(a: Int, b: String) = E(a, b); fun component1() = i }",
        "KDataClassOwnMemberConflict",
    );
    assert_eq!(conflicting.len(), 2, "{conflicting:?}");
}

#[test]
fn value_class_init_block_ok_and_backing_field_flagged() {
    let clean = check_kotlin(
        "@JvmInline value class V(val x: Int) { init { println(x) } }",
        "KValueClassInvalidMember",
    );
    assert!(clean.is_empty(), "{clean:?}");

    let bad = check_kotlin(
        "@JvmInline value class V(val x: Int) { val y = 1 }",
        "KValueClassInvalidMember",
    );
    assert_eq!(bad.len(), 1, "{bad:?}");
}

#[test]
fn enum_entry_matching_secondary_constructor_ok() {
    let clean = check_kotlin(
        "enum class Color(val rgb: Int) { BLACK(), RED(1); constructor() : this(0) }",
        "KEnumEntryConstructorArityMismatch",
    );
    assert!(clean.is_empty(), "{clean:?}");

    let bad = check_kotlin(
        "enum class Color(val rgb: Int) { BAD(1, 2); constructor() : this(0) }",
        "KEnumEntryConstructorArityMismatch",
    );
    assert_eq!(bad.len(), 1, "{bad:?}");
}

#[test]
fn plain_interface_two_methods_ok() {
    // A non-`fun` interface may declare any number of abstract methods.
    let diags = check_kotlin(
        "interface I { fun a(); fun b() }",
        "KFunInterfaceInvalidMembers",
    );
    assert!(diags.is_empty());
}

#[test]
fn enum_with_type_parameters_detected() {
    let diags = check_kotlin("enum class E<T> { A }", "KTypeParametersInEnum");
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KTypeParametersInEnum);
}

#[test]
fn enum_without_type_parameters_ok() {
    let diags = check_kotlin("enum class E { A }", "KTypeParametersInEnum");
    assert!(diags.is_empty());
}

#[test]
fn generic_non_enum_class_ok() {
    // A regular generic class is fine — only enums are restricted.
    let diags = check_kotlin("class Box<T>(val x: T)", "KTypeParametersInEnum");
    assert!(diags.is_empty());
}

#[test]
fn object_with_type_parameters_detected() {
    let diags = check_kotlin("object Registry<K, V>", "KTypeParametersInObject");
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KTypeParametersInObject);
}

#[test]
fn companion_object_with_type_parameters_detected() {
    let diags = check_kotlin(
        "class C { companion object Factory<T> }",
        "KTypeParametersInObject",
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KTypeParametersInObject);
}

#[test]
fn object_without_type_parameters_ok() {
    let diags = check_kotlin("object O { val x = 1 }", "KTypeParametersInObject");
    assert!(diags.is_empty());
}

#[test]
fn generic_class_not_flagged_as_object() {
    let diags = check_kotlin("class Box<T>(val x: T)", "KTypeParametersInObject");
    assert!(diags.is_empty());
}

#[test]
fn annotation_class_with_member_detected() {
    let diags = check_kotlin(
        "annotation class Tag { fun helper() {} }",
        "KAnnotationClassMember",
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KAnnotationClassMember);
}

#[test]
fn local_annotation_class_in_function_detected() {
    let diags = check_kotlin(
        "fun f() { annotation class Local }",
        "KLocalAnnotationClass",
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KLocalAnnotationClass);
}

#[test]
fn local_annotation_class_in_lambda_detected() {
    let diags = check_kotlin(
        "val x = run { annotation class Local }",
        "KLocalAnnotationClass",
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KLocalAnnotationClass);
}

#[test]
fn top_level_annotation_class_ok() {
    let diags = check_kotlin("annotation class Tag", "KLocalAnnotationClass");
    assert!(diags.is_empty());
}

#[test]
fn nested_annotation_class_member_ok() {
    // A nested annotation class in a class body is legal — no block ancestor.
    let diags = check_kotlin(
        "class Outer { annotation class Inner }",
        "KLocalAnnotationClass",
    );
    assert!(diags.is_empty());
}

#[test]
fn local_value_class_in_function_detected() {
    let diags = check_kotlin(
        "fun f() { @JvmInline value class Local(val v: Int) }",
        "KLocalValueClass",
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KLocalValueClass);
}

#[test]
fn top_level_value_class_ok() {
    let diags = check_kotlin(
        "@JvmInline value class Wrapper(val v: Int)",
        "KLocalValueClass",
    );
    assert!(diags.is_empty());
}

#[test]
fn nested_value_class_member_ok() {
    // A nested value class in a class body is legal — no block ancestor.
    let diags = check_kotlin(
        "class Outer { @JvmInline value class Inner(val v: Int) }",
        "KLocalValueClass",
    );
    assert!(diags.is_empty());
}

#[test]
fn annotation_class_with_property_member_detected() {
    let diags = check_kotlin(
        "annotation class Tag { val extra: Int }",
        "KAnnotationClassMember",
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KAnnotationClassMember);
}

#[test]
fn annotation_class_with_only_constructor_params_ok() {
    let diags = check_kotlin(
        "annotation class Tag(val name: String)",
        "KAnnotationClassMember",
    );
    assert!(diags.is_empty());
}

#[test]
fn regular_class_with_members_ok() {
    // Only annotation classes are restricted.
    let diags = check_kotlin("class C { fun helper() {} }", "KAnnotationClassMember");
    assert!(diags.is_empty());
}

#[test]
fn annotation_class_with_supertype_detected() {
    let diags = check_kotlin(
        "interface Marker\nannotation class Tag : Marker",
        "KAnnotationClassSupertype",
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KAnnotationClassSupertype);
}

#[test]
fn annotation_class_without_supertype_ok() {
    let diags = check_kotlin(
        "annotation class Tag(val name: String)",
        "KAnnotationClassSupertype",
    );
    assert!(diags.is_empty());
}

#[test]
fn regular_class_with_supertype_ok() {
    // Only annotation classes are restricted.
    let diags = check_kotlin(
        "interface Marker\nclass C : Marker",
        "KAnnotationClassSupertype",
    );
    assert!(diags.is_empty());
}

#[test]
fn value_class_two_params_detected() {
    let diags = check_kotlin(
        "@JvmInline value class Wrapper(val a: Int, val b: Int)",
        "KValueClassInvalidParameters",
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KValueClassInvalidParameters);
}

#[test]
fn value_class_var_param_detected() {
    let diags = check_kotlin("value class Id(var v: Int)", "KValueClassInvalidParameters");
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KValueClassInvalidParameters);
}

#[test]
fn inline_class_non_property_param_detected() {
    let diags = check_kotlin("inline class A3(x: Int)", "KValueClassInvalidParameters");
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].kind, DiagnosticKind::KValueClassInvalidParameters);
}

#[test]
fn inline_class_var_param_detected() {
    let diags = check_kotlin(
        "inline class A4(var x: Int)",
        "KValueClassInvalidParameters",
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].kind, DiagnosticKind::KValueClassInvalidParameters);
}

#[test]
fn value_and_inline_class_vararg_val_param_detected() {
    let inline_diags = check_kotlin(
        "inline class A7(vararg val x: Int)",
        "KValueClassInvalidParameters",
    );
    assert_eq!(inline_diags.len(), 1, "{inline_diags:?}");
    assert_eq!(
        inline_diags[0].kind,
        DiagnosticKind::KValueClassInvalidParameters
    );

    let value_diags = check_kotlin(
        "@JvmInline value class V7(vararg val x: Int)",
        "KValueClassInvalidParameters",
    );
    assert_eq!(value_diags.len(), 1, "{value_diags:?}");
    assert_eq!(
        value_diags[0].kind,
        DiagnosticKind::KValueClassInvalidParameters
    );
}

#[test]
fn value_and_inline_class_open_val_param_detected() {
    let inline_diags = check_kotlin(
        "inline class A8(open val x: Int)",
        "KValueClassInvalidParameters",
    );
    assert_eq!(inline_diags.len(), 1, "{inline_diags:?}");
    assert_eq!(
        inline_diags[0].kind,
        DiagnosticKind::KValueClassInvalidParameters
    );

    let value_diags = check_kotlin(
        "@JvmInline value class V8(open val x: Int)",
        "KValueClassInvalidParameters",
    );
    assert_eq!(value_diags.len(), 1, "{value_diags:?}");
    assert_eq!(
        value_diags[0].kind,
        DiagnosticKind::KValueClassInvalidParameters
    );
}

#[test]
fn value_class_single_val_param_ok() {
    let diags = check_kotlin("value class Id(val v: Int)", "KValueClassInvalidParameters");
    assert!(diags.is_empty());
}

#[test]
fn inline_class_wrong_param_count_detected() {
    for src in [
        "inline class A2()",
        "inline class A5(val x: Int, val y: Int)",
        "inline class A6(x: Int, val y: Int)",
    ] {
        let diags = check_kotlin(src, "KValueClassInvalidParameters");
        assert_eq!(diags.len(), 1, "{src}: {diags:?}");
        assert_eq!(diags[0].kind, DiagnosticKind::KValueClassInvalidParameters);
    }
}

#[test]
fn inline_class_valid_single_val_and_final_val_ok() {
    for src in [
        "inline class A0(val x: Int)",
        "inline class A9(final val x: Int)",
        "interface I { val x: Int }\n@JvmInline value class V(override val x: Int) : I",
    ] {
        let diags = check_kotlin(src, "KValueClassInvalidParameters");
        assert!(diags.is_empty(), "{src}: {diags:?}");
    }
}

#[test]
fn inline_class_inner_and_local_detected() {
    let inner_diags = check_kotlin(
        "class B1 { companion object { inner inline class C11(val x: Int) } inner inline class C21(val x: Int) }\nobject B2 { inner inline class C31(val x: Int) }",
        "KInnerValueClass",
    );
    assert_eq!(inner_diags.len(), 3, "{inner_diags:?}");
    assert!(
        inner_diags
            .iter()
            .all(|d| d.kind == DiagnosticKind::KInnerValueClass)
    );

    let local_diags = check_kotlin(
        "fun foo() { inline class C4(val x: Int) }",
        "KLocalValueClass",
    );
    assert_eq!(local_diags.len(), 1, "{local_diags:?}");
    assert_eq!(local_diags[0].kind, DiagnosticKind::KLocalValueClass);

    let nested_clean = check_kotlin(
        "class B1 { companion object { inline class C1(val x: Int) } inline class C2(val x: Int) }\nobject B2 { inline class C3(val x: Int) }",
        "KInnerValueClass",
    );
    assert!(nested_clean.is_empty(), "{nested_clean:?}");
}

#[test]
fn inline_class_open_modifier_sibling_detected() {
    let diags = check_kotlin("open inline class D1(val x: Int)", "KValueClassNotFinal");
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].kind, DiagnosticKind::KValueClassNotFinal);
}

#[test]
fn inline_enum_and_annotation_class_not_flagged_as_value_class() {
    for src in ["inline enum class EN { A }", "inline annotation class AN"] {
        let diags = check_kotlin(src, "KValueClassInvalidParameters");
        assert!(diags.is_empty(), "{src}: {diags:?}");
    }
}

#[test]
fn regular_class_two_params_ok() {
    // Only value classes are restricted.
    let diags = check_kotlin(
        "class Pair(val a: Int, val b: Int)",
        "KValueClassInvalidParameters",
    );
    assert!(diags.is_empty());
}

#[test]
fn enum_public_constructor_detected() {
    let diags = check_kotlin(
        "enum class E public constructor(val n: Int) { A(1) }",
        "KNonPrivateConstructorInEnum",
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KNonPrivateConstructorInEnum);
}

#[test]
fn enum_private_constructor_ok() {
    let diags = check_kotlin(
        "enum class E private constructor(val n: Int) { A(1) }",
        "KNonPrivateConstructorInEnum",
    );
    assert!(diags.is_empty());
}

#[test]
fn enum_implicit_constructor_ok() {
    let diags = check_kotlin(
        "enum class E(val n: Int) { A(1) }",
        "KNonPrivateConstructorInEnum",
    );
    assert!(diags.is_empty());
}

#[test]
fn non_enum_public_constructor_ok() {
    // A visibility modifier on a normal class constructor is fine.
    let diags = check_kotlin(
        "class C public constructor(val n: Int)",
        "KNonPrivateConstructorInEnum",
    );
    assert!(diags.is_empty());
}

#[test]
fn sealed_public_constructor_detected() {
    let diags = check_kotlin(
        "sealed class S public constructor(val n: Int)",
        "KNonPrivateOrProtectedConstructorInSealed",
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(
        diags[0].kind,
        DiagnosticKind::KNonPrivateOrProtectedConstructorInSealed
    );
}

#[test]
fn sealed_protected_constructor_ok() {
    // Unlike an enum, a sealed class permits a protected constructor.
    let diags = check_kotlin(
        "sealed class S protected constructor(val n: Int)",
        "KNonPrivateOrProtectedConstructorInSealed",
    );
    assert!(diags.is_empty());
}

#[test]
fn sealed_private_constructor_ok() {
    let diags = check_kotlin(
        "sealed class S private constructor(val n: Int)",
        "KNonPrivateOrProtectedConstructorInSealed",
    );
    assert!(diags.is_empty());
}

#[test]
fn non_sealed_public_constructor_ok() {
    let diags = check_kotlin(
        "class C public constructor(val n: Int)",
        "KNonPrivateOrProtectedConstructorInSealed",
    );
    assert!(diags.is_empty());
}

#[test]
fn enum_super_delegation_detected() {
    let diags = check_kotlin(
        "enum class E(val n: Int) { A(1); constructor() : super() }",
        "KDelegationSuperCallInEnumConstructor",
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(
        diags[0].kind,
        DiagnosticKind::KDelegationSuperCallInEnumConstructor
    );
}

#[test]
fn enum_this_delegation_ok() {
    let diags = check_kotlin(
        "enum class E(val n: Int) { A(1); constructor() : this(0) }",
        "KDelegationSuperCallInEnumConstructor",
    );
    assert!(diags.is_empty());
}

#[test]
fn non_enum_super_delegation_ok() {
    let diags = check_kotlin(
        "open class B(val n: Int)\nclass D : B { constructor() : super(1) }",
        "KDelegationSuperCallInEnumConstructor",
    );
    assert!(diags.is_empty());
}

#[test]
fn data_class_leading_zero_component_does_not_conflict() {
    let diags = check_kotlin(
        "data class D(val x: Int) { fun component01(): Int = x; fun component0(): Int = x }",
        "KDataClassOwnMemberConflict",
    );
    assert!(
        diags.is_empty(),
        "leading-zero component01 / component0 must not be treated as component1: {diags:?}"
    );
}

#[test]
fn enum_without_primary_constructor_checks_secondary_and_implicit_arities() {
    let diags = check_kotlin(
        "enum class E { OK(1), BAD(1, 2), ALSO_BAD; constructor(x: Int) }",
        "KEnumEntryConstructorArityMismatch",
    );
    assert_eq!(
        diags.len(),
        2,
        "expected BAD and ALSO_BAD to be flagged: {diags:?}"
    );
    assert!(
        diags
            .iter()
            .all(|d| d.kind == DiagnosticKind::KEnumEntryConstructorArityMismatch)
    );

    let implicit = check_kotlin(
        "enum class Simple { OK, BAD(1) }",
        "KEnumEntryConstructorArityMismatch",
    );
    assert_eq!(
        implicit.len(),
        1,
        "expected BAD(1) on implicit 0-arg enum to be flagged: {implicit:?}"
    );
}
