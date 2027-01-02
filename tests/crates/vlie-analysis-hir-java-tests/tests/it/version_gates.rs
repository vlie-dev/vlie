// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::checks::{OBJECT, STRING, enable, file_check, fixture, slices, versions};
use vlie_diagnostics::DiagnosticKind as K;

#[test]
fn unconditional_pattern_is_gated_at_release_twenty_one() {
    let source = "class C { boolean f(String s) { return s instanceof String a || s instanceof String b; } }";
    let (mut db, file) = fixture(source, &[OBJECT, STRING]);
    for (release, expected) in [(15, 0), (16, 1), (20, 1), (21, 0)] {
        versions(&mut db, release, 27, false);
        let found = file_check(&db, file, "JavaUnconditionalInstanceofPatternCheck");
        assert_eq!(found.len(), expected, "release {release}: {found:?}");
        if let Some(first) = found.first() {
            assert_eq!(first.kind, K::JFeatureBelowMinVersion);
            assert_eq!(
                usize::from(first.range.start()),
                source.find("instanceof").unwrap()
            );
        }
    }
}

#[test]
fn parameterized_instanceof_requires_release_sixteen_but_unbounded_wildcard_does_not() {
    let source = "class Box<T> {} class C { boolean f(Object o) { return o instanceof Box<?>; } boolean g(Box<String> b) { return b instanceof Box<String>; } }";
    let (mut db, file) = fixture(source, &[OBJECT, STRING]);
    versions(&mut db, 15, 27, false);
    let found = file_check(&db, file, "JavaReifiableInstanceofTypeCheck");
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].kind, K::JFeatureBelowMinVersion);
    assert_eq!(
        usize::from(found[0].range.start()),
        source.rfind("instanceof").unwrap()
    );
    versions(&mut db, 16, 27, false);
    assert!(file_check(&db, file, "JavaReifiableInstanceofTypeCheck").is_empty());
}

#[test]
fn selectors_report_first_unavailable_object_or_array_switch() {
    let source = "class C { int a(int n) { return switch(n) { default -> 0; }; } int b(Object o) { return switch(o) { default -> 1; }; } int c(int[] arr) { return switch(arr) { default -> 2; }; } }";
    let (mut db, file) = fixture(source, &[OBJECT]);
    versions(&mut db, 17, 27, false);
    let found = file_check(&db, file, "JavaPatternSwitchSelectorCheck");
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].kind, K::JPatternMatchingSwitchBelowMinVersion);
    assert_eq!(slices(source, &found), ["(o)"]);
    versions(&mut db, 21, 27, false);
    assert!(file_check(&db, file, "JavaPatternSwitchSelectorCheck").is_empty());
}

#[test]
fn primitive_switch_is_an_error_without_preview_and_reports_each_use_with_preview() {
    let source =
        "class C { int f(boolean b) { return switch(b) { case true -> 1; default -> 0; }; } }";
    let (mut db, file) = fixture(source, &[]);
    enable(&mut db, &[K::PreviewFeatureUse]);
    versions(&mut db, 27, 27, false);
    let errors = file_check(&db, file, "JavaPrimitivePatternsGateCheck");
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0].kind, K::JPreviewFeatureDisabled);
    assert_eq!(slices(source, &errors), ["(b)"]);
    assert!(file_check(&db, file, "PreviewFeatureUseCheck").is_empty());
    versions(&mut db, 27, 27, true);
    assert!(file_check(&db, file, "JavaPrimitivePatternsGateCheck").is_empty());
    let warnings = file_check(&db, file, "PreviewFeatureUseCheck");
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    assert_eq!(slices(source, &warnings), ["(b)", " true"]);
    assert!(warnings.iter().all(|d| d.kind == K::PreviewFeatureUse));
}

fn assert_uses(source: &str, stubs: &[&str], expected: &[&str]) {
    let (mut db, file) = fixture(source, stubs);
    versions(&mut db, 27, 27, true);
    enable(&mut db, &[K::PreviewFeatureUse]);
    let found = file_check(&db, file, "PreviewFeatureUseCheck");
    assert_eq!(found.len(), expected.len(), "{source}: {found:?}");
    assert!(found.iter().all(|d| d.kind == K::PreviewFeatureUse));
    assert_eq!(
        slices(source, &found)
            .iter()
            .map(|text| text.trim())
            .collect::<Vec<_>>(),
        expected,
        "{source}"
    );
}

#[test]
fn every_extended_primitive_selector_and_case_constant_reports_a_preview_use() {
    for (primitive, literal) in [
        ("boolean", "true"),
        ("long", "1L"),
        ("float", "2F"),
        ("double", "3D"),
    ] {
        let source = format!(
            "class C {{ int f({primitive} value) {{ return switch(value) {{ case {literal} -> 1; default -> 0; }}; }} }}"
        );
        assert_uses(&source, &[], &["(value)", literal]);
    }
}

#[test]
fn ordinary_selectors_and_incompatible_boxed_case_constants_do_not_report_primitive_preview() {
    let integer = "package java.lang; public class Integer {}";
    for (selector, label) in [
        ("int", "1"),
        ("char", "'a'"),
        ("String", "true"),
        ("Integer", "1L"),
        ("E", "1L"),
    ] {
        let source = format!(
            "enum E {{ A }} class C {{ int f({selector} value) {{ return switch(value) {{ case {label} -> 1; default -> 0; }}; }} }}"
        );
        assert_uses(&source, &[OBJECT, STRING, integer], &[]);
    }
}

#[test]
fn primitive_instanceof_operand_and_target_are_independent_preview_uses() {
    let integer = "package java.lang; public class Integer {}";
    let source = "class C { boolean a(int n) { return n instanceof Integer i; } boolean b(Object n) { return n instanceof int i; } boolean c(int n) { return n instanceof long l; } boolean d(Object n) { return n instanceof String s; } }";
    assert_uses(
        source,
        &[OBJECT, STRING, integer],
        &["n", "int i", "n", "long l"],
    );
}

#[test]
fn primitive_case_type_patterns_are_preview_uses_for_reference_and_primitive_selectors() {
    let source = "class C { int a(Object value) { return switch(value) { case int n -> n; default -> 0; }; } int b(boolean value) { return switch(value) { case boolean flag -> 1; }; } }";
    assert_uses(source, &[OBJECT], &["int n", "(value)", "boolean flag"]);
}

#[test]
fn record_component_patterns_report_only_primitive_conversions_not_exact_or_inferred_types() {
    let record = "package java.lang; public abstract class Record {}";
    let number = "package java.lang; public class Number {}";
    let integer = "package java.lang; public class Integer extends Number {}";
    let longs = "package java.lang; public class Long extends Number {}";
    let stubs = [OBJECT, STRING, record, number, integer, longs];
    let source = "record Box(int n, Object value, Integer boxed) {} class C { boolean a(Object o) { return o instanceof Box(byte b, int i, long l); } boolean b(Object o) { return o instanceof Box(int i, Object value, Integer boxed); } boolean c(Object o) { return o instanceof Box(var i, var value, var boxed); } boolean d(Object o) { return o instanceof Box(boolean b, String value, Number boxed); } boolean e(Object o) { return o instanceof Box(Integer n, Object value, double boxed); } }";
    assert_uses(
        source,
        &stubs,
        &["byte b", "int i", "long l", "Integer n", "double boxed"],
    );
}

#[test]
fn nested_record_components_are_walked_in_both_type_tests_and_switch_labels() {
    let record = "package java.lang; public abstract class Record {}";
    let source = "record Inner(int value) {} record Outer(Inner inner) {} class C { boolean a(Object value) { return value instanceof Outer(Inner(byte b)); } int b(Object value) { return switch(value) { case Outer(Inner(long l)) -> 1; default -> 0; }; } }";
    assert_uses(source, &[OBJECT, record], &["byte b", "long l"]);
}

#[test]
fn local_and_anonymous_class_selectors_require_pattern_switch_but_local_enum_does_not() {
    for selector in [
        "class Local {} Local value = new Local();",
        "var value = new Object() {};",
    ] {
        let source = format!(
            "class C {{ void f() {{ enum E {{ A }} switch (E.A) {{ default: break; }} {selector} switch (value) {{ default: break; }} }} }}"
        );
        let (mut db, file) = fixture(&source, &[OBJECT]);
        versions(&mut db, 17, 27, false);
        let found = file_check(&db, file, "JavaPatternSwitchSelectorCheck");
        assert_eq!(found.len(), 1, "{source}: {found:?}");
        assert_eq!(found[0].kind, K::JPatternMatchingSwitchBelowMinVersion);
        assert_eq!(slices(&source, &found), ["(value)"]);
        versions(&mut db, 21, 27, false);
        assert!(file_check(&db, file, "JavaPatternSwitchSelectorCheck").is_empty());
    }
}

#[test]
fn forced_preview_pattern_switch_warns_at_each_selector_or_rejects_the_first() {
    use vlie_core::{JavaVersion, TargetVersions};
    use vlie_salsa::LanguageVersions;

    let source = "class C { Object value; int first = switch(value) { default -> 0; }; void f(int[] a) { switch(a) { default: break; } } }";
    let (mut db, file) = fixture(source, &[OBJECT]);
    for preview in [false, true] {
        let input = LanguageVersions::new(
            db.db(),
            Default::default(),
            TargetVersions {
                java: JavaVersion(27),
                java_compiler: JavaVersion(27),
                java_preview: preview,
                java_force_preview: true,
                ..TargetVersions::default()
            },
        );
        db.db_mut().set_language_versions(input);
        // Preview errors are unconditional, but warnings have a lint gate.
        let found = file_check(&db, file, "JavaPatternSwitchSelectorCheck");
        if preview {
            assert!(found.is_empty());
            enable(&mut db, &[K::PreviewFeatureUse]);
            let found = file_check(&db, file, "JavaPatternSwitchSelectorCheck");
            assert!(found.iter().all(|d| d.kind == K::PreviewFeatureUse));
            assert_eq!(slices(source, &found), ["(value)", "(a)"]);
        } else {
            assert_eq!(found.len(), 1, "{found:?}");
            assert_eq!(found[0].kind, K::JPreviewFeatureDisabled);
            assert_eq!(slices(source, &found), ["(value)"]);
        }
    }
}

#[test]
fn primitive_preview_is_only_available_under_the_compiling_release_and_lint() {
    let source = "class C { int f(long n) { return switch(n) { case 1L -> 1; default -> 0; }; } }";
    let (mut db, file) = fixture(source, &[]);
    for (release, compiler, preview, kind) in [
        (22, 27, false, K::JPrimitivePatternsUnsupported),
        (23, 27, false, K::JPrimitivePatternsUnsupported),
        (26, 27, true, K::JPrimitivePatternsUnsupported),
        (26, 26, false, K::JPreviewFeatureDisabled),
    ] {
        versions(&mut db, release, compiler, preview);
        let found = file_check(&db, file, "JavaPrimitivePatternsGateCheck");
        assert_eq!(found.len(), 1, "{release}/{compiler}: {found:?}");
        assert_eq!(found[0].kind, kind);
        assert_eq!(slices(source, &found), ["(n)"]);
        assert!(file_check(&db, file, "PreviewFeatureUseCheck").is_empty());
    }
    versions(&mut db, 26, 26, true);
    assert!(file_check(&db, file, "JavaPrimitivePatternsGateCheck").is_empty());
    assert!(file_check(&db, file, "PreviewFeatureUseCheck").is_empty());
    enable(&mut db, &[K::PreviewFeatureUse]);
    assert_eq!(
        slices(source, &file_check(&db, file, "PreviewFeatureUseCheck")),
        ["(n)", " 1L"]
    );
}

#[test]
fn reference_selectors_admit_preview_constants_only_for_compatible_boxed_types() {
    let number = "package java.lang; public class Number {}";
    let longs = "package java.lang; public class Long extends Number {}";
    let boolean = "package java.lang; public class Boolean {}";
    let source = "class C { int a(Number value) { return switch(value) { case 1L -> 1; default -> 0; }; } int b(Number value) { return switch(value) { case true -> 1; default -> 0; }; } int c(Object value) { return switch(value) { case true -> 1; default -> 0; }; } }";
    assert_uses(source, &[OBJECT, number, longs, boolean], &["1L", "true"]);
}

#[test]
fn version_gate_considers_initializers_and_unresolved_selectors_before_methods() {
    let source = "class C { Missing unknown; Object value; int a = switch(unknown) { default -> 0; }; int b = switch(value) { default -> 1; }; int f(Object later) { return switch(later) { default -> 2; }; } }";
    let (mut db, file) = fixture(source, &[OBJECT]);
    versions(&mut db, 17, 27, false);
    let found = file_check(&db, file, "JavaPatternSwitchSelectorCheck");
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(slices(source, &found), ["(value)"]);
}

#[test]
fn type_variable_selectors_unbox_through_bounds_but_string_and_enum_bounds_are_not_switchable() {
    let integer = "package java.lang; public final class Integer {}";
    for (params, count) in [
        ("<T>", 1),
        ("<T extends String>", 1),
        ("<T extends E>", 1),
        ("<T extends Integer>", 0),
        ("<U extends Integer, T extends U>", 0),
        ("<U, T extends U>", 1),
        ("<T extends Missing>", 0),
        ("<T extends T>", 0),
    ] {
        let source = format!(
            "class C {{ enum E {{ A }} {params} void f(T value, T other) {{ switch(value) {{ case 1: break; case other: break; default: break; }} }} }}"
        );
        let (mut db, file) = fixture(&source, &[OBJECT, STRING, integer]);
        versions(&mut db, 17, 27, false);
        let found = file_check(&db, file, "JavaPatternSwitchSelectorCheck");
        assert_eq!(found.len(), count, "{params}: {found:?}");
        if count == 1 {
            assert_eq!(slices(&source, &found), ["(value)"]);
            assert_eq!(found[0].kind, K::JPatternMatchingSwitchBelowMinVersion);
        }
    }
}

#[test]
fn primitive_preview_uses_in_field_initializers_are_reported_with_their_own_source_ranges() {
    let source = "class C { long value; int field = switch(value) { case 0L -> 1; default -> 2; }; boolean check = value instanceof long n; }";
    assert_uses(source, &[], &["(value)", "0L", "value", "long n"]);
}

#[test]
fn primitive_preview_gate_revalidates_when_a_field_changes_to_a_regular_switch_type() {
    let source = "class C { long value; int f() { return switch(value) { default -> 1; }; } }";
    let (mut db, file) = fixture(source, &[]);
    versions(&mut db, 27, 27, false);
    let found = file_check(&db, file, "JavaPrimitivePatternsGateCheck");
    assert_eq!(
        found.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [K::JPreviewFeatureDisabled]
    );
    assert_eq!(slices(source, &found), ["(value)"]);
    db.set_file_text(file, &source.replace("long value", "int value"));
    assert!(file_check(&db, file, "JavaPrimitivePatternsGateCheck").is_empty());
    db.set_file_text(file, source);
    assert_eq!(
        file_check(&db, file, "JavaPrimitivePatternsGateCheck")[0].kind,
        K::JPreviewFeatureDisabled
    );
}

#[test]
fn primitive_preview_uses_in_local_class_methods_follow_the_compiler_release() {
    let source = "class C { void f() { class Local { int run(long value) { return switch(value) { case 1L -> 1; default -> 0; }; } } } }";
    let (mut db, file) = fixture(source, &[OBJECT]);
    enable(&mut db, &[K::PreviewFeatureUse]);
    versions(&mut db, 27, 27, false);
    let found = file_check(&db, file, "JavaPrimitivePatternsGateCheck");
    assert_eq!(
        found.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [K::JPreviewFeatureDisabled]
    );
    assert_eq!(slices(source, &found), ["(value)"]);
    versions(&mut db, 27, 27, true);
    assert!(file_check(&db, file, "JavaPrimitivePatternsGateCheck").is_empty());
    let found = file_check(&db, file, "PreviewFeatureUseCheck");
    assert_eq!(
        found.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [K::PreviewFeatureUse; 2]
    );
    assert_eq!(
        slices(source, &found)
            .iter()
            .map(|part| part.trim())
            .collect::<Vec<_>>(),
        ["(value)", "1L"]
    );
}

#[test]
fn primitive_preview_record_components_read_unnamed_pattern_types() {
    let record = "package java.lang; public abstract class Record {}";
    let number = "package java.lang; public abstract class Number {}";
    let integer = "package java.lang; public final class Integer extends Number {}";
    let long = "package java.lang; public final class Long extends Number {}";
    let boolean = "package java.lang; public final class Boolean {}";
    let source = "record R(int value, Integer boxed, Object obj) {} class C { boolean a(Object o) {return o instanceof R(byte _, long _, int _);} boolean b(Object o) {return o instanceof R(int _, Integer _, Object _);} boolean c(Object o) {return o instanceof R(Integer _, int _, long _);} int d(Object o) {return switch(o) {case R(byte _, int _, boolean _) -> 1; default -> 0;};} }";
    assert_uses(
        source,
        &[OBJECT, record, number, integer, long, boolean],
        &[
            "byte _",
            "long _",
            "int _",
            "Integer _",
            "int _",
            "long _",
            "byte _",
            "int _",
            "boolean _",
        ],
    );
}

#[test]
fn primitive_preview_record_components_use_generic_and_captured_bounds() {
    let record = "package java.lang; public abstract class Record {}";
    let number = "package java.lang; public abstract class Number {}";
    let integer = "package java.lang; public final class Integer extends Number {}";
    let long = "package java.lang; public final class Long extends Number {}";
    let source = "record Box<T extends Number>(T value) {} record Pair<T>(T value) {} class C { <T extends Integer> boolean a(Box<T> b){return b instanceof Box<T>(long n);} <T extends Number> boolean b(Box<T> b){return b instanceof Box<T>(int n);} <T> boolean c(Pair<T> b){return b instanceof Pair<T>(int n);} <T extends Integer> boolean d(Box<T> b){return b instanceof Box<T>(byte n);} boolean e(Box<?> b){return b instanceof Box<?>(int n);} boolean f(Pair<?> b){return b instanceof Pair<?>(long _);} boolean g(Box<? extends Long> b){return b instanceof Box<? extends Long>(double _);} }";
    assert_uses(
        source,
        &[OBJECT, record, number, integer, long],
        &["long n", "int n", "int n", "int n", "long _", "double _"],
    );
}

#[test]
fn primitive_preview_record_component_gate_revalidates_substituted_component_type() {
    let record = "package java.lang; public abstract class Record {}";
    let number = "package java.lang; public abstract class Number {}";
    let integer = "package java.lang; public final class Integer extends Number {}";
    let source = "record R(Integer value) {} class C { boolean f(R value) {return value instanceof R(long _);} }";
    let (mut db, file) = fixture(source, &[OBJECT, record, number, integer]);
    versions(&mut db, 27, 27, false);
    let found = file_check(&db, file, "JavaPrimitivePatternsGateCheck");
    assert_eq!(
        found.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [K::JPreviewFeatureDisabled]
    );
    assert_eq!(slices(source, &found), ["long _"]);
    db.set_file_text(file, &source.replace("Integer value", "long value"));
    assert!(file_check(&db, file, "JavaPrimitivePatternsGateCheck").is_empty());
    db.set_file_text(file, source);
    assert_eq!(
        file_check(&db, file, "JavaPrimitivePatternsGateCheck"),
        found
    );
}

#[test]
fn preview_case_label_conversion_preserves_parameterized_selector_arguments() {
    let comparable = "package java.lang; public interface Comparable<T> {}";
    let long = "package java.lang; public final class Long implements Comparable<Long> {}";
    let source = "class C { int a(Comparable<String> v){return switch(v){case 1L->1; default->0;};} int b(Comparable<Long> v){return switch(v){case 1L->1; default->0;};} int c(Comparable<?> v){return switch(v){case 1L->1; default->0;};} int d(Comparable<? super Long> v){return switch(v){case 1L->1; default->0;};} }";
    assert_uses(source, &[OBJECT, STRING, comparable, long], &["1L"]);
}

#[test]
fn conditional_and_subtype_and_generic_unconditional_instanceof_patterns_respect_java_twenty_one() {
    let conditional = "class C { boolean f(Object o) { return o instanceof String s; } }";
    let (mut db, file) = fixture(conditional, &[OBJECT, STRING]);
    versions(&mut db, 17, 27, false);
    assert!(file_check(&db, file, "JavaUnconditionalInstanceofPatternCheck").is_empty());

    let source = r#"
        class Base {}
        class Sub extends Base {}
        class Box<T> {}
        class C {
            Sub field;
            boolean init = field instanceof Base b;
            boolean generic(Box<String> box) { return box instanceof Box<?> any; }
            boolean array(String[] arr) { return arr instanceof Object[] objs; }
        }
    "#;
    let (mut db, file) = fixture(source, &[OBJECT, STRING]);
    versions(&mut db, 20, 27, false);
    let found = file_check(&db, file, "JavaUnconditionalInstanceofPatternCheck");
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].kind, K::JFeatureBelowMinVersion);
    assert_eq!(
        usize::from(found[0].range.start()),
        source.find("instanceof").unwrap()
    );

    versions(&mut db, 21, 27, false);
    assert!(file_check(&db, file, "JavaUnconditionalInstanceofPatternCheck").is_empty());
}

#[test]
fn reifiable_instanceof_exempts_raw_unbounded_and_unresolved_and_flags_generic_arrays_and_outers() {
    let clean = "class Box<T> {} class C { boolean f(Object o) { return o instanceof String || o instanceof Box<?> || o instanceof Missing<String>; } }";
    let (mut db, file) = fixture(clean, &[OBJECT, STRING]);
    versions(&mut db, 15, 27, false);
    assert!(file_check(&db, file, "JavaReifiableInstanceofTypeCheck").is_empty());

    for (target, expected) in [
        ("Box<String>[]", 1),
        ("Outer<String>.Inner", 1),
        ("Box<? extends String>", 1),
        ("Outer<?>.Inner", 0),
    ] {
        let source = format!(
            "class Box<T> {{}} class Outer<T> {{ class Inner {{}} }} class C {{ boolean f(Object o) {{ return o instanceof {target}; }} }}"
        );
        let (mut db, file) = fixture(&source, &[OBJECT, STRING]);
        versions(&mut db, 15, 27, false);
        assert_eq!(
            file_check(&db, file, "JavaReifiableInstanceofTypeCheck").len(),
            expected,
            "{target}"
        );
    }
}

#[test]
fn pattern_switch_selector_exempts_all_legacy_boxes_strings_and_enums_and_flags_captured_and_intersection_bounds()
 {
    use vlie_test_mocks::{ClassFileSpec, class_file_bytes, install_class_archive};

    let stubs = [
        OBJECT,
        STRING,
        "package java.lang; public final class Byte {}",
        "package java.lang; public final class Short {}",
        "package java.lang; public final class Character {}",
        "package java.lang; public final class Integer {}",
        "package java.lang; public final class Long {}",
        "package java.lang; public interface Runnable {}",
    ];
    let binary_enum = class_file_bytes(&ClassFileSpec {
        internal_name: "p/BinEnum",
        super_internal: "java/lang/Object",
        access_flags: 0x4031,
        ..Default::default()
    });

    for (decl, selector, case_arm, expected) in [
        ("", "Byte v", "case 1: break;", 0),
        ("", "Short v", "case 1: break;", 0),
        ("", "Character v", "case 'a': break;", 0),
        ("", "Integer v", "case 1: break;", 0),
        ("", "String v", "case \"ok\": break;", 0),
        ("", "p.BinEnum v", "", 0),
        ("", "Long v", "case 1L: break;", 1),
        (
            "class Holder<T> { T get() { return null; } }",
            "Holder<? extends Integer> h",
            "case 1: break; case \"bad\": break;",
            0,
        ),
        (
            "class Holder<T> { T get() { return null; } }",
            "Holder<? extends String> h",
            "case \"bad\": break;",
            1,
        ),
        (
            "class Holder<T> { T get() { return null; } }",
            "Holder<? extends p.BinEnum> h",
            "",
            1,
        ),
        (
            "class Holder<T> { T get() { return null; } }",
            "Holder<? extends Long> h",
            "case 1L: break;",
            1,
        ),
        (
            "class Holder<T> { T get() { return null; } }",
            "Holder<? extends String[]> h",
            "",
            1,
        ),
        (
            "class Holder<T> { T get() { return null; } }",
            "Holder<? extends int[]> h",
            "",
            1,
        ),
        (
            "class Holder<T> { T get() { return null; } }",
            "Holder<? extends Missing[]> h",
            "",
            0,
        ),
        (
            "interface Self<S extends Self<S>> { S get(); }",
            "Self<?> h",
            "",
            1,
        ),
        (
            "interface Foo<A extends Foo<A, B>, B extends Bar<A, B>> { A get(); } interface Bar<A extends Foo<A, B>, B extends Bar<A, B>> { B get(); }",
            "Foo<?, ?> h",
            "",
            1,
        ),
        ("<T extends Integer & Runnable>", "T v", "case 1: break;", 0),
        ("<T extends Long & Runnable>", "T v", "case 1L: break;", 1),
    ] {
        let expr = if selector.ends_with("h") {
            "h.get()"
        } else {
            "v"
        };
        let method_prefix = if decl.starts_with('<') { decl } else { "" };
        let top_decl = if decl.starts_with('<') { "" } else { decl };
        let source = format!(
            "class C {{ {top_decl} {method_prefix} void f({selector}) {{ switch ({expr}) {{ {case_arm} default: break; }} }} }}"
        );
        let (mut db, file) = fixture(&source, &stubs);
        install_class_archive(&mut db, "bin-enum", &[("p/BinEnum.class", &binary_enum)]);
        versions(&mut db, 17, 27, false);
        assert_eq!(
            file_check(&db, file, "JavaPatternSwitchSelectorCheck").len(),
            expected,
            "{decl} / {selector}"
        );
    }
}

#[test]
fn primitive_patterns_gate_skips_files_without_switches_or_type_tests_and_ordinary_switches() {
    let no_switch = "class C { int f(int x) { return x + 1; } }";
    let (mut db, file) = fixture(no_switch, &[]);
    versions(&mut db, 26, 26, false);
    assert!(file_check(&db, file, "JavaPrimitivePatternsGateCheck").is_empty());

    let ordinary_switch = "class C { int f(int x, Object o) { if (o instanceof String s) { return s.hashCode(); } return switch (x) { case 1 -> 2; default -> 0; }; } }";
    let (mut db, file) = fixture(ordinary_switch, &[OBJECT, STRING]);
    versions(&mut db, 26, 26, false);
    assert!(file_check(&db, file, "JavaPrimitivePatternsGateCheck").is_empty());
}
