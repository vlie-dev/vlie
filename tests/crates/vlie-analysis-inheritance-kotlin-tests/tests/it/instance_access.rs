// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Reads of an instance member in the arguments of a constructor call that
//! runs before the instance exists.
//!
//! The verdicts are those of kotlinc 2.5.0 for the same declarations.

use vlie_analysis_inheritance_kotlin::hir::construction::KotlinInstanceAccessBeforeSuperCallCheck as Check;
use vlie_diagnostics::DiagnosticKind::KInstanceAccessBeforeSuperCall as Access;

use crate::case::{Case, kotlin};

/// A superclass for every case, and the declarations `source` adds.
fn with_base(source: &str) -> Case {
    kotlin(source).and_kotlin(
        "open class B(a: Any? = null, b: Any? = null)
         interface HasM { val m: Int get() = 1 }
         open class WithM { val m = 1 }",
    )
}

#[track_caller]
fn reports(source: &str) {
    assert!(source.contains('«'), "no mark in: {source}");
    with_base(source).reports_hir_marked(&Check, Access);
}

#[track_caller]
fn are_clean(sources: &[&str]) {
    for source in sources {
        with_base(source).is_hir_clean(&Check);
    }
}

#[test]
fn a_member_read_in_the_header_arguments_is_reported_at_its_name() {
    reports("class A : B(«x») { val x = 1 }");
    reports("class A : B(1, «x») { var x = 1 }");
    reports("class A : B(«f»()) { fun f() = 1 }");
    reports("class A : B(a = «x» + 1) { val x = 1 }");
    reports("class A : B(\"${«x»}\") { val x = 1 }");
    reports("class A : B(if (true) «x» else 0) { val x = 1 }");
    reports("class A : HasM, B(«x») { val x = 1 }");
}

#[test]
fn each_read_is_reported() {
    reports("class A : B(«x», «x» + «f»()) { val x = 1; fun f() = 1 }");
}

#[test]
fn a_member_read_through_this_is_reported() {
    reports("class A : B(this.«x») { val x = 1 }");
    reports("class A : B(this?.«x») { val x = 1 }");
    reports("class A : B(this@A.«x») { val x = 1 }");
    reports("class A : B(this.«f»()) { fun f() = 1 }");
    reports("class A : B(this.«x».toString()) { val x = 1 }");
}

#[test]
fn this_reads_the_member_whatever_hides_its_bare_name() {
    reports("class A(val x: Int) : B(this.«x»)");
    reports("class A : B(if (true) { val x = 2; this.«x» } else 0) { val x = 1 }");
    reports("class A : B { val x = 1; constructor(x: Int) : super(this.«x») }");
}

#[test]
fn another_instance_in_scope_is_what_this_means() {
    are_clean(&[
        // The instance around an inner class.
        "class O { val x = 1; inner class A : B(this.x) { val x = 2 } }",
        "class O { val x = 1; inner class A : B { val x = 2; constructor() : super(this.x) } }",
        "class O { val x = 1; fun f() { class A : B(this.x) { val x = 2 } } }",
        "object O { val x = 1; class A : B(this.x) { val x = 2 } }",
        // A companion object of the class, a superclass or a class around it.
        "class A : B(this.x) { val x = 1; companion object { val x = 2 } }",
        "class A : B { val x = 1; constructor() : super(this.x); companion object { val x = 2 } }",
        "open class S(a: Any) { companion object { val x = 2 } }
         class A : S(this.x) { val x = 1 }",
        "class O { companion object { val x = 2 }; class A : B(this.x) { val x = 1 } }",
        "open class S { companion object { val x = 2 } }
         class O : S() { class A : B(this.x) { val x = 1 } }",
        "interface O { companion object { val x = 2 }; class A : B(this.x) { val x = 1 } }",
        // A receiver of the code around a local class.
        "fun String.f() { class A : B(this.length) { val length = 1 } }",
        "val f: String.() -> Unit = { class A : B(this.length) { val length = 1 } }",
        "val String.p: Int get() { class A : B(this.length) { val length = 1 }; return 1 }",
    ]);
}

#[test]
fn this_is_the_class_where_nothing_around_it_has_an_instance() {
    reports("class O { val x = 1; class A : B(this.«x») { val x = 2 } }");
    reports("class O { class N { class A : B(this.«x») { val x = 2 } } }");
    reports("interface O { class A : B(this.«x») { val x = 2 } }");
    reports("fun f() { class A : B(this.«x») { val x = 1 } }");
    reports("class A : B { val x = 1; constructor() : super(this.«x») }");
    // An interface's companion object isn't inherited.
    reports(
        "interface I { companion object { val x = 2 } }
         class A : I, B(this.«x») { val x = 1 }",
    );
    // A label names it whatever else there is.
    reports("class A : B(this@A.«x») { val x = 1; companion object { val x = 2 } }");
    reports("fun String.f() { class A : B(this@A.«length») { val length = 1 } }");
}

#[test]
fn an_object_has_a_header_call_too() {
    reports("object A : B(«x») { val x = 1 }");
    reports("object A : B(«f»()) { fun f() = 1 }");
    reports("object A : B(this@A.«x») { val x = 1 }");
    reports("object A : B(this.«x») { val x = 1 }");
    reports("class O { object A : B(«x») { val x = 1 } }");
    reports("class O { companion object : B(«x») { val x = 1 } }");
    are_clean(&[
        "object A : B(1) { val x = 1; val y = x }",
        "val x = 1\nobject A : B(x) { val x = 2 }",
        // A read of the finished object, which is another error.
        "object A : B(A.x) { val x = 1 }",
        "open class S(a: Any) { companion object { val x = 2 } }
         object A : S(x) { val x = 1 }",
        "class O { companion object : B(x) {}\nval x = 1 }",
    ]);
}

#[test]
fn an_object_literal_has_a_header_call_too() {
    reports("val a = object : B(«x») { val x = 1 }");
    reports("fun f() { object : B(«x») { val x = 1 } }");
    are_clean(&[
        "val x = 1\nval a = object : B(x) { val x = 2 }",
        "fun f(x: Int) { object : B(x) { val x = 1 } }",
        "open class S(a: Any) { companion object { val x = 2 } }
         val a = object : S(x) { val x = 1 }",
        "class O { val x = 1; val a = object : B(x) { val x = 2 } }",
        "class O { val x = 1; val a = object : B(this.x) { val x = 2 } }",
    ]);
}

#[test]
fn a_superclass_of_a_local_class_can_have_the_name_in_its_companion() {
    let base = "open class S(a: Any) { companion object { val x = 2 } }";
    are_clean(&[
        &format!("{base}\nfun f() {{ class A : S(x) {{ val x = 1 }} }}"),
        &format!("{base}\nfun f() {{ class A : S(this.x) {{ val x = 1 }} }}"),
    ]);
    reports(&format!(
        "{base}\nfun f() {{ class A : S(«y») {{ val y = 1 }} }}"
    ));
}

#[test]
fn a_read_of_something_else_is_left_alone() {
    are_clean(&[
        // A constructor parameter, with and without `val`.
        "class A(x: Int) : B(x) { val y = x }",
        "class A(val x: Int) : B(x)",
        // A member of another value.
        "class Cfg { val x = 1 }
         class A : B(Cfg().x) { val x = 1 }",
        // The name of an argument, a type and a label.
        "class A : B(a = 1) { val a = 1 }",
        // `this` of the class around it, which exists.
        "class Outer { val x = 1; inner class A : B(this@Outer.x) { val x = 2 } }",
        // No argument and no supertype call.
        "class A : B() { val x = 1 }",
        "class A : HasM { val x = 1; val y = x }",
        "class A { val x = 1; val y = x }",
        // A class that has no instance members.
        "class A : B(1) { companion object { val x = 1 } }",
    ]);
}

#[test]
fn a_secondary_constructor_reads_members_in_its_delegation_call() {
    reports("class A : B { val x = 1; constructor() : super(«x») }");
    reports(
        "class A : B {
             val x = 1
             constructor(x: Int) : super(x)
             constructor(y: String) : super(«x»)
             constructor() : this(«x»)
         }",
    );
    reports("class A(y: Int) { val x = 1; constructor() : this(«x») }");
    are_clean(&[
        "class A : B { val x = 1; constructor(x: Int) : super(x) }",
        "class A(x: Int) { val y = x; constructor(x: Int, z: Int) : this(x) }",
        // The body runs after the call.
        "class A : B { val x = 1; constructor() : super(1) { x } }",
        "class A : B { val x = 1; constructor() { x } }",
    ]);
}

#[test]
fn a_header_call_without_a_primary_constructor_still_reads_the_member() {
    // kotlinc reports the missing primary constructor beside it.
    reports("class A : B(«x») { val x = 1; constructor() }");
}

#[test]
fn only_own_instance_members_count() {
    are_clean(&[
        "class A : B(x) { class N { val x = 1 } }",
        "class A : B(x) { init { val x = 1 } }",
        // An inherited one is under-reported.
        "class A : WithM(), HasM { val y = m }",
    ]);
}

#[test]
fn a_name_bound_in_the_arguments_hides_the_member() {
    are_clean(&[
        "class A : B(if (true) { val x = 2; x } else 0) { val x = 1 }",
        "class A : B(if (true) { var x = 2; x } else 0) { val x = 1 }",
        "class A(p: Any) : B(if (true) { val (x, y) = p; x + y } else 0) { val x = 1; val y = 1 }",
        "class A : B(if (true) { fun f() = 1\n f() } else 0) { fun f() = 1 }",
        "class A : B(if (true) { fun f(): Int = f()\n 1 } else 0) { fun f() = 1 }",
        "class A : B(when (val x = 2) { 1 -> x; else -> x }) { val x = 1 }",
        "class A : B(if (true) { for (x in 1..2) { x } } else 0) { val x = 1 }",
        "class A : B(if (true) { for ((x, y) in l) x } else 0) { val x = 1; val y = 1 }",
        "class A : B(try { 1 } catch (x: Exception) { x }) { val x = 1 }",
        "class A : B(fun(x: Int) = x) { val x = 1 }",
        "class A : B(if (true) { fun g(x: Int) = x\n g(1) } else 0) { val x = 1 }",
    ]);
}

#[test]
fn a_binding_ends_with_its_scope() {
    // The initializer is read before the name is bound.
    reports("class A : B(if (true) { val x = «x»; x } else 0) { val x = 1 }");
    reports("class A : B(if (true) { val x = 2; x } else «x») { val x = 1 }");
    reports("class A : B(when (val x = 2) { else -> x }, «x») { val x = 1 }");
    reports("class A : B(if (true) { for (x in «x»..2) { x } } else 0) { val x = 1 }");
    reports("class A : B(try { «x» } catch (x: Exception) { x }) { val x = 1 }");
    reports("class A : B(fun(x: Int) = x, «x») { val x = 1 }");
    reports("class A : B(if (true) { fun g(y: Int) = «x» + y\n 1 } else 0) { val x = 1 }");
}

#[test]
fn a_bare_name_in_a_lambda_can_belong_to_its_receiver() {
    are_clean(&[
        "class Cfg { var id = 0 }
         class A : B(Cfg().apply { id = 1 }) { val id = 1 }",
        "class A : B({ x -> x }) { val x = 1 }",
        "class A : B(listOf(1).map { it }) { val it = 1 }",
        // `this` in it can be the receiver too.
        "class A : B(Cfg().apply { this.id }) { val id = 1 }",
    ]);
    // A label names the class whatever the lambda's receiver is.
    reports("class A : B(run { this@A.«x» }) { val x = 1 }");
    // The lambda ends with its braces.
    reports("class A : B(run { 1 }, «x») { val x = 1 }");
}

#[test]
fn a_receiverless_lambda_reads_the_uninitialized_instance() {
    kotlin("class A : B({ «x» + this.«x» }) { val x = 1 }")
        .and_kotlin("open class B(f: () -> Int)")
        .reports_hir_marked(&Check, Access);
    kotlin("class A : B({ it.x + this.x }) { val x = 1 }")
        .and_kotlin("class R { val x = 1 }; open class B(f: R.(R) -> Int)")
        .is_hir_clean(&Check);
}

#[test]
fn only_a_lambda_with_one_parameter_binds_implicit_it() {
    kotlin("class A : B({ it }) { val it = 1 }")
        .and_kotlin("open class B(f: (Int) -> Int)")
        .is_hir_clean(&Check);
    kotlin("class A : B({ «it» }) { val it = 1 }")
        .and_kotlin("open class B(f: () -> Int)")
        .reports_hir_marked(&Check, Access);
    kotlin("class A : B({ x, y -> «it» }) { val it = 1 }")
        .and_kotlin("open class B(f: (Int, Int) -> Int)")
        .reports_hir_marked(&Check, Access);
}

#[test]
fn the_local_class_constructor_answers_the_name() {
    are_clean(&[
        "fun f() { class Foo; class Local : B(Foo()) { fun Foo() = 1 } }",
        "fun f() { class Foo(n: Int); class Local : B(Foo(1)) { fun Foo(n: Int) = n } }",
    ]);
    reports("fun f() { class Local : B(«Foo»()) { fun Foo() = 1 } }");
}

#[test]
fn the_unresolved_anonymous_constructor_leaves_its_lambda_receiver_unknown() {
    // Unknown receiver types leave a conservative gap in lexical resolution.
    are_clean(&["class A : B(object : UnknownBase({ x }) { val y = 1 }) { val x = 1 }"]);
    reports("class A : B(object : UnknownBase({ this@A.«x» }) {}) { val x = 1 }");
    with_base("class A : B(object : FunctionBase({ «x» }) {}) { val x = 1 }")
        .and_kotlin("open class FunctionBase(f: () -> Int)")
        .reports_hir_marked(&Check, Access);
}

#[test]
fn an_anonymous_function_with_a_receiver_can_give_the_name() {
    are_clean(&[
        "class Cfg { var id = 0 }
         class A : B(fun Cfg.() = id) { val id = 1 }",
        "class Cfg { var id = 0 }
         class A : B(fun Cfg.() = this.id) { val id = 1 }",
    ]);
    reports("class A : B(fun() = «x») { val x = 1 }");
    reports("class A : B(fun() = this.«x») { val x = 1 }");
}

#[test]
fn an_object_literal_reads_its_own_members_first() {
    are_clean(&[
        "class A : B(object { val m = 1; fun f() = m }) { val m = 1 }",
        "class A : B(object { val m = 1; fun f() = this.m }) { val m = 1 }",
        // Inherited by the literal.
        "class A : B(object : HasM { fun f() = m }) { val m = 1 }",
    ]);
    reports("class A : B(object { fun f() = «m» }) { val m = 1 }");
    reports("class A : B(object { fun f() = this@A.«m» }) { val m = 1 }");
    // The arguments of the literal's own supertype are outside it.
    reports("class A : B(object : B(«m») { val m = 2 }) { val m = 1 }");
    reports("class A : B(object { val m = 1 }, «m») { val m = 1 }");
}

#[test]
fn an_object_literal_reads_what_it_inherits_before_the_class() {
    are_clean(&[
        "class A : B(object : WithM() { val y = m }) { val m = \"\" }",
        "class A : B(object : WithM(), HasM { fun f() = m }) { val m = \"\" }",
        // From further up, and from a companion object.
        "open class Mid : WithM()
         class A : B(object : Mid() { val y = m }) { val m = \"\" }",
        "open class C { companion object { val x = 1 } }
         class A : B(object : C() { val y = x }) { val x = \"\" }",
        // A function is found by its name, whatever it takes.
        "interface F { fun f() = 1 }
         class A : B(object : F { val y = f() }) { fun f() = \"\" }",
        // Every class has the members of `Any`.
        "class A : B(object { val y = hashCode() }) { override fun hashCode() = 1 }",
        "class A : B(object : HasM { val y = toString() }) { override fun toString() = \"\" }",
        // What isn't found can have the name.
        "class A : B(object : Missing { val y = x }) { val x = 1 }",
        "open class Mid : Missing()
         class A : B(object : Mid() { val y = x }) { val x = 1 }",
    ]);
}

#[test]
fn an_object_literal_reads_the_class_for_a_name_that_it_does_not_inherit() {
    reports("class A : B(object : HasM { val y = «x» }) { val x = 1 }");
    reports(
        "class A : B(object : WithM(), HasM { val y = «x» + «f»() }) {
             val x = 1
             fun f() = 1
         }",
    );
    reports("class A : B(object : HasM { fun f() = object : HasM { val y = «x» } }) { val x = 1 }");
    // A companion object of an interface isn't inherited.
    reports(
        "interface C { companion object { val x = 1 } }
         class A : B(object : C { val y = «x» }) { val x = \"\" }",
    );
    // What one literal inherits ends with it.
    reports("class A : B(object : HasM { val y = m }, «m») { val m = 1 }");
}

#[test]
fn the_local_class_identity_is_independent_of_its_nested_object_body() {
    reports("fun f() { class Local : B(object { val y = «x» }) { val x = 1 } }");
    reports("fun f() { class Local : B(object : HasM { val y = «x» }) { val x = 1 } }");
    are_clean(&[
        "fun f() { class Local : B(object { val x = 2; val y = x }) { val x = 1 } }",
        "fun f() { val x = 2; class Local : B(object { val y = x }) { val x = 1 } }",
    ]);
}

#[test]
fn a_java_supertype_of_an_object_literal_gives_it_names() {
    let case = |source: &str| {
        with_base(source).and_java("public class J { public int x = 1; public static int y = 2; }")
    };
    case("class A : B(object : J() { val z = x }) { val x = 1 }").is_hir_clean(&Check);
    case("class A : B(object : J() { val z = y }) { val y = 1 }").is_hir_clean(&Check);
    case("class A : B(object : J() { val z = «w» }) { val w = 1 }")
        .reports_hir_marked(&Check, Access);
}

#[test]
fn a_property_of_an_object_literal_has_its_own_scope() {
    are_clean(&[
        "class A : B(object { var p: Int = 0; set(x) { field = x } }) { val x = 1 }",
        "class Cfg { var id = 0 }
         class A : B(object { val Cfg.p get() = id }) { val id = 1 }",
    ]);
    reports("class A : B(object { val p get() = «x» }) { val x = 1 }");
    reports("class A : B(object { val p = «x» }) { val x = 1 }");
}

#[test]
fn a_class_declared_in_the_arguments_keeps_its_names_to_itself() {
    are_clean(&[
        "class A : B(if (true) { class L { val x = 1; val y = x }\n 1 } else 0) { val x = 1 }",
        "class A : B(if (true) { class L\n L() } else 0) { fun L() = 1 }",
    ]);
}

#[test]
fn a_declaration_outside_the_class_answers_the_name() {
    // kotlinc passes over the instance that doesn't exist yet.
    are_clean(&[
        "val x = 1
         class A : B(x) { val x = 2 }",
        "fun f() = 1
         class A : B(f()) { fun f() = 2 }",
        "class A : B(x) { val x = 1; companion object { val x = 2 } }",
        "open class S(a: Any) { companion object { val x = 2 } }
         class A : S(x) { val x = 1 }",
        "class Outer { val x = 1; inner class A : B(x) { val x = 2 } }",
        "object Outer { val x = 1; class A : B(x) { val x = 2 } }",
        "enum class Kind { K }
         class A : B(Kind.K) { val Kind = 1 }",
    ]);
}

#[test]
fn an_import_or_the_package_answers_the_name() {
    with_base("package p\nimport q.x\nclass A : q.S(x) { val x = 2 }")
        .and_kotlin("package q\nval x = 1\nopen class S(a: Any)")
        .is_hir_clean(&Check);
    with_base("package p\nimport q.*\nclass A : S(x) { val x = 2 }")
        .and_kotlin("package q\nval x = 1\nopen class S(a: Any)")
        .is_hir_clean(&Check);
    with_base("package p\nclass A : S(x) { val x = 2 }")
        .and_kotlin("package p\nval x = 1\nopen class S(a: Any)")
        .is_hir_clean(&Check);
    // The same property where the file doesn't see it.
    with_base("package p\nclass A : q.S(«x») { val x = 2 }")
        .and_kotlin("package q\nval x = 1\nopen class S(a: Any)")
        .reports_hir_marked(&Check, Access);
}

#[test]
fn a_static_member_of_a_java_superclass_answers_the_name() {
    with_base("class A : J(x) { val x = 2 }")
        .and_java("public class J { public static int x = 1; public J(Object a) {} }")
        .is_hir_clean(&Check);
    with_base("class A : J(«x») { val x = 2 }")
        .and_java("public class J { public int x = 1; public J(Object a) {} }")
        .reports_hir_marked(&Check, Access);
}

#[test]
fn a_local_class_sees_the_names_of_the_code_around_it() {
    are_clean(&[
        "fun f(x: Int) { class A : B(x) { val x = 2 } }",
        "fun f() { val x = 1; class A : B(x) { val x = 2 } }",
        "class Cfg { val id = 0 }
         fun Cfg.f() { class A : B(id) { val id = 2 } }",
        "class Cfg { val id = 0 }
         val r = Cfg().run { class A : B(id) { val id = 2 } }",
        "val o = object : HasM { fun f() { class A : B(m) { val m = 2 } } }",
    ]);
    reports("fun f(y: Int) { class A : B(«x») { val x = 2 } }");
    reports("fun f() { class A : B(«x») { val x = 2 }; val x = 1 }");
    reports("fun f() { { val x = 1 }; class A : B(«x») { val x = 2 } }");
}

#[test]
fn a_cyclic_supertype_chain_ends_the_search_for_companions() {
    reports("open class A : C(«x») { val x = 1 }\nopen class C(a: Any) : A()");
}

#[test]
fn a_name_in_backticks_is_the_same_name() {
    kotlin("class A : B(«`x`») { val x = 1 }\nopen class B(a: Any)")
        .reports_hir(&Check, [(Access, &["x"][..])]);
    kotlin("class A(`x`: Int) : B(x) { val y = 1 }\nopen class B(a: Any)").is_hir_clean(&Check);
}
