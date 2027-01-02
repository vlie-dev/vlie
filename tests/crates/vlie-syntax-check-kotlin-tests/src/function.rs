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

#[test]
fn abstract_function_with_expression_body_and_scope_boundaries() {
    use DiagnosticKind as D;
    for (source, expected) in [
        (
            "abstract class C { abstract fun f() = 1 }",
            &["abstract fun f() = 1"][..],
        ),
        (
            "interface I { abstract fun f() {} }",
            &["abstract fun f() {}"],
        ),
        (
            "sealed class S { abstract fun f() = 0 }",
            &["abstract fun f() = 0"],
        ),
        ("abstract class C { abstract fun f(): Int }", &[]),
        ("class C { fun f() = 1 }", &[]),
    ] {
        super::assert_ranges(source, D::KAbstractFunctionWithBody, expected);
    }

    for (source, expected) in [
        ("abstract fun topLevel()", &["abstract fun topLevel()"][..]),
        ("object O { abstract fun f() }", &["abstract fun f()"]),
        ("val o = object { abstract fun f() }", &["abstract fun f()"]),
        (
            "fun outer() { abstract fun local() }",
            &["abstract fun local()"],
        ),
        (
            "class C { companion object { abstract fun f() } }",
            &["abstract fun f()"],
        ),
        ("sealed class S { abstract fun f() }", &[]),
        ("interface I { abstract fun f() }", &[]),
        ("abstract class C { abstract fun f() }", &[]),
        (
            "enum class E { A { override fun f() {} }; abstract fun f() }",
            &[],
        ),
    ] {
        super::assert_ranges(source, D::KAbstractFunctionInNonAbstractClass, expected);
    }
}

#[test]
fn external_function_body_rejects_blocks_and_non_defined_externally_expressions() {
    use DiagnosticKind as D;
    for (source, expected) in [
        ("external fun f() {}", &["external fun f() {}"][..]),
        ("external fun f() = 42", &["external fun f() = 42"]),
        (
            "external fun f() = (definedExternally)",
            &["external fun f() = (definedExternally)"],
        ),
        (
            "external fun f() = kotlin.js.definedExternally",
            &["external fun f() = kotlin.js.definedExternally"],
        ),
        (
            "external fun f() = definedExternally()",
            &["external fun f() = definedExternally()"],
        ),
        ("external fun f()", &[]),
        ("external fun f(): Int = definedExternally", &[]),
        (
            "class C { external fun f(): String = definedExternally }",
            &[],
        ),
    ] {
        super::assert_ranges(source, D::KExternalFunctionWithBody, expected);
    }
}

#[test]
fn val_or_var_on_parameter_covers_anonymous_functions_and_excludes_other_lists() {
    use DiagnosticKind as D;
    for (source, expected) in [
        ("fun f(val a: Int, var b: String) {}", &["val", "var"][..]),
        (
            "class C { constructor(val a: Int, var b: String) {} }",
            &["val", "var"],
        ),
        // Anonymous functions also own KT_PARAM_LIST > KT_PARAM.
        ("val g = fun(val x: Int) {}", &["val"]),
        ("val g = fun(var x: Int, val y: String) {}", &["var", "val"]),
        ("val g = fun(x: Int) {}", &[]),
        // Primary constructor parameters are KT_CLASS_PARAM, where val/var is legal.
        ("class C(val a: Int, var b: String)", &[]),
        // Lambdas, function types, for-loops, and catch clauses do not double-report here.
        ("val l: (Int) -> Int = { x -> x }", &[]),
        ("fun f() { for (x in xs) {} }", &[]),
        ("fun f() { try {} catch (e: Exception) {} }", &[]),
    ] {
        super::assert_ranges(source, D::KValOrVarOnParameter, expected);
    }
}

#[test]
fn inline_parameter_modifiers_cover_anonymous_functions_and_multiple_modifiers() {
    use DiagnosticKind as D;
    for (source, expected) in [
        (
            "fun f(noinline a: () -> Unit, crossinline b: () -> Unit) {}",
            &["noinline", "crossinline"][..],
        ),
        (
            "fun f(noinline crossinline a: () -> Unit) {}",
            &["noinline", "crossinline"],
        ),
        // Anonymous functions cannot be `inline`, so both modifiers are rejected.
        ("val g = fun(noinline a: () -> Unit) {}", &["noinline"]),
        (
            "val g = fun(crossinline a: () -> Unit) {}",
            &["crossinline"],
        ),
        (
            "val g = fun(noinline a: () -> Unit, crossinline b: () -> Unit) {}",
            &["noinline", "crossinline"],
        ),
        // Legal on inline functions and ignored on non-function parameter owners.
        (
            "inline fun f(noinline a: () -> Unit, crossinline b: () -> Unit) {}",
            &[],
        ),
        ("class C(noinline val f: () -> Unit)", &[]),
        ("context(noinline f: () -> Unit) fun g() {}", &[]),
    ] {
        super::assert_ranges(source, D::KInlineParameterModifierWithoutInline, expected);
    }
}

#[test]
fn multiple_vararg_parameters_reports_every_vararg_after_the_first() {
    use DiagnosticKind as D;
    for (source, expected) in [
        (
            "fun f(vararg a: Int, b: String, vararg c: Long, vararg d: Byte) {}",
            &["vararg c: Long", "vararg d: Byte"][..],
        ),
        (
            "val g = fun(vararg a: Int, vararg b: String) {}",
            &["vararg b: String"],
        ),
        (
            "class C(vararg val a: Int, vararg val b: Int, vararg val c: Int)",
            &["vararg val b: Int", "vararg val c: Int"],
        ),
        (
            "class C { constructor(vararg a: Int, vararg b: Int) {} }",
            &["vararg b: Int"],
        ),
        // Separate parameter lists (e.g. outer and nested function) stay independent.
        (
            "fun outer(vararg a: Int) { fun inner(vararg b: Int) {} }",
            &[],
        ),
    ] {
        super::assert_ranges(source, D::KMultipleVarargParameters, expected);
    }
}

#[test]
fn reified_without_inline_respects_nested_function_and_type_boundaries() {
    use DiagnosticKind as D;
    for (source, expected) in [
        // Nested non-inline inside an inline function still fails.
        (
            "inline fun outer() { fun <reified T> inner() {} }",
            &["reified"][..],
        ),
        // Nested inline inside a non-inline function succeeds.
        ("fun outer() { inline fun <reified T> inner() {} }", &[]),
        // Type boundaries stop the search even when enclosed by a non-inline function.
        ("fun outer() { class Local<reified T> }", &[]),
        (
            "fun outer() { object O { inline fun <reified T> ok() {} } }",
            &[],
        ),
        // Multiple reified type params on one non-inline function report each token.
        (
            "fun <reified A, B, reified C> f() {}",
            &["reified", "reified"],
        ),
    ] {
        super::assert_ranges(source, D::KReifiedWithoutInline, expected);
    }
}

#[test]
fn variance_on_type_parameter_rejects_functions_properties_and_typealiases() {
    use DiagnosticKind as D;
    for (source, expected) in [
        ("fun <in A, out B, C> f() {}", &["in", "out"][..]),
        ("val <in T> List<T>.lastItem: Int get() = 0", &["in"]),
        ("var <out T> T.ext: Int get() = 0\nset(v) {}", &["out"]),
        // Type aliases cannot declare declaration-site variance in any scope.
        ("typealias Producer<out T> = () -> T", &["out"]),
        ("typealias Consumer<in T> = (T) -> Unit", &["in"]),
        ("typealias BiMap<in A, out B> = (A) -> B", &["in", "out"]),
        (
            "class Container { typealias Nested<out T> = List<T> }",
            &["out"],
        ),
        ("fun f() { typealias Local<in T> = (T) -> Unit }", &["in"]),
        // Classes and interfaces (including local classes) permit variance.
        ("class Box<out T>", &[]),
        ("interface Sink<in T>", &[]),
        ("fun <T> outer() { class Local<in A, out B> }", &[]),
        ("typealias Plain<T> = List<T>", &[]),
    ] {
        super::assert_ranges(source, D::KVarianceOnTypeParameterNotAllowed, expected);
    }
}

#[test]
fn local_variable_with_type_parameters_covers_all_block_containers() {
    use DiagnosticKind as D;
    for (source, expected) in [
        ("fun f() { val <T> x = 1 }", &["<T>"][..]),
        ("fun f() { var <A, B> y = 2 }", &["<A, B>"]),
        ("class C { init { val <T> x = 1 } }", &["<T>"]),
        ("val p: Int get() { val <T> x = 1; return x }", &["<T>"]),
        ("fun f() { run { val <T> x = 1 } }", &["<T>"]),
        // Extension properties at top level or class body are legal.
        ("val <T> List<T>.head: T get() = this[0]", &[]),
        ("class C { val <T> List<T>.head: T get() = this[0] }", &[]),
        ("fun f() { val x = 1 }", &[]),
    ] {
        super::assert_ranges(source, D::KLocalVariableWithTypeParameters, expected);
    }
}

#[test]
fn function_checks_apply_in_kotlin_scripts() {
    use DiagnosticKind as D;
    super::assert_script_ranges(
        "abstract fun f() {}",
        D::KAbstractFunctionWithBody,
        &["abstract fun f() {}"],
    );
    super::assert_script_ranges(
        "external fun f() = 1",
        D::KExternalFunctionWithBody,
        &["external fun f() = 1"],
    );
    super::assert_script_ranges("fun f(val x: Int) {}", D::KValOrVarOnParameter, &["val"]);
    super::assert_script_ranges(
        "fun f(vararg a: Int, vararg b: Int) {}",
        D::KMultipleVarargParameters,
        &["vararg b: Int"],
    );
    super::assert_script_ranges(
        "fun <reified T> f() {}",
        D::KReifiedWithoutInline,
        &["reified"],
    );
    super::assert_script_ranges(
        "typealias Bad<out T> = List<T>",
        D::KVarianceOnTypeParameterNotAllowed,
        &["out"],
    );
    super::assert_script_ranges(
        "fun f() { val <T> x = 1 }",
        D::KLocalVariableWithTypeParameters,
        &["<T>"],
    );
    super::assert_script_ranges(
        "fun f(noinline x: () -> Unit) {}",
        D::KInlineParameterModifierWithoutInline,
        &["noinline"],
    );
}
