// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_diagnostics::DiagnosticKind::*;

use super::{check, count, pair};
use vlie_core::TargetVersions;
use vlie_diagnostics::JavacStage;

#[test]
fn annotation_interface_extends() {
    pair(
        "JAnnotationInterfaceExtends",
        AnnotationInterfaceExtends,
        "@interface A extends B {}",
        "interface A extends B {}",
    );
}

#[test]
fn annotation_default_value_belongs_to_annotation_methods() {
    for rejected in [
        "class A { int n() default 1; }",
        "interface A { int n() default 1; }",
    ] {
        pair(
            "JDefaultValueOutsideAnnotationInterface",
            DefaultValueOutsideAnnotationInterface,
            rejected,
            "@interface A { int n() default 1; }",
        );
    }
    count(
        "interface A { default int n() { return 1; } }",
        "JDefaultValueOutsideAnnotationInterface",
        DefaultValueOutsideAnnotationInterface,
        0,
    );
}

#[test]
fn annotation_on_record_pattern() {
    pair(
        "JAnnotatedRecordPattern",
        AnnotatedRecordPattern,
        "class A { boolean m(Object o) { return o instanceof @Ann R(int x); } }",
        "class A { boolean m(Object o) { return o instanceof R(@Ann int x); } }",
    );
}

#[test]
fn deprecation_requires_an_annotation_on_the_marked_declaration() {
    for annotation in [
        "@Deprecated",
        "@java.lang.Deprecated",
        "@Deprecated(since = \"1\")",
    ] {
        let source = format!("/** @deprecated use B */ {annotation} class A {{}}");
        pair(
            "JavaMissingDeprecatedAnnotation",
            JMissingDeprecatedAnnotation,
            "/** @deprecated use B */ class A {}",
            &source,
        );
    }
    count(
        "/** text mentions @deprecated */ class A {}",
        "JavaMissingDeprecatedAnnotation",
        JMissingDeprecatedAnnotation,
        0,
    );
    count(
        "/** @deprecated use B */ @other.Deprecated class A {}",
        "JavaMissingDeprecatedAnnotation",
        JMissingDeprecatedAnnotation,
        1,
    );
}

#[test]
fn deprecation_reports_each_declarator_of_a_field() {
    count(
        "class A { /** @deprecated */ int x, y; }",
        "JavaMissingDeprecatedAnnotation",
        JMissingDeprecatedAnnotation,
        2,
    );
    count(
        "class A { /** @deprecated */ @Deprecated int x, y; }",
        "JavaMissingDeprecatedAnnotation",
        JMissingDeprecatedAnnotation,
        0,
    );
}

#[test]
fn dangling_doc_comment_when_another_comment_supersedes_it() {
    pair(
        "JDanglingDocComment",
        DanglingDocComment,
        "/** old */\n/** current */\nclass A {}",
        "/** current */\nclass A {}",
    );
    count(
        "class A { void m() { /** ignored */ return; } }",
        "JDanglingDocComment",
        DanglingDocComment,
        0,
    );
}

#[test]
fn doc_comment_syntax_reports_only_attached_comments() {
    pair(
        "JavaDocCommentSyntax",
        DocBadEntity,
        "/** &! */ class A {}",
        "/** &amp; */ class A {}",
    );
    count(
        "class A { void m() { /** &! */ int x; } }",
        "JavaDocCommentSyntax",
        DocBadEntity,
        0,
    );
}

#[test]
fn doc_comment_shared_by_field_declarators_is_reported_once() {
    count(
        "class A { /** &! */ int x, y; }",
        "JavaDocCommentSyntax",
        DocBadEntity,
        1,
    );
}

#[test]
fn method_bodies_are_forbidden_with_abstract_or_native() {
    pair(
        "JavaMethodDeclCheck",
        JAbstractMethodWithBody,
        "abstract class A { abstract void m() {} }",
        "abstract class A { abstract void m(); }",
    );
    pair(
        "JavaMethodDeclCheck",
        JNativeMethodWithBody,
        "class A { native void m() {} }",
        "class A { native void m(); }",
    );
}

#[test]
fn interface_method_body_requires_default_static_or_private() {
    for modifier in ["default", "static", "private"] {
        let valid = format!("interface A {{ {modifier} void m() {{}} }}");
        pair(
            "InterfaceMethodBody",
            JIllegalMethodBody,
            "interface A { void m() {} }",
            &valid,
        );
    }
    count(
        "interface A { abstract void m(); }",
        "InterfaceMethodBody",
        JIllegalMethodBody,
        0,
    );
}

#[test]
fn modifier_list_rejects_repeated_and_incompatible_tokens() {
    let repeated = "public public class A {}";
    let diagnostics = check(
        repeated,
        "ModifierList",
        JDuplicateModifier,
        TargetVersions::default(),
    );
    assert_eq!(diagnostics.len(), 1);
    let range = diagnostics[0].range;
    assert_eq!(
        usize::from(range.start()),
        repeated.rfind("public").unwrap()
    );
    assert_eq!(
        &repeated[usize::from(range.start())..usize::from(range.end())],
        "public"
    );
    count("public class A {}", "ModifierList", JDuplicateModifier, 0);
    for (modifiers, code) in [
        ("abstract native", JAbstractNative),
        ("native abstract", JAbstractNative),
        ("abstract synchronized", JAbstractSynchronized),
        ("synchronized abstract", JAbstractSynchronized),
        ("abstract strictfp", JAbstractStrictfp),
        ("strictfp abstract", JAbstractStrictfp),
        ("private public", JConflictingModifiers),
        ("public private", JConflictingModifiers),
    ] {
        let source = format!("abstract class A {{ {modifiers} void m(); }}");
        count(&source, "ModifierList", code, 1);
        count(
            "abstract class A { public abstract void m(); }",
            "ModifierList",
            code,
            0,
        );
    }
}

#[test]
fn modifier_placement_depends_on_declaration_context() {
    pair(
        "ModifierList",
        JModifierNotAllowed,
        "private class A {}",
        "class B { private class A {} }",
    );
    pair(
        "ModifierList",
        JConflictingModifiers,
        "final interface A {}",
        "final class A {}",
    );
    pair(
        "ModifierList",
        JConflictingModifiers,
        "interface A { private class B {} }",
        "class A { private class B {} }",
    );
    pair(
        "ModifierList",
        JConflictingModifiers,
        "class A { volatile final int n = 1; }",
        "class A { volatile int n; }",
    );
}

#[test]
fn strictfp_warning_is_scoped_to_the_modifier() {
    pair(
        "RedundantStrictfp",
        JRedundantStrictfp,
        "strictfp class A {}",
        "class A { int strictfpValue; }",
    );
}

#[test]
fn illegal_local_and_catch_modifiers() {
    pair(
        "ModifierOnLocalVariable",
        JModifierOnLocalVariable,
        "class A { void m() { try (public R r = open()) {} } }",
        "class A { void m() { try (final R r = open()) {} } }",
    );
    pair(
        "CatchParameterWithIllegalModifier",
        JCatchParameterWithIllegalModifier,
        "class A { void m() { try {} catch (public Exception e) {} } }",
        "class A { void m() { try {} catch (final Exception e) {} } }",
    );
}

#[test]
fn type_declarations_forbid_record_superclass_generic_enum_and_local_sealing() {
    pair(
        "JavaTypeDeclCheck",
        JRecordWithExtendsClause,
        "record R(int x) extends A {}",
        "record R(int x) implements A {}",
    );
    pair(
        "JavaTypeDeclCheck",
        GenericEnum,
        "enum E<T> { A }",
        "enum E { A }",
    );
    pair(
        "JavaTypeDeclCheck",
        SealedLocalClass,
        "class A { void m() { sealed class B {} } }",
        "sealed class B permits C {} final class C extends B {}",
    );
}

#[test]
fn type_members_respect_owner_kind() {
    pair(
        "JavaTypeMemberCheck",
        JInterfaceWithConstructor,
        "interface A { A() {} }",
        "class A { A() {} }",
    );
    pair(
        "JavaTypeMemberCheck",
        JAnnotationTypeWithBody,
        "@interface A { int n() { return 1; } }",
        "@interface A { int n(); }",
    );
    pair(
        "JavaTypeMemberCheck",
        JRecordWithInstanceInitializer,
        "record A(int x) { {} }",
        "record A(int x) { static {} }",
    );
    pair(
        "JavaTypeMemberCheck",
        RecordInstanceField,
        "record A(int x) { int n; }",
        "record A(int x) { static int n; }",
    );
    pair(
        "JavaTypeMemberCheck",
        JExpectedEq,
        "interface A { int n; }",
        "interface A { int n = 1; }",
    );
}

#[test]
fn var_declarations_need_one_initialized_non_array_variable() {
    pair(
        "Var",
        JVarWithArrayNotation,
        "class A { void m() { var[] x = null; } }",
        "class A { void m() { var x = new int[1]; } }",
    );
    pair(
        "Var",
        JVarWithArrayNotation,
        "class A { void m() { var x[] = null; } }",
        "class A { void m() { var x = new int[1]; } }",
    );
    pair(
        "Var",
        JVarWithMultipleDeclarators,
        "class A { void m() { var x = 1, y = 2; } }",
        "class A { void m() { var x = 1; var y = 2; } }",
    );
    pair(
        "Var",
        JVarWithoutInitializer,
        "class A { void m() { var x; } }",
        "class A { void m() { var x = 1; } }",
    );
}

#[test]
fn vararg_parameter_order_and_multiplicity() {
    pair(
        "VarargNotLastParameter",
        JVarargNotLastParameter,
        "class A { void m(int... a, int b) {} }",
        "class A { void m(int a, int... b) {} }",
    );
    count(
        "class A { void m(int... a, int... b, int c) {} }",
        "VarargNotLastParameter",
        JVarargNotLastParameter,
        2,
    );
    pair(
        "MultipleVarargParameters",
        JMultipleVarargParameters,
        "class A { void m(int... a, int... b) {} }",
        "class A { void m(int a, int... b) {} }",
    );
}

#[test]
fn varargs_heap_pollution_depends_on_reifiability() {
    for ty in [
        "T",
        "T[]",
        "List<String>",
        "List<? extends Object>",
        "List<? super String>",
    ] {
        let source = format!("class A<T> {{ void m({ty}... args) {{}} }}");
        count(
            &source,
            "JPossibleHeapPollutionVarargs",
            PossibleHeapPollutionVarargs,
            1,
        );
    }
    for ty in ["String", "int", "int[]", "List<?>", "List"] {
        let source = format!("class A<T> {{ void m({ty}... args) {{}} }}");
        count(
            &source,
            "JPossibleHeapPollutionVarargs",
            PossibleHeapPollutionVarargs,
            0,
        );
    }
    count(
        "class A<T> { @SafeVarargs final void m(T... args) {} }",
        "JPossibleHeapPollutionVarargs",
        PossibleHeapPollutionVarargs,
        0,
    );
}

#[test]
fn safe_varargs_must_be_on_non_overridable_varargs_method() {
    pair(
        "JRedundantSafeVarargs",
        RedundantSafeVarargs,
        "class A { @SafeVarargs final void m(String... args) {} }",
        "class A<T> { @SafeVarargs final void m(T... args) {} }",
    );
    pair(
        "JSafeVarargsOnInvalidMethod",
        SafeVarargsOnNonVarargs,
        "class A { @SafeVarargs final void m(String args) {} }",
        "class A { @SafeVarargs final void m(String... args) {} }",
    );
    for modifier in ["final", "static", "private"] {
        let valid = format!("class A {{ @SafeVarargs {modifier} void m(String... args) {{}} }}");
        pair(
            "JSafeVarargsOnInvalidMethod",
            SafeVarargsOnOverridableMethod,
            "class A { @SafeVarargs void m(String... args) {} }",
            &valid,
        );
    }
    count(
        "class A { @SafeVarargs A(String... args) {} }",
        "JSafeVarargsOnInvalidMethod",
        SafeVarargsOnOverridableMethod,
        0,
    );
    pair(
        "JSafeVarargsOnInvalidMethod",
        SafeVarargsOnRecordComponent,
        "record A(@SafeVarargs String... args) {}",
        "record A(String... args) {}",
    );
}

#[test]
fn annotation_interface_extends_anchors_first_supertype() {
    let source = "@interface Ann extends First, Second {}";
    let diagnostics = super::check(
        source,
        "JAnnotationInterfaceExtends",
        AnnotationInterfaceExtends,
        vlie_core::TargetVersions::default(),
    );
    assert_eq!(diagnostics.len(), 1);
    let range = diagnostics[0].range;
    assert_eq!(
        source[usize::from(range.start())..usize::from(range.end())].trim(),
        "First"
    );
}

#[test]
fn annotation_interface_default_on_nested_method_uses_nearest_owner() {
    pair(
        "JDefaultValueOutsideAnnotationInterface",
        DefaultValueOutsideAnnotationInterface,
        "@interface Ann { class A { int n() default 1; } }",
        "class A { @interface Ann { int n() default 1; } }",
    );
    count(
        "class A { Object o = new Object() { int n() default 1; }; }",
        "JDefaultValueOutsideAnnotationInterface",
        DefaultValueOutsideAnnotationInterface,
        1,
    );
}

#[test]
fn annotations_on_records_report_each_annotation_node() {
    count(
        "class A { boolean m(Object o) { return o instanceof @A @B R(int x); } }",
        "JAnnotatedRecordPattern",
        AnnotatedRecordPattern,
        2,
    );
    count(
        "class A { boolean m(Object o) { return o instanceof R(@A int x); } }",
        "JAnnotatedRecordPattern",
        AnnotatedRecordPattern,
        0,
    );
}

#[test]
fn record_and_interface_members_follow_immediate_owner() {
    count(
        "record A(int x) { class B { int n; {} } }",
        "JavaTypeMemberCheck",
        RecordInstanceField,
        0,
    );
    count(
        "record A(int x) { class B { {} } }",
        "JavaTypeMemberCheck",
        JRecordWithInstanceInitializer,
        0,
    );
    count(
        "interface A { class B { B() {} } }",
        "JavaTypeMemberCheck",
        JInterfaceWithConstructor,
        0,
    );
    count(
        "@interface A { class B { int n() { return 1; } } }",
        "JavaTypeMemberCheck",
        JAnnotationTypeWithBody,
        0,
    );
}

#[test]
fn interface_fields_each_need_an_initializer_and_record_fields_need_a_semicolon() {
    count(
        "interface A { int x, y = 1, z; }",
        "JavaTypeMemberCheck",
        JExpectedEq,
        2,
    );
    count(
        "interface A { int x = 1, y = 2; }",
        "JavaTypeMemberCheck",
        JExpectedEq,
        0,
    );
    count(
        "record A(int x) { int n }",
        "JavaTypeMemberCheck",
        RecordInstanceField,
        0,
    );
    count(
        "record A(int x) { int n; }",
        "JavaTypeMemberCheck",
        RecordInstanceField,
        1,
    );
}

#[test]
fn local_sealing_restriction_distinguishes_members_and_local_types() {
    count(
        "class A { void m() { non-sealed class B {} } }",
        "JavaTypeDeclCheck",
        SealedLocalClass,
        1,
    );
    count(
        "class A { non-sealed class B {} }",
        "JavaTypeDeclCheck",
        SealedLocalClass,
        0,
    );
    count(
        "class A { void m() { final class B {} } }",
        "JavaTypeDeclCheck",
        SealedLocalClass,
        0,
    );
}

#[test]
fn varargs_warning_anchors_the_first_formal_parameter() {
    let source = "class A<T> { void m(A this, int first, T... others) {} }";
    let diagnostics = super::check(
        source,
        "JPossibleHeapPollutionVarargs",
        PossibleHeapPollutionVarargs,
        vlie_core::TargetVersions::default(),
    );
    assert_eq!(diagnostics.len(), 1);
    let range = diagnostics[0].range;
    assert_eq!(
        &source[usize::from(range.start())..usize::from(range.end())],
        "first"
    );
}

#[test]
fn rejected_var_declarator_reports_missing_semicolon_at_last_token() {
    for (declaration, last) in [("var x = 1, y = 2", "2"), ("var x[] = null", "null")] {
        let source = format!("class A {{ void m() {{ {declaration} }} }}");
        let diagnostics = check(
            &source,
            "Var",
            JExpectedSemicolon,
            TargetVersions::default(),
        );
        assert_eq!(diagnostics.len(), 1, "{source}");
        let point = source.rfind(last).unwrap() + last.len();
        assert_eq!(usize::from(diagnostics[0].range.start()), point);
        assert_eq!(usize::from(diagnostics[0].range.end()), point);
        assert_eq!(diagnostics[0].javac_stage(), Some(JavacStage::Syntax));
        count(
            &format!("class A {{ void m() {{ {declaration}; }} }}"),
            "Var",
            JExpectedSemicolon,
            0,
        );
    }
    count(
        "class A { void m() { var x = 1 } }",
        "Var",
        JExpectedSemicolon,
        0,
    );
}

#[test]
fn contextual_modifiers_detect_repetitions_and_conflicts_in_both_orders() {
    for (modifiers, marker) in [
        ("sealed sealed", "sealed"),
        ("non-sealed non-sealed", "non-sealed"),
    ] {
        let source = format!("{modifiers} class A {{}}");
        let diagnostics = super::check(
            &source,
            "ModifierList",
            JDuplicateModifier,
            vlie_core::TargetVersions::default(),
        );
        assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
        let range = diagnostics[0].range;
        assert_eq!(
            &source[usize::from(range.start())..usize::from(range.end())],
            marker,
            "{source}"
        );
        assert_eq!(
            usize::from(range.start()),
            source.rfind(marker).unwrap(),
            "{source}"
        );
    }
    for (modifiers, marker) in [
        ("final sealed", "sealed"),
        ("sealed final", "final"),
        ("final non-sealed", "non-sealed"),
        ("non-sealed final", "final"),
        ("sealed non-sealed", "non-sealed"),
        ("non-sealed sealed", "sealed"),
    ] {
        let source = format!("{modifiers} class A {{}}");
        let diagnostics = super::check(
            &source,
            "ModifierList",
            JConflictingModifiers,
            vlie_core::TargetVersions::default(),
        );
        assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
        let range = diagnostics[0].range;
        assert_eq!(
            &source[usize::from(range.start())..usize::from(range.end())],
            marker,
            "{source}"
        );
    }
    for (modifiers, marker) in [
        ("default static", "static"),
        ("static default", "default"),
        ("default private", "private"),
        ("private default", "default"),
        ("default abstract", "abstract"),
        ("abstract default", "default"),
    ] {
        let source = format!("interface A {{ {modifiers} void m() {{}} }}");
        let diagnostics = super::check(
            &source,
            "ModifierList",
            JConflictingModifiers,
            vlie_core::TargetVersions::default(),
        );
        assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
        let range = diagnostics[0].range;
        assert_eq!(
            &source[usize::from(range.start())..usize::from(range.end())],
            marker,
            "{source}"
        );
    }
    for source in [
        "sealed class A {}",
        "non-sealed class A {}",
        "final class A {}",
        "interface A { default void m() {} }",
        "interface A { static void m() {} }",
    ] {
        super::count(source, "ModifierList", JConflictingModifiers, 0);
        super::count(source, "ModifierList", JDuplicateModifier, 0);
    }
}

#[test]
fn var_arrays_and_annotated_outer_brackets_have_distinct_parser_rules() {
    for source in [
        "class A { void m() { var[] a = new int[0]; } }",
        "class A { void m() { var a[] = new int[0]; } }",
        "class A { Object f = (var a[]) -> a; }",
        "class A { void m() { var [] @TA [] a = new int[0][]; } }",
    ] {
        super::count_at(
            source,
            "Var",
            JVarWithArrayNotation,
            super::at_release(11),
            1,
        );
        super::count_at(
            source,
            "Var",
            JVarWithArrayNotation,
            super::at_release(9),
            0,
        );
    }
    for source in [
        "class A { void m() { var @TA [] a = new int[0]; } }",
        "class A { void m() { var a @TA [] = new int[0]; } }",
        "class A { void m() { var [] a @TA [] = new int[0][]; } }",
        "class A { Object f = (var a) -> a; }",
        "class A { void m() { int[] a = new int[0]; } }",
    ] {
        super::count_at(
            source,
            "Var",
            JVarWithArrayNotation,
            super::at_release(11),
            0,
        );
    }
    let resource = "class A { void m() { try (var a[] = open()) {} } }";
    super::count_at(
        resource,
        "Var",
        JVarWithArrayNotation,
        super::at_release(11),
        1,
    );
    super::count_at(
        resource,
        "Var",
        JExpectedSemicolon,
        super::at_release(11),
        0,
    );
    let nonresource = "class A { void m() { var a[] = open() } }";
    super::count_at(
        nonresource,
        "Var",
        JVarWithArrayNotation,
        super::at_release(11),
        1,
    );
    super::count_at(
        nonresource,
        "Var",
        JExpectedSemicolon,
        super::at_release(11),
        1,
    );
    // Missing declarators must still yield one declaration error.
    let source = "class A { void m() { var a = 1, ; } }";
    super::count_at(
        source,
        "Var",
        JVarWithMultipleDeclarators,
        super::at_release(11),
        1,
    );
    super::count_at(
        source,
        "Var",
        JVarWithoutInitializer,
        super::at_release(11),
        1,
    );
    super::count_at(
        "class A { void m() { var a[] = null, b; } }",
        "Var",
        JVarWithMultipleDeclarators,
        super::at_release(11),
        0,
    );
    super::count_at(
        "class A { void m() { var a[] = null, b; } }",
        "Var",
        JVarWithoutInitializer,
        super::at_release(11),
        1,
    );
}

#[test]
fn native_and_abstract_method_body_diagnostics_use_independent_ownership() {
    super::count(
        "interface A { abstract void m() {} }",
        "JavaMethodDeclCheck",
        JAbstractMethodWithBody,
        0,
    );
    super::count(
        "abstract class A { abstract void m() {} }",
        "JavaMethodDeclCheck",
        JAbstractMethodWithBody,
        1,
    );
    super::count(
        "class A { native void m(); }",
        "JavaMethodDeclCheck",
        JNativeMethodWithBody,
        0,
    );
    super::count(
        "class A { native void m() {} }",
        "JavaMethodDeclCheck",
        JNativeMethodWithBody,
        1,
    );
    super::count(
        "class A { void m() {} }",
        "JavaMethodDeclCheck",
        JNativeMethodWithBody,
        0,
    );
}

#[test]
fn local_modifier_lists_and_lambda_varargs_respect_their_own_context() {
    for modifier in ["public", "private", "static", "volatile", "transient"] {
        let source = format!("class A {{ void m() {{ try (@A {modifier} R r = open()) {{}} }} }}");
        let diagnostics = check(
            &source,
            "ModifierOnLocalVariable",
            JModifierOnLocalVariable,
            TargetVersions::default(),
        );
        assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
        let range = diagnostics[0].range;
        assert_eq!(
            &source[usize::from(range.start())..usize::from(range.end())],
            modifier,
            "{source}"
        );
    }
    count(
        "class A { void m() { final int a; } }",
        "ModifierOnLocalVariable",
        JModifierOnLocalVariable,
        0,
    );
    let lambda = "class A { Object f = (int... a, int... b) -> a; }";
    count(lambda, "VarargNotLastParameter", JVarargNotLastParameter, 0);
    count(
        lambda,
        "MultipleVarargParameters",
        JMultipleVarargParameters,
        0,
    );
    count(
        "class A { void m(int... a, int... b) {} }",
        "MultipleVarargParameters",
        JMultipleVarargParameters,
        1,
    );
}
