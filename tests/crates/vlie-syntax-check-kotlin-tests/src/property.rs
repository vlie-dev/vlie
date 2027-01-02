// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::check_kotlin;

use vlie_diagnostics::DiagnosticKind;

#[test]
fn val_with_setter_detected() {
    let diags = check_kotlin(
        "class C { val x: Int = 1\n  set(v) {} }",
        DiagnosticKind::KValWithSetter,
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KValWithSetter);
}

#[test]
fn var_with_setter_ok() {
    let diags = check_kotlin(
        "class C { var x: Int = 1\n  set(v) {} }",
        DiagnosticKind::KValWithSetter,
    );
    assert!(diags.is_empty());
}

#[test]
fn const_without_initializer_detected() {
    let diags = check_kotlin("const val x: Int", DiagnosticKind::KConstWithoutInitializer);
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KConstWithoutInitializer);
}

#[test]
fn const_with_initializer_ok() {
    let diags = check_kotlin("const val x = 1", DiagnosticKind::KConstWithoutInitializer);
    assert!(diags.is_empty());
}

#[test]
fn const_in_function_wrong_scope() {
    let diags = check_kotlin(
        "fun f() { const val x = 1 }",
        DiagnosticKind::KConstInWrongScope,
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KConstInWrongScope);
}

#[test]
fn const_at_top_level_ok() {
    let diags = check_kotlin("const val x = 1", DiagnosticKind::KConstInWrongScope);
    assert!(diags.is_empty());
}

#[test]
fn const_val_in_plain_object_ok() {
    // Regression: K02014 false positive — const val is valid in any object declaration
    let diags = check_kotlin(
        "object A { const val a: String = \"$\" }",
        "KotlinPropertyDeclCheck",
    );
    let wrong_scope: Vec<_> = diags
        .iter()
        .filter(|d| d.kind == DiagnosticKind::KConstInWrongScope)
        .collect();
    assert!(wrong_scope.is_empty());
}

#[test]
fn lateinit_on_val_detected() {
    let diags = check_kotlin(
        "class C { lateinit val x: String }",
        DiagnosticKind::KLateinitOnVal,
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KLateinitOnVal);
}

#[test]
fn lateinit_on_var_ok() {
    let diags = check_kotlin(
        "class C { lateinit var x: String }",
        DiagnosticKind::KLateinitOnVal,
    );
    assert!(diags.is_empty());
}

#[test]
fn lateinit_with_initializer_detected() {
    let diags = check_kotlin(
        "class C { lateinit var x: String = \"hi\" }",
        DiagnosticKind::KLateinitWithInitializer,
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KLateinitWithInitializer);
}

#[test]
fn lateinit_without_initializer_ok() {
    let diags = check_kotlin(
        "class C { lateinit var x: String }",
        DiagnosticKind::KLateinitWithInitializer,
    );
    assert!(diags.is_empty());
}

#[test]
fn getter_with_params_detected() {
    let diags = check_kotlin(
        "class C { val x: Int\n  get(p: Int) = 1 }",
        "KGetterWithExplicitParameters",
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KGetterWithExplicitParameters);
}

#[test]
fn getter_without_params_ok() {
    let diags = check_kotlin(
        "class C { val x: Int\n  get() = 1 }",
        "KGetterWithExplicitParameters",
    );
    assert!(diags.is_empty());
}

#[test]
fn abstract_property_in_non_abstract_detected() {
    let diags = check_kotlin(
        "class C { abstract val x: Int }",
        DiagnosticKind::KAbstractPropertyInNonAbstractClass,
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(
        diags[0].kind,
        DiagnosticKind::KAbstractPropertyInNonAbstractClass
    );
}

#[test]
fn abstract_property_in_abstract_class_ok() {
    let diags = check_kotlin(
        "abstract class C { abstract val x: Int }",
        DiagnosticKind::KAbstractPropertyInNonAbstractClass,
    );
    assert!(diags.is_empty());
}

#[test]
fn abstract_property_in_interface_ok() {
    let diags = check_kotlin(
        "interface I { abstract val x: Int }",
        DiagnosticKind::KAbstractPropertyInNonAbstractClass,
    );
    assert!(diags.is_empty());
}

#[test]
fn abstract_property_in_enum_class_ok() {
    // Regression: K02019 false positive — enum classes allow abstract properties
    let diags = check_kotlin(
        "enum class A { X { override val test: String get() = \"OK\" }; abstract val test: String }",
        "KotlinPropertyDeclCheck",
    );
    let abs_in_non_abs: Vec<_> = diags
        .iter()
        .filter(|d| d.kind == DiagnosticKind::KAbstractPropertyInNonAbstractClass)
        .collect();
    assert!(abs_in_non_abs.is_empty());
}

fn kinds(source: &str) -> Vec<DiagnosticKind> {
    check_kotlin(source, "KotlinPropertyDeclCheck")
        .into_iter()
        .map(|d| d.kind)
        .collect()
}

#[test]
fn variable_no_type_no_initializer_detected() {
    assert!(kinds("fun f() { val x }").contains(&DiagnosticKind::KVariableWithNoTypeNoInitializer));
}

#[test]
fn variable_with_type_ok() {
    assert!(
        !kinds("fun f() { val x: Int }")
            .contains(&DiagnosticKind::KVariableWithNoTypeNoInitializer)
    );
}

#[test]
fn variable_with_initializer_ok() {
    assert!(
        !kinds("fun f() { val x = 1 }").contains(&DiagnosticKind::KVariableWithNoTypeNoInitializer)
    );
}

#[test]
fn variable_with_getter_ok() {
    assert!(!kinds("val x get() = 1").contains(&DiagnosticKind::KVariableWithNoTypeNoInitializer));
}

#[test]
fn interface_property_initializer_detected() {
    assert!(
        kinds("interface I { val x: Int = 1 }")
            .contains(&DiagnosticKind::KPropertyInitializerError)
    );
}

#[test]
fn class_property_initializer_ok() {
    assert!(
        !kinds("class C { val x: Int = 1 }").contains(&DiagnosticKind::KPropertyInitializerError)
    );
}

#[test]
fn interface_property_without_initializer_ok() {
    assert!(
        !kinds("interface I { val x: Int }").contains(&DiagnosticKind::KPropertyInitializerError)
    );
}

#[test]
fn property_annotations_and_delegate_sources_are_distinguished() {
    use DiagnosticKind as D;
    for (source, code, expected) in [
        (
            "@A const val x: Int",
            D::KConstWithoutInitializer,
            &["@A const val x: Int"][..],
        ),
        ("@A const val x = 1", D::KConstWithoutInitializer, &[][..]),
        (
            "class C { abstract val x: Int }",
            D::KAbstractPropertyInNonAbstractClass,
            &["abstract val x: Int"][..],
        ),
        (
            "abstract class C { abstract val x: Int }",
            D::KAbstractPropertyInNonAbstractClass,
            &[][..],
        ),
        (
            "fun f() { val (x, y) by delegate }",
            D::KInitializerRequiredForDestructuringDeclaration,
            &["val (x, y) by delegate"][..],
        ),
        (
            "fun f() { val (x, y) = pair }",
            D::KInitializerRequiredForDestructuringDeclaration,
            &[][..],
        ),
        (
            "fun f() = when (val x by delegate) { else -> x }",
            D::KVariableWithNoTypeNoInitializer,
            &["val x by delegate"][..],
        ),
        (
            "val x by delegate",
            D::KVariableWithNoTypeNoInitializer,
            &[][..],
        ),
        (
            "interface I { val x = 1 }",
            D::KPropertyInitializerError,
            &["val x = 1"][..],
        ),
        (
            "interface I { val x: Int get() = 1 }",
            D::KPropertyInitializerError,
            &[][..],
        ),
    ] {
        super::assert_ranges(source, code, expected);
    }
}

#[test]
fn concurrent_property_rules_keep_their_own_diagnostic_anchors() {
    use DiagnosticKind as D;

    for (source, expected) in [
        (
            "class C { const lateinit val x: Int = 1 }",
            &[
                (D::KConstInWrongScope, "const lateinit val x: Int = 1"),
                (D::KLateinitOnVal, "const lateinit val x: Int = 1"),
                (D::KLateinitWithInitializer, "const lateinit val x: Int = 1"),
            ][..],
        ),
        (
            "object O { const lateinit val x: Int }",
            &[
                (D::KConstWithoutInitializer, "const lateinit val x: Int"),
                (D::KLateinitOnVal, "const lateinit val x: Int"),
            ][..],
        ),
        (
            "interface I { abstract lateinit val x: Int = 1 }",
            &[
                (
                    D::KAbstractPropertyWithInitializer,
                    "abstract lateinit val x: Int = 1",
                ),
                (D::KLateinitOnVal, "abstract lateinit val x: Int = 1"),
                (
                    D::KLateinitWithInitializer,
                    "abstract lateinit val x: Int = 1",
                ),
            ][..],
        ),
        (
            "class C { abstract val x: Int get() = 1 }",
            &[
                (
                    D::KAbstractPropertyWithInitializer,
                    "abstract val x: Int get() = 1",
                ),
                (
                    D::KAbstractPropertyInNonAbstractClass,
                    "abstract val x: Int get() = 1",
                ),
            ][..],
        ),
        (
            "abstract class C { abstract var x: Int set(v) {} }",
            &[(
                D::KAbstractPropertyWithInitializer,
                "abstract var x: Int set(v) {}",
            )][..],
        ),
        ("abstract class C { abstract val x: Int by d }", &[][..]),
        ("interface I { val x: Int get() = 1 }", &[][..]),
        ("class C { companion object { const val x = 1 } }", &[][..]),
        (
            "fun f() { const val x }",
            &[
                (D::KConstWithoutInitializer, "const val x"),
                (D::KConstInWrongScope, "const val x"),
                (D::KVariableWithNoTypeNoInitializer, "const val x"),
            ][..],
        ),
    ] {
        let diagnostics = super::check_kotlin(source, "KotlinPropertyDeclCheck");
        let actual: Vec<_> = diagnostics
            .iter()
            .map(|diagnostic| (diagnostic.kind, source[diagnostic.range].trim()))
            .collect();
        assert_eq!(actual, expected, "{source}");
    }
}

#[test]
fn val_with_setter_reports_every_setter_and_allows_var_setters() {
    use DiagnosticKind as D;
    for (source, expected) in [
        ("class C { val x: Int = 1\n set(v) {} }", &["set(v) {}"][..]),
        ("val x: Int = 1\n set(v) = Unit", &["set(v) = Unit"]),
        (
            "class C { val x: Int = 1\n set(a) {}\n set(b) {} }",
            &["set(a) {}", "set(b) {}"],
        ),
        ("class C { var x: Int = 1\n set(v) { field = v } }", &[]),
        ("class C { val x: Int get() = 1 }", &[]),
    ] {
        super::assert_ranges(source, D::KValWithSetter, expected);
    }
}

#[test]
fn const_without_initializer_defers_to_delegate_and_checks_type_only_declarations() {
    use DiagnosticKind as D;
    for (source, expected) in [
        ("const val x: Int", &["const val x: Int"][..]),
        ("const val x", &["const val x"]),
        ("object O { const val A: String }", &["const val A: String"]),
        // Delegated const is handled by delegate rules rather than missing-initializer.
        ("const val x by lazy { 1 }", &[]),
        ("const val x: Int = 1", &[]),
        ("val x: Int", &[]),
    ] {
        super::assert_ranges(source, D::KConstWithoutInitializer, expected);
    }
}

#[test]
fn const_in_wrong_scope_checks_every_kotlin_declaration_container() {
    use DiagnosticKind as D;
    for (source, expected) in [
        // Allowed scopes: file top level, named object, companion object.
        ("const val A = 1", &[][..]),
        ("object O { const val A = 1 }", &[]),
        ("class C { companion object { const val A = 1 } }", &[]),
        ("interface I { companion object { const val A = 1 } }", &[]),
        // Forbidden scopes: class, interface, enum, anonymous object, function, lambda, init, accessors.
        ("class C { const val A = 1 }", &["const val A = 1"]),
        ("interface I { const val A = 1 }", &["const val A = 1"]),
        ("enum class E { X; const val A = 1 }", &["const val A = 1"]),
        ("val o = object { const val A = 1 }", &["const val A = 1"]),
        ("fun f() { const val A = 1 }", &["const val A = 1"]),
        ("val l = run { const val A = 1 }", &["const val A = 1"]),
        ("class C { init { const val A = 1 } }", &["const val A = 1"]),
        (
            "val p: Int get() { const val A = 1; return A }",
            &["const val A = 1"],
        ),
        (
            "object O { fun f() { const val A = 1 } }",
            &["const val A = 1"],
        ),
    ] {
        super::assert_ranges(source, D::KConstInWrongScope, expected);
    }
}

#[test]
fn abstract_property_with_initializer_checks_initializer_and_accessor_bodies() {
    use DiagnosticKind as D;
    for (source, expected) in [
        (
            "abstract class C { abstract val x: Int = 1 }",
            &["abstract val x: Int = 1"][..],
        ),
        (
            "abstract class C { abstract val x: Int\n get() = 1 }",
            &["abstract val x: Int\n get() = 1"],
        ),
        (
            "abstract class C { abstract val x: Int\n get() { return 1 } }",
            &["abstract val x: Int\n get() { return 1 }"],
        ),
        (
            "abstract class C { abstract var x: Int\n set(v) = Unit }",
            &["abstract var x: Int\n set(v) = Unit"],
        ),
        (
            "abstract class C { abstract var x: Int\n set(v) {} }",
            &["abstract var x: Int\n set(v) {}"],
        ),
        // Bodyless accessors and delegates do not trigger this diagnostic.
        ("abstract class C { abstract var x: Int\n get\n set }", &[]),
        (
            "abstract class C { abstract val x: Int by lazy { 1 } }",
            &[],
        ),
        ("abstract class C { abstract val x: Int }", &[]),
    ] {
        super::assert_ranges(source, D::KAbstractPropertyWithInitializer, expected);
    }
}

#[test]
fn lateinit_rules_report_val_and_initializer_independently() {
    use DiagnosticKind as D;
    // A `lateinit val x = 1` violates BOTH rules independently.
    super::assert_ranges(
        "class C { lateinit val x: String = \"a\" }",
        D::KLateinitOnVal,
        &["lateinit val x: String = \"a\""],
    );
    super::assert_ranges(
        "class C { lateinit val x: String = \"a\" }",
        D::KLateinitWithInitializer,
        &["lateinit val x: String = \"a\""],
    );
    super::assert_ranges("class C { lateinit var x: String }", D::KLateinitOnVal, &[]);
    super::assert_ranges(
        "class C { lateinit var x: String }",
        D::KLateinitWithInitializer,
        &[],
    );
    // Delegated lateinit is not an initializer.
    super::assert_ranges(
        "class C { lateinit var x: String by lazy { \"a\" } }",
        D::KLateinitWithInitializer,
        &[],
    );
}

#[test]
fn abstract_property_scope_allows_abstract_interface_enum_and_sealed_only() {
    use DiagnosticKind as D;
    for (source, expected) in [
        ("abstract val top: Int", &["abstract val top: Int"][..]),
        ("class C { abstract val x: Int }", &["abstract val x: Int"]),
        ("object O { abstract val x: Int }", &["abstract val x: Int"]),
        (
            "val o = object { abstract val x: Int }",
            &["abstract val x: Int"],
        ),
        ("fun f() { abstract val x: Int }", &["abstract val x: Int"]),
        ("abstract class C { abstract val x: Int }", &[]),
        ("interface I { abstract val x: Int }", &[]),
        ("sealed class S { abstract val x: Int }", &[]),
        (
            "enum class E { A { override val x = 1 }; abstract val x: Int }",
            &[],
        ),
    ] {
        super::assert_ranges(source, D::KAbstractPropertyInNonAbstractClass, expected);
    }
}

#[test]
fn variable_with_no_type_no_initializer_distinguishes_all_value_sources() {
    use DiagnosticKind as D;
    for (source, expected) in [
        ("val x", &["val x"][..]),
        ("var y", &["var y"]),
        ("fun f() { var z }", &["var z"]),
        // Setter alone does not provide a property type.
        ("var x\n set(v) {}", &["var x\n set(v) {}"]),
        // Accessor return type is distinct from property type, yet getter still types the property.
        ("val x get(): Int = 1", &[]),
        // When-subject delegate cannot type the subject variable.
        ("fun f() = when (val x by d) { else -> x }", &["val x by d"]),
        // Valid value sources.
        ("val x: Int", &[]),
        ("val x = 1", &[]),
        ("val x by lazy { 1 }", &[]),
        ("val x get() = 1", &[]),
        // Destructuring is owned by KInitializerRequiredForDestructuringDeclaration, not here.
        ("fun f() { val (a, b) }", &[]),
    ] {
        super::assert_ranges(source, D::KVariableWithNoTypeNoInitializer, expected);
    }
}

#[test]
fn interface_property_initializer_only_flags_direct_non_abstract_interface_members() {
    use DiagnosticKind as D;
    for (source, expected) in [
        (
            "interface I { val x: Int = 1; var y = 2 }",
            &["val x: Int = 1", "var y = 2"][..],
        ),
        // Explicitly abstract interface property is owned by KAbstractPropertyWithInitializer.
        ("interface I { abstract val x: Int = 1 }", &[]),
        // Nested class, object, companion, accessor local, and method local have their own storage.
        ("interface I { class Nested { val x = 1 } }", &[]),
        ("interface I { object Nested { val x = 1 } }", &[]),
        ("interface I { companion object { val x = 1 } }", &[]),
        (
            "interface I { val x: Int get() { val local = 1; return local } }",
            &[],
        ),
        ("interface I { fun f() { val local = 1 } }", &[]),
        ("interface I { val x: Int get() = 1 }", &[]),
        ("interface I { val x: Int }", &[]),
    ] {
        super::assert_ranges(source, D::KPropertyInitializerError, expected);
    }
}

#[test]
fn getter_with_explicit_parameters_ignores_comments_and_empty_parens() {
    use DiagnosticKind as D;
    for (source, expected) in [
        ("val x: Int get(a: Int) = a", &["(a: Int)"][..]),
        (
            "val x: Int get(a: Int, b: String) = a",
            &["(a: Int, b: String)"],
        ),
        ("val x: Int get(/* empty */) = 1", &[]),
        ("val x: Int get(   ) = 1", &[]),
        ("val x: Int get() = 1", &[]),
        ("val x: Int = 1\n get", &[]),
    ] {
        super::assert_ranges(source, D::KGetterWithExplicitParameters, expected);
    }
}

#[test]
fn property_checks_apply_in_kotlin_scripts() {
    use DiagnosticKind as D;
    super::assert_script_ranges(
        "val x: Int = 1\n set(v) {}",
        D::KValWithSetter,
        &["set(v) {}"],
    );
    super::assert_script_ranges(
        "const val x: Int",
        D::KConstWithoutInitializer,
        &["const val x: Int"],
    );
    super::assert_script_ranges("const val x = 1", D::KConstInWrongScope, &[]);
    super::assert_script_ranges(
        "lateinit val x: String = \"a\"",
        D::KLateinitOnVal,
        &["lateinit val x: String = \"a\""],
    );
    super::assert_script_ranges(
        "val (a, b)",
        D::KInitializerRequiredForDestructuringDeclaration,
        &["val (a, b)"],
    );
    super::assert_script_ranges("val x", D::KVariableWithNoTypeNoInitializer, &["val x"]);
    super::assert_script_ranges(
        "val x: Int get(p: Int) = p",
        D::KGetterWithExplicitParameters,
        &["(p: Int)"],
    );
}
