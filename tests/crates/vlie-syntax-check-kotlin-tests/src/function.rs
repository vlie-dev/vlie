// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::check_kotlin;

use vlie_diagnostics::DiagnosticKind;

#[test]
fn abstract_function_with_body_detected() {
    let diags = check_kotlin(
        "abstract class C { abstract fun f() {} }",
        DiagnosticKind::KAbstractFunctionWithBody,
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KAbstractFunctionWithBody);
}

#[test]
fn val_on_function_parameter_detected() {
    let diags = check_kotlin("fun f(val x: Int) {}", "KValOrVarOnParameter");
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KValOrVarOnParameter);
}

#[test]
fn var_on_secondary_constructor_parameter_detected() {
    let diags = check_kotlin(
        "class C { constructor(var z: Int) {} }",
        "KValOrVarOnParameter",
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KValOrVarOnParameter);
}

#[test]
fn primary_constructor_val_parameter_ok() {
    // `val`/`var` is valid on a primary-constructor parameter (KT_CLASS_PARAM).
    let diags = check_kotlin("class C(val x: Int)", "KValOrVarOnParameter");
    assert!(diags.is_empty());
}

#[test]
fn plain_function_parameter_ok() {
    let diags = check_kotlin("fun f(x: Int) {}", "KValOrVarOnParameter");
    assert!(diags.is_empty());
}

#[test]
fn for_loop_and_catch_not_double_flagged() {
    // These positions are handled by parser diagnostics, not this analysis
    // check — it must stay silent so they are not double-reported.
    assert!(check_kotlin("fun f() { for (x in xs) {} }", "KValOrVarOnParameter").is_empty());
    assert!(
        check_kotlin(
            "fun f() { try {} catch (e: Exception) {} }",
            "KValOrVarOnParameter"
        )
        .is_empty()
    );
}

#[test]
fn noinline_param_without_inline_detected() {
    let diags = check_kotlin(
        "fun runIt(noinline block: () -> Unit) { block() }",
        "KInlineParameterModifierWithoutInline",
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(
        diags[0].kind,
        DiagnosticKind::KInlineParameterModifierWithoutInline
    );
}

#[test]
fn crossinline_param_without_inline_detected() {
    let diags = check_kotlin(
        "fun schedule(crossinline task: () -> Unit) { task() }",
        "KInlineParameterModifierWithoutInline",
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(
        diags[0].kind,
        DiagnosticKind::KInlineParameterModifierWithoutInline
    );
}

#[test]
fn inline_function_param_ok() {
    let diags = check_kotlin(
        "inline fun runIt(noinline block: () -> Unit, crossinline after: () -> Unit) { block(); after() }",
        "KInlineParameterModifierWithoutInline",
    );
    assert!(diags.is_empty());
}

#[test]
fn plain_param_no_inline_modifier_ok() {
    let diags = check_kotlin("fun f(x: Int) {}", "KInlineParameterModifierWithoutInline");
    assert!(diags.is_empty());
}

#[test]
fn abstract_function_without_body_ok() {
    let diags = check_kotlin(
        "abstract class C { abstract fun f() }",
        DiagnosticKind::KAbstractFunctionWithBody,
    );
    assert!(diags.is_empty());
}

#[test]
fn external_function_with_body_detected() {
    let diags = check_kotlin(
        "external fun f() {}",
        DiagnosticKind::KExternalFunctionWithBody,
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KExternalFunctionWithBody);
}

#[test]
fn external_function_without_body_ok() {
    let diags = check_kotlin(
        "external fun f()",
        DiagnosticKind::KExternalFunctionWithBody,
    );
    assert!(diags.is_empty());
}

#[test]
fn external_function_defined_externally_ok() {
    // Regression: K02021 false positive — `= definedExternally` is valid on all platforms
    let diags = check_kotlin(
        "external fun f(): Int = definedExternally",
        DiagnosticKind::KExternalFunctionWithBody,
    );
    assert!(diags.is_empty());
}

#[test]
fn abstract_function_in_non_abstract_class_detected() {
    let diags = check_kotlin(
        "class C { abstract fun f() }",
        DiagnosticKind::KAbstractFunctionInNonAbstractClass,
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(
        diags[0].kind,
        DiagnosticKind::KAbstractFunctionInNonAbstractClass
    );
}

#[test]
fn abstract_function_in_abstract_class_ok() {
    let diags = check_kotlin(
        "abstract class C { abstract fun f() }",
        DiagnosticKind::KAbstractFunctionInNonAbstractClass,
    );
    assert!(diags.is_empty());
}

#[test]
fn abstract_function_in_enum_class_ok() {
    // Regression: K02022 false positive — enum classes allow abstract members
    let diags = check_kotlin(
        "enum class A { ENTRY { override fun t() = \"OK\" }; abstract fun t(): String }",
        "KotlinFunDeclCheck",
    );
    let abs_in_non_abs: Vec<_> = diags
        .iter()
        .filter(|d| d.kind == DiagnosticKind::KAbstractFunctionInNonAbstractClass)
        .collect();
    assert!(abs_in_non_abs.is_empty());
}

#[test]
fn multiple_vararg_parameters_detected() {
    let diags = check_kotlin(
        "fun f(vararg xs: Int, vararg ys: String) {}",
        "KMultipleVarargParameters",
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KMultipleVarargParameters);
}

#[test]
fn single_vararg_ok() {
    let diags = check_kotlin("fun f(vararg xs: Int) {}", "KMultipleVarargParameters");
    assert!(diags.is_empty());
}

#[test]
fn multiple_vararg_primary_constructor_detected() {
    let diags = check_kotlin(
        "class C(vararg val xs: Int, vararg val ys: String)",
        "KMultipleVarargParameters",
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KMultipleVarargParameters);
}

#[test]
fn single_vararg_primary_constructor_ok() {
    let diags = check_kotlin("class C(vararg val xs: Int)", "KMultipleVarargParameters");
    assert!(diags.is_empty());
}

#[test]
fn multiple_vararg_secondary_constructor_detected() {
    let diags = check_kotlin(
        "class C { constructor(vararg xs: Int, vararg ys: String) }",
        "KMultipleVarargParameters",
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KMultipleVarargParameters);
}

#[test]
fn reified_with_inline_ok() {
    let diags = check_kotlin("inline fun <reified T> f() {}", "KReifiedWithoutInline");
    assert!(diags.is_empty());
}

#[test]
fn out_variance_on_function_type_parameter_detected() {
    let diags = check_kotlin("fun <out T> f() {}", "KVarianceOnTypeParameterNotAllowed");
    assert_eq!(diags.len(), 1);
    assert_eq!(
        diags[0].kind,
        DiagnosticKind::KVarianceOnTypeParameterNotAllowed
    );
}

#[test]
fn in_variance_on_function_type_parameter_detected() {
    let diags = check_kotlin(
        "fun <in T> f(x: T) {}",
        "KVarianceOnTypeParameterNotAllowed",
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(
        diags[0].kind,
        DiagnosticKind::KVarianceOnTypeParameterNotAllowed
    );
}

#[test]
fn variance_on_extension_property_type_parameter_detected() {
    let diags = check_kotlin(
        "val <out T> List<T>.first: T get() = this[0]",
        "KVarianceOnTypeParameterNotAllowed",
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(
        diags[0].kind,
        DiagnosticKind::KVarianceOnTypeParameterNotAllowed
    );
}

#[test]
fn variance_on_class_type_parameter_ok() {
    assert!(check_kotlin("class Box<out T>", "KVarianceOnTypeParameterNotAllowed").is_empty());
    assert!(check_kotlin("interface Src<out T>", "KVarianceOnTypeParameterNotAllowed").is_empty());
    assert!(
        check_kotlin(
            "class Fn<in A, out B>",
            "KVarianceOnTypeParameterNotAllowed"
        )
        .is_empty()
    );
}

#[test]
fn invariant_function_type_parameter_ok() {
    assert!(check_kotlin("fun <T> f() {}", "KVarianceOnTypeParameterNotAllowed").is_empty());
}

#[test]
fn variance_on_local_class_not_attributed_to_function() {
    // The type parameter belongs to the local class (legal), not `f`.
    let diags = check_kotlin(
        "fun f() { class Local<out T> }",
        "KVarianceOnTypeParameterNotAllowed",
    );
    assert!(diags.is_empty());
}

#[test]
fn external_expression_body_only_accepts_the_exact_name() {
    for source in [
        "external fun f() = definedExternally()",
        "external fun f() = other",
        "external fun f() = 1",
    ] {
        let diagnostics = check_kotlin(source, DiagnosticKind::KExternalFunctionWithBody);
        assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
    }
    assert!(
        check_kotlin(
            "external fun f() = definedExternally",
            DiagnosticKind::KExternalFunctionWithBody
        )
        .is_empty()
    );
}

#[test]
fn reified_type_parameter_and_inline_value_parameter_ownership() {
    use DiagnosticKind as D;
    for (source, code, expected) in [
        (
            "fun <@A reified T> f() {}",
            D::KReifiedWithoutInline,
            &["reified"][..],
        ),
        (
            "inline fun <@A reified T> f() {}",
            D::KReifiedWithoutInline,
            &[][..],
        ),
        ("class C<reified T>", D::KReifiedWithoutInline, &[][..]),
        (
            "class C { constructor(noinline f: () -> Unit) {} }",
            D::KInlineParameterModifierWithoutInline,
            &[][..],
        ),
        (
            "fun f(noinline task: () -> Unit) {}",
            D::KInlineParameterModifierWithoutInline,
            &["noinline"][..],
        ),
    ] {
        super::assert_ranges(source, code, expected);
    }
}
