// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn method_ref_without_sam_context_constructs_function_type() {
    let (mut db, sf) = TestDb::single_java(
        "package test; class Box { } class A { int len(Box b) { return 0; } void m() { var f = this::len; } }",
    );
    db.seal_workspace();
    let func = func_loc_at(db.db(), sf, 1, 1);
    let result = inference(db.db(), func);

    let has_function_type = result.expr_types.iter().any(|(_, ty)| {
        matches!(
            ty.kind(db.db()),
            TypeKind::Function { params, ret, .. }
                if params.len() == 1
                    && matches!(ret.kind(db.db()), TypeKind::Primitive(PrimitiveType::Int))
        )
    });
    assert!(
        has_function_type,
        "this::len without SAM context should construct (Box) -> Int"
    );
}

#[test]
fn no_information_for_type_param_flags_ek1003() {
    let (mut db, sf) =
        TestDb::single_kotlin("fun <T> pick(): T = TODO()\nfun f() { val x = pick() }");
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        diags.iter().any(|d| matches!(
            d.kind,
            vlie_diagnostics::DiagnosticKind::KNoInformationForTypeParameter
        )),
        "an unconstrained type parameter with no arg or expected-type binding must fire K10003, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

#[test]
fn no_information_for_type_param_bound_by_arg_no_diagnostic() {
    let (mut db, sf) =
        TestDb::single_kotlin("fun <T> identity(x: T): T = x\nfun f() { val z = identity(5) }");
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags.iter().any(|d| matches!(
            d.kind,
            vlie_diagnostics::DiagnosticKind::KNoInformationForTypeParameter
        )),
        "an argument-bound type parameter must not fire K10003"
    );
}

#[test]
fn no_information_for_type_param_bound_by_declared_local_type_no_diagnostic() {
    let (mut db, sf) =
        TestDb::single_kotlin("fun <T> pick(): T = TODO()\nfun f() { val x: Int = pick() }");
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags.iter().any(|d| matches!(
            d.kind,
            vlie_diagnostics::DiagnosticKind::KNoInformationForTypeParameter
        )),
        "a declared local-variable type providing the binding must not fire K10003"
    );
}

#[test]
fn incompatible_inference_bounds_flags_ek1004() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class A\nclass B\nclass Box<U>\nclass Holder {\n    fun <X> g(p: Box<X>, q: Box<X>) {}\n    fun f(a: Box<A>, b: Box<B>) { g(a, b) }\n}",
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        diags.iter().any(|d| matches!(
            d.kind,
            vlie_diagnostics::DiagnosticKind::KIncompatibleInferenceBounds
        )),
        "two invariant args forcing distinct types must fire K10004, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

#[test]
fn incompatible_inference_bounds_same_type_no_diagnostic() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class A\nclass Box<U>\nclass Holder {\n    fun <X> g(p: Box<X>, q: Box<X>) {}\n    fun f(a: Box<A>, b: Box<A>) { g(a, b) }\n}",
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags.iter().any(|d| matches!(
            d.kind,
            vlie_diagnostics::DiagnosticKind::KIncompatibleInferenceBounds
        )),
        "two args agreeing on the same type must not fire K10004"
    );
}

#[test]
fn inferred_type_violates_bounds_flags_ek1005() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Animal\nclass Rock\nclass Holder {\n    fun <U : Animal> keep(u: U) {}\n    fun f(r: Rock) { keep(r) }\n}",
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        diags.iter().any(|d| matches!(
            d.kind,
            vlie_diagnostics::DiagnosticKind::KInferredTypeViolatesBounds
        )),
        "an inferred type outside the declared bound must fire K10005, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

#[test]
fn inferred_type_within_bounds_no_diagnostic() {
    let (mut db, sf) = TestDb::single_kotlin(
        "open class Animal\nclass Dog : Animal()\nclass Holder {\n    fun <U : Animal> keep(u: U) {}\n    fun f(d: Dog) { keep(d) }\n}",
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags.iter().any(|d| matches!(
            d.kind,
            vlie_diagnostics::DiagnosticKind::KInferredTypeViolatesBounds
        )),
        "an inferred type within the declared bound must not fire K10005"
    );
}

#[test]
fn cannot_infer_parameter_type_flags_ek1006() {
    let (mut db, sf) = TestDb::single_kotlin("fun f() { val v = { x, y -> x + y } }");
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    let names: Vec<_> = diags
        .iter()
        .filter(|d| {
            matches!(
                d.kind,
                vlie_diagnostics::DiagnosticKind::KCannotInferParameterType
            )
        })
        .flat_map(|d| d.args.iter().cloned())
        .collect();
    assert_eq!(
        names,
        vec![smol_str::SmolStr::new("x"), smol_str::SmolStr::new("y")],
        "both never-fixed lambda params must fire K10006, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

#[test]
fn cannot_infer_parameter_type_case_b_lambda_no_diagnostic() {
    // The lambda's param type comes from the expected function-type context
    // (case B) — never deferred, so K10006 must not fire.
    let (mut db, sf) = TestDb::single_kotlin(
        "fun applyToInt(block: (Int) -> Int): Int = block(1)\nfun f(): Int { return applyToInt { x -> x } }",
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags.iter().any(|d| matches!(
            d.kind,
            vlie_diagnostics::DiagnosticKind::KCannotInferParameterType
        )),
        "a case-B lambda (expected function type) must not fire K10006"
    );
}

#[test]
fn cannot_infer_parameter_type_unresolved_callee_no_diagnostic() {
    // The lambda is deferred only because the callee itself never resolved
    // (`map` is not a modeled member here) — that call already carries its
    // own unresolved-reference diagnostic, so K10006 must not pile on.
    let (mut db, sf) =
        TestDb::single_kotlin("fun f(xs: List<Int>): List<Int> { return xs.map { x -> x + 1 } }");
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags.iter().any(|d| matches!(
            d.kind,
            vlie_diagnostics::DiagnosticKind::KCannotInferParameterType
        )),
        "a lambda deferred only by an unresolved callee must not fire K10006"
    );
}

#[test]
fn cannot_infer_parameter_type_annotated_argument_follows_its_call() {
    let (mut db, sf) = TestDb::single_kotlin(
        "annotation class A\nfun f() {\n    absent @A { x -> x }\n    absent(@A @A { x -> x })\n}",
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags.iter().any(|d| matches!(
            d.kind,
            vlie_diagnostics::DiagnosticKind::KCannotInferParameterType
        )),
        "an annotated lambda of an unresolved call must not fire K10006"
    );
}

/// Regression test: a Java lambda with no target type at all (`var v =
/// (x, y) -> x + y;` — a poly-expression lambda `var` cannot infer a
/// type from) reaches case C the same way a Kotlin deferred lambda does.
/// `report_unresolved_deferred_params` must not report the Kotlin-only
/// K10006 on it — the enclosing `J10004 CannotInferLocalVariableType`
/// already covers this, and K10006 on a Java file is a diagnostic from
/// the wrong language's catalog entirely.
#[test]
fn java_lambda_with_no_target_type_does_not_emit_ek1006() {
    let (mut db, sf) = TestDb::single_java("class C { void m() { var v = (x, y) -> x + y; } }");
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags.iter().any(|d| matches!(
            d.kind,
            vlie_diagnostics::DiagnosticKind::KCannotInferParameterType
        )),
        "a Java file must never emit the Kotlin-only K10006, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// Regression test: a Java array-initializer shorthand with no `new T[]`
/// prefix (`String[] xs = {getName()};`) has no declared `element_type`
/// of its own to fall back on, so its element type must come from
/// unifying every element's own inferred type. The unification variable
/// this produces is never eagerly `InferTy::Resolved` at the point the
/// array-init's own type gets recorded — matching on that directly and
/// falling back to `Object` on anything else silently discarded the
/// unification result and always produced `Object[]`, mismatching
/// against any more specific declared array type.
#[test]
fn untyped_array_init_element_type_comes_from_unified_elements() {
    let (mut db, sf) = TestDb::single_java(
        r#"class C {
                static String getName() { return "x"; }
                static void m() {
                    String[] labels = {getName()};
                }
            }"#,
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags
            .iter()
            .any(|d| matches!(d.kind, vlie_diagnostics::DiagnosticKind::TypeMismatch)),
        "{{getName()}} assigned to a declared String[] must not mismatch, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// Regression test: a class implementing an interface and concretely
/// overriding one of its methods (`class Config implements
/// ConfigMXBean { public String getName() {...} }`, `class DataSource
/// extends Config`) used to report a bare call to that method from a
/// further subclass as ambiguous — `members_over_type_closure` walked
/// the *entire* transitive supertype closure and collected a candidate
/// from every type declaring the name, including both the class's own
/// concrete override (reached via the superclass chain) and the
/// interface's abstract declaration (reached one level further via that
/// same superclass's own `implements` clause) — two candidates for what
/// is really the same member, not a genuine overload.
#[test]
fn class_overriding_an_interface_method_is_not_ambiguous_from_a_further_subclass() {
    let (mut db, sf) = TestDb::single_java(
        r#"interface ConfigMXBean {
                String getName();
            }
            class Config implements ConfigMXBean {
                public String getName() { return "x"; }
            }
            class DataSource extends Config {
                void m() {
                    getName();
                }
            }"#,
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags.iter().any(|d| matches!(
            d.kind,
            vlie_diagnostics::DiagnosticKind::AmbiguousMethodInvocation
        )),
        "a class's own override of an interface method must not read as ambiguous, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

/// Regression test: JLS §15.12.2's fixed-arity phases (1/2) never
/// consider a variable-arity method at all — that's phase 3's job, tried
/// only when no fixed-arity candidate applies. `is_applicable_loose`
/// doesn't distinguish the phases, so a fixed-arity overload
/// (`createInstance(String, Class<T>)`) and its own vararg sibling
/// (`createInstance(String, Class<T>, Object...)`, satisfied here with
/// zero variadic elements) both looked applicable for a 2-argument call,
/// with neither more specific than the other by the simple
/// same-arity-only `most_specific` check — a false J11006 ambiguity.
#[test]
fn exact_arity_overload_is_not_ambiguous_with_its_own_vararg_sibling() {
    let (mut db, sf) = TestDb::single_java(
        r#"class C {
                static <T> T createInstance(String name, Class<T> clazz) {
                    return createInstance(name, clazz, new Object[0]);
                }
                static <T> T createInstance(String name, Class<T> clazz, Object... args) {
                    return null;
                }
                void m() {
                    createInstance("x", String.class);
                }
            }"#,
    );
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags.iter().any(|d| matches!(
            d.kind,
            vlie_diagnostics::DiagnosticKind::AmbiguousMethodInvocation
        )),
        "an exact-arity call must not be ambiguous with its own vararg overload, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}
