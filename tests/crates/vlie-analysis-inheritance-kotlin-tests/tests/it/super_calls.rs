// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `super` calls that leave out arguments with default values.

use vlie_analysis_inheritance_kotlin::hir::super_calls::KotlinSuperDefaultCallCheck as Check;
use vlie_diagnostics::DiagnosticKind::KSuperCallWithDefaultParameters as Defaults;
use vlie_salsa::TestDb;

use crate::case::{Case, kotlin};

const BASE: &str = "open class B {
        open fun f(a: Int = 1) {}
        open fun g(a: Int = 1, block: () -> Unit) {}
        open fun h(a: Int, b: Int = 2, c: Int = 3) {}
        open fun none() {}
        open fun required(a: Int) {}
        open fun rest(vararg a: Int) {}
        open fun rest2(a: Int = 1, vararg b: Int) {}
        open fun over(a: Int = 1) {}
        open fun over() {}
        open fun middle(a: Int = 1, b: Int) {}
        open fun last(vararg a: Int, b: Int = 1) {}
        open fun rest3(a: Int, b: Int = 1, vararg c: Int) {}
        open val p: () -> Unit = {}
    }";

/// A member of a subclass of `B` that evaluates `call`.
fn calling(call: &str) -> Case {
    kotlin(&format!("class A : B() {{ fun test() {{ {call} }} }}")).and_kotlin(BASE)
}

#[track_caller]
fn reports(call: &str) {
    calling(call).reports_hir_marked(&Check, Defaults);
}

#[track_caller]
fn are_clean(calls: &[&str]) {
    for call in calls {
        calling(call).is_hir_clean(&Check);
    }
}

#[test]
fn a_call_that_relies_on_a_default_is_reported_at_the_name() {
    reports("super.«f»()");
    reports("super.«h»(1)");
    reports("super.«h»(1, 2)");
    reports("super.«f»().toString()");
    reports("super@A.«f»()");
    reports("super<B>.«f»()");
}

#[test]
fn a_call_that_passes_every_argument_is_legal() {
    are_clean(&[
        "super.f(1)",
        "super.h(1, 2, 3)",
        "super.none()",
        "super.required(1)",
        "super.f(a = 1)",
        "super.h(c = 3, a = 1, b = 2)",
    ]);
}

#[test]
fn an_overload_of_exactly_these_arguments_is_called_instead() {
    are_clean(&["super.over()", "super.over(1)"]);
}

#[test]
fn a_named_argument_can_leave_out_any_default() {
    reports("super.«h»(1, c = 3)");
    reports("super.«h»(a = 1)");
}

#[test]
fn a_required_argument_left_out_beside_a_default_does_not_matter() {
    // kotlinc reports the missing argument as well.
    reports("super.«h»()");
    reports("super.«middle»(1)");
    reports("super.«middle»()");
    reports("super.«h»(b = 1)");
    reports("super.«g»(1)");
    are_clean(&[
        "super.middle(1, 2)",
        "super.middle(1, b = 2)",
        // No default is left out.
        "super.required()",
        // Too many arguments leave nothing out.
        "super.f(1, 2)",
    ]);
}

#[test]
fn a_trailing_lambda_fills_the_last_parameter() {
    reports("super.«g» { }");
    reports("super.«g»() { }");
    are_clean(&["super.g(1) { }", "super.g(1, { })"]);
}

#[test]
fn a_vararg_that_gets_nothing_is_left_out() {
    reports("super.«rest2»()");
    reports("super.«rest2»(1)");
    reports("super.«rest3»(1)");
    reports("super.«rest3»(1, 2)");
    reports("super.«rest3»(1, c = intArrayOf(1))");
    are_clean(&[
        "super.rest2(1, 2)",
        "super.rest2(1, 2, 3)",
        "super.rest3(1, 2, 3)",
        "super.rest3(1, 2, 3, 4)",
        "super.rest3(1, 2, *intArrayOf(3))",
        "super.rest3(1, 2, c = intArrayOf())",
        // A method without a default.
        "super.rest()",
        "super.rest(1)",
        "super.rest(1, 2)",
    ]);
}

#[test]
fn a_vararg_takes_every_argument_up_to_a_named_one() {
    reports("super.«last»()");
    reports("super.«last»(1)");
    reports("super.«last»(1, 2, 3)");
    are_clean(&["super.last(1, b = 2)", "super.last(1, 2, 3, b = 4)"]);
}

/// A call of `super.f` in a subclass of a class with `members`.
fn overloaded(members: &str, call: &str) -> Case {
    kotlin(&format!("class A : O() {{ fun t() {{ {call} }} }}"))
        .and_kotlin(&format!("open class O {{ {members} }}"))
        .and_kotlin("package kotlin\nclass String")
}

#[test]
fn overloads_that_all_leave_out_a_default_need_no_choice() {
    let reports = |members: &str, call: &str| {
        overloaded(members, call).reports_hir_marked(&Check, Defaults);
    };
    // The one with fewer parameters, and the one of the argument's type.
    reports(
        "open fun f(a: Int = 1) {}; open fun f(a: Int = 1, b: Int = 2) {}",
        "super.«f»()",
    );
    reports(
        "open fun f(a: String, b: Int = 1) {}; open fun f(a: Int, b: Int = 1) {}",
        "super.«f»(1)",
    );
    // Only one of them takes the arguments.
    reports(
        "open fun f(a: Int, b: Int = 1) {}; open fun f(a: Int, b: Int, c: Int) {}",
        "super.«f»(1)",
    );
    reports(
        "open fun f(a: Int, b: Int = 1, vararg c: Int) {}; open fun f(a: Int) {}",
        "super.«f»(1, 2)",
    );
}

#[test]
fn overloads_of_different_verdicts_are_left_to_overload_resolution() {
    let is_clean = |members: &str, call: &str| overloaded(members, call).is_hir_clean(&Check);
    // The argument's type decides, which isn't known here.
    is_clean(
        "open fun f(a: Int, b: Int = 1) {}; open fun f(vararg a: String) {}",
        "super.f(\"\")",
    );
    is_clean(
        "open fun f(a: Int, b: Int = 1) {}; open fun f(a: Int) {}",
        "super.f(1)",
    );
    // An ambiguous call resolves to neither.
    is_clean(
        "open fun f(a: Int = 1) {}; open fun f(a: String = \"\") {}",
        "super.f()",
    );
    is_clean(
        "open fun f(a: Int, b: Int = 1) {}; open fun f(a: Int, b: String = \"\") {}",
        "super.f(1)",
    );
    // None of them takes the arguments.
    is_clean(
        "open fun f(a: Int, b: Int = 1) {}; open fun f(a: Int, b: Int, c: Int = 1) {}",
        "super.f()",
    );
    // The property is called.
    is_clean(
        "open fun f(a: Int, b: Int = 1) {}; val f: () -> Unit = {}",
        "super.f()",
    );
}

#[test]
fn a_property_is_not_called_when_a_method_takes_the_arguments() {
    overloaded(
        "open fun f(a: Int = 1) {}; val f: () -> Unit = {}",
        "super.«f»()",
    )
    .reports_hir_marked(&Check, Defaults);
}

#[test]
fn only_a_call_through_super_is_checked() {
    are_clean(&[
        "f()",
        "this.f()",
        "super.p",
        "super.p()",
        "super.f",
        "super.missing()",
        "super.toString()",
        "super",
    ]);
}

#[test]
fn the_call_is_read_in_the_class_it_stands_in() {
    let case = |source: &str| kotlin(source).and_kotlin(BASE);
    case("class A : B() { val x = super.«f»() }").reports_hir_marked(&Check, Defaults);
    case("object A : B() { fun t() = super.«f»() }").reports_hir_marked(&Check, Defaults);
    case("val a = object : B() { fun t() = super.«f»() }").reports_hir_marked(&Check, Defaults);
    case("class A : B() { inner class N { fun t() = super@A.«f»() } }")
        .reports_hir_marked(&Check, Defaults);
    for source in [
        // No supertype has the member.
        "class A : B() { inner class N { fun t() = super.f() } }",
        "class A { fun t() = super.f() }",
        // No class at all.
        "fun t() { super.f() }",
        "class A : B() { fun t() = super@Other.f() }",
    ] {
        case(source).is_hir_clean(&Check);
    }
}

#[test]
fn a_qualifier_selects_the_supertype() {
    let case = |call: &str| {
        kotlin(&format!("class A : L, R {{ fun t() {{ {call} }} }}")).and_kotlin(
            "interface L { fun f(a: Int = 1) {} }
             interface R { fun f(a: Int) {} }",
        )
    };
    case("super<L>.«f»()").reports_hir_marked(&Check, Defaults);
    case("super<R>.f()").is_hir_clean(&Check);
    // Without one, two supertypes could be meant, which is its own error.
    case("super.f()").is_hir_clean(&Check);
    case("super<Missing>.f()").is_hir_clean(&Check);
}

#[test]
fn an_unresolved_qualifier_is_not_guessed_from_the_supertypes() {
    are_clean(&["super<Missing>.f()"]);
}

#[test]
fn an_abstract_member_has_defaults_too() {
    // kotlinc reports the call to an abstract member beside it.
    let base = "abstract class B { abstract fun f(a: Int = 1) }";
    kotlin("class A : B() { override fun f(a: Int) { super.«f»() } }")
        .and_kotlin(base)
        .reports_hir_marked(&Check, Defaults);
    kotlin("class A : B() { override fun f(a: Int) { super.f(a) } }")
        .and_kotlin(base)
        .is_hir_clean(&Check);
}

#[test]
fn an_incomplete_supertype_makes_no_claim() {
    kotlin("class A : B() { fun t() { super.f() } }")
        .and_kotlin("open class B : Missing() { fun f(a: Int = 1) {} }")
        .is_hir_clean(&Check);
}

#[test]
fn a_java_method_has_only_the_defaults_it_overrides() {
    kotlin("class A : J() { fun t() { super.f() } }")
        .and_java("public class J { public void f(int a) {} }")
        .is_hir_clean(&Check);
    kotlin("class A : J() { fun t() { super.«f»() } }")
        .and_java("public class J extends K { @Override public void f(int a) {} }")
        .and_kotlin("open class K { open fun f(a: Int = 1) {} }")
        .reports_hir_marked(&Check, Defaults);
}

#[test]
fn a_default_counts_from_any_depth_of_overrides() {
    let case = |call: &str| {
        kotlin(&format!("class A : M2() {{ fun t() {{ {call} }} }}")).and_kotlin(
            "open class Top { open fun f(a: Int, b: Int = 1) {} }
             open class M1 : Top() { override fun f(a: Int, b: Int) {} }
             open class M2 : M1() {
                 override fun f(a: Int, b: Int) {}
                 open fun f(a: String, b: Int) {}
             }",
        )
    };
    case("super.«f»(1)").reports_hir_marked(&Check, Defaults);
    case("super.f(1, 2)").is_hir_clean(&Check);
    // Two overloads, of which none takes the arguments.
    case("super.f()").is_hir_clean(&Check);
}

#[test]
fn an_overridden_default_counts_since_kotlinc_2_1_20() {
    let case = |name: &str| {
        kotlin(&format!("class A : M() {{ fun t() {{ super.{name}() }} }}")).and_kotlin(
            "open class Top { open fun f(a: Int = 1) {} }
             open class M : Top() { override fun f(a: Int) {} }",
        )
    };
    case("«f»")
        .compiled_by(2, 1, 20)
        .reports_hir_marked(&Check, Defaults);
    case("f").compiled_by(2, 1, 10).is_hir_clean(&Check);
    // A release that isn't known is the newest one.
    case("«f»").reports_hir_marked(&Check, Defaults);
}

#[test]
fn an_inherited_default_that_nothing_overrides_always_counts() {
    for (major, minor, patch) in [(2, 0, 0), (2, 1, 10), (2, 1, 20), (2, 5, 0)] {
        kotlin("class A : M() { fun t() { super.«f»() } }")
            .and_kotlin(
                "open class Top { open fun f(a: Int = 1) {} }
                 open class M : Top()",
            )
            .compiled_by(major, minor, patch)
            .reports_hir_marked(&Check, Defaults);
    }
}

#[test]
fn the_call_follows_an_edit_of_the_supertype() {
    let case = calling("super.«f»()");
    let (mut db, file) = case.open();
    let base = db
        .db()
        .lookup_file(vlie_salsa::FileId::new(1))
        .expect("the second file");
    let count = |db: &TestDb| crate::case::reported_hir(db, file, &Check).len();
    assert_eq!(count(&db), 1);
    db.set_file_text(base, "open class B { open fun f(a: Int) {} }");
    assert_eq!(count(&db), 0);
    db.set_file_text(base, BASE);
    assert_eq!(count(&db), 1);
}

#[test]
fn each_overload_is_read_once() {
    // Selection runs on the actual overloads. The inheritance check reads
    // only its result, even with many distinct declarations of the name.
    let mut members = String::from("fun f(a: Int = 1) {};");
    for arity in 2..=64 {
        let params = (0..arity)
            .map(|i| format!("p{i}: Int"))
            .collect::<Vec<_>>()
            .join(", ");
        members.push_str(&format!("fun f({params}) {{}};"));
    }
    let logs = std::sync::Arc::new(parking_lot::Mutex::new(None));
    let mut db = TestDb::with_logs(std::sync::Arc::clone(&logs));
    db.add_kotlin(&format!("open class O {{ {members} }}"));
    let file = db.add_kotlin("class A : O() { fun t() { super.f() } }").0;
    db.seal_workspace();
    let mut selected = 0;
    for function in vlie_hir_queries::file_functions(db.db(), file) {
        let body = vlie_hir_queries::function_body(db.db(), function);
        let inferred = vlie_inference_bodies::inference(db.db(), function);
        selected += body
            .body
            .exprs
            .iter()
            .filter(|(expr, _)| inferred.super_call_omits_arguments(*expr))
            .count();
    }
    assert_eq!(selected, 1, "one selected omission fact");
    *logs.lock() = Some(Vec::new());
    assert_eq!(crate::case::reported_hir(&db, file, &Check).len(), 1);
    let queries = logs.lock().take().expect("query log enabled");
    assert!(
        !queries.iter().any(|query| query.contains("build_table")
            || query.contains("inference_acyclic(")
            || query.contains("inference_cyclic(")),
        "check consumes the selected fact without regrouping overloads: {queries:?}"
    );
    overloaded(&members, "super.f(1)").is_hir_clean(&Check);
}

#[test]
fn an_exact_overload_ends_the_search_before_any_default_is_asked_for() {
    let members = "fun f(a: Int) {}; fun f(a: Int, b: Int = 1) {}";
    overloaded(members, "super.f(1)").is_hir_clean(&Check);
    // An equal arity alone is insufficient: this overload does not take Int.
    overloaded(
        "fun f(a: String) {}; fun f(a: Int, b: Int = 1) {}",
        "super.«f»(1)",
    )
    .reports_hir_marked(&Check, Defaults);
}

#[test]
fn a_vararg_overload_that_the_call_fills_ends_the_search() {
    let members = "fun f(vararg a: Int) {}; fun f(a: String, b: Int = 1) {}";
    for call in ["super.f()", "super.f(1)", "super.f(1, 2, 3, 4, 5)"] {
        overloaded(members, call).is_hir_clean(&Check);
    }
}

#[test]
fn a_method_the_type_declares_itself_needs_no_question() {
    overloaded("fun f(a: Int = 1) {}", "super.«f»()").reports_hir_marked(&Check, Defaults);
}

#[test]
fn an_inherited_default_counts_only_when_the_caller_says_so() {
    let source = "open class S { open fun f(a: Int = 1) {} } open class O : S() { override fun f(a: Int) {} }";
    kotlin("class A : O() { fun t() { super.«f»() } }")
        .and_kotlin(source)
        .compiled_by(2, 1, 20)
        .reports_hir_marked(&Check, Defaults);
    kotlin("class A : O() { fun t() { super.f() } }")
        .and_kotlin(source)
        .compiled_by(2, 1, 10)
        .is_hir_clean(&Check);
}

#[test]
fn one_method_is_called_whatever_else_is_wrong() {
    let members = "fun f(a: Int, b: Int, c: Int = 3) {}";
    for call in [
        "super.«f»(1, 2)",
        "super.«f»(1)",
        "super.«f»()",
        "super.«f»(1, c = 1)",
        "super.«f»(b = 1)",
    ] {
        overloaded(members, call).reports_hir_marked(&Check, Defaults);
    }
    for call in [
        "super.f(1, 2, 3)",
        "super.f(1, 2, 3, 4)",
        "super.f(a = 1, b = 2, c = 3)",
    ] {
        overloaded(members, call).is_hir_clean(&Check);
    }
}

#[test]
fn a_count_outside_the_parameter_list_cannot_wrap_to_a_match() {
    let args = (0..128).map(|_| "1").collect::<Vec<_>>().join(", ");
    overloaded("fun f(a: Int, b: Int = 1) {}", &format!("super.f({args})")).is_hir_clean(&Check);
}

#[test]
fn a_trailing_lambda_leaves_out_what_stands_before_it() {
    let members = "fun f(a: Int = 1, b: () -> Unit) {}; fun f(a: String, b: Int, c: Int) {}";
    overloaded(members, "super.«f» { }").reports_hir_marked(&Check, Defaults);
    overloaded(members, "super.f(1)").is_hir_clean(&Check);
    overloaded(members, "super.f()").is_hir_clean(&Check);
}

#[test]
fn nothing_to_choose_from_binds_nothing() {
    overloaded("", "super.f()").is_hir_clean(&Check);
}
