// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The bare names that only an instance of a class around a nested class
//! has, and what makes such a name reachable.

use std::collections::BTreeSet;

use vlie_diagnostics::DiagnosticKind::KInaccessibleOuterClassReceiver;
use vlie_salsa::{ClasspathCompleteness, TestDb};

use crate::support::{Project, SCOPE_FUNCTIONS, executions};

/// A file-level `top` and `callee`, read where the source declares neither.
const PACKAGE: &str = "package app\nval top = 1\nfun callee() = 1";

#[track_caller]
fn assert_names(source: &str) -> Vec<Vec<String>> {
    let source = format!("package app\n{source}");
    Project::new(&[SCOPE_FUNCTIONS, PACKAGE], &source).expect(KInaccessibleOuterClassReceiver)
}

/// The report names the class that has the member and the nested class that
/// isn't `inner`, by their simple names.
#[test]
fn a_report_names_the_holder_and_the_class_to_make_inner() {
    let found = assert_names(
        "\
open class Base { val inherited = 1 }
class Outer : Base() {
    val p = 1
    fun q() = 1
    class Nested {
        fun own() = «p» + «q»() + «inherited»
        inner class Deep { inner class Deeper { fun f() = «p» } }
        class Lower { fun f() = «p» }
    }
}
",
    );
    assert_eq!(
        found,
        [
            ["Outer", "Nested"],
            ["Outer", "Nested"],
            ["Outer", "Nested"],
            ["Outer", "Nested"],
            ["Outer", "Lower"],
        ]
    );
}

/// Every kind of class but `inner` holds no instance of the class around
/// it, and a class at the top has none around it.
#[test]
fn only_an_inner_class_reaches_the_instance_around_it() {
    for (nested, name) in [
        ("class N { fun f() = «p» }", "N"),
        ("object N { fun f() = «p» }", "N"),
        ("interface N { fun f() = «p» }", "N"),
        ("enum class N { A; fun f() = «p» }", "N"),
        ("data class N(val a: Int) { fun f() = «p» }", "N"),
        ("annotation class N { class M { fun f() = «p» } }", "M"),
        ("class N { object M { fun f() = «p» } }", "M"),
        ("inner class N { fun f() = p }", ""),
        ("fun f() = p", ""),
        ("val o = object { fun f() = p }", ""),
        ("fun g() { class L { fun f() = p } }", ""),
    ] {
        let found = assert_names(&format!("class Outer {{ val p = 1\n {nested} }}"));
        if !name.is_empty() {
            assert_eq!(found, [["Outer", name]], "nested: {nested}");
        }
    }
    assert_names("class Alone { val p = 1; fun f() = p }\nfun free() = p");
}

/// An object, and a companion object, is its own instance.
#[test]
fn a_member_of_an_object_needs_no_outer_instance() {
    assert_names(
        "\
object Single { val p = 1; class N { fun f() = p } }
class Outer {
    val own = 1
    companion object { val p = 1; fun q() = 1; class Below { fun f() = p + q() } }
    class N { fun f() = p + q() }
}
",
    );
}

/// Inside a companion object the check reports nothing.
#[test]
fn a_name_inside_a_companion_object_is_skipped() {
    assert_names("class Outer { val p = 1\n companion object { fun f() = p } }");
}

#[test]
fn every_place_a_body_writes_a_name_is_checked() {
    assert_names(
        "\
class Outer {
    var p = 1
    fun q(n: Int) = n
    class N(val first: Int = «p») {
        val member = «p»
        val read: Int get() = «p»
        init { «p» }
        constructor() : this(«p»)
        fun write() { «p» = 2; «p» += 1; «p»++ }
        fun parameter(x: Int = «p») = x
        fun text() = \"$«p» ${«p»} ${«q»(1)}\"
        fun ticked() = «`p`» + «`q`»(1)
        fun receiver() = «p».toString()
        fun argument() = «q»(«p»)
        fun lambda() = run { «p» }
        fun local() { fun inside() = «p» }
        fun literal() = object { fun f() = «p» }
    }
}
",
    );
}

/// What a class passes to its supertype, its delegates and its entries is
/// read with no instance of the class around it either.
#[test]
fn an_argument_of_a_class_header_or_a_delegate_is_checked() {
    assert_names(
        "\
open class Takes(val n: Int)
interface Face { fun m(): Int }
class Full(val n: Int) : Face { override fun m() = n }
fun <T> lazily(value: () -> T): Full = Full(1)
class Outer {
    val p = 1
    fun q() = 1
    class Super : Takes(«p»)
    class Inherited : Face by Full(«p»)
    class Chained(n: Int) { constructor() : this(«q»()) }
    enum class Entries(val n: Int) { A(«p»), B(1) { fun f() = «p» } }
    class Expression { fun f() = object : Takes(«p») {} }
    class Local { fun f() { class L { fun g() = «p» } } }
}
",
    );
}

/// A class without a name that a body declares has the members of its
/// supertypes, and an object in a literal still sees the literal's receiver.
#[test]
fn a_class_declared_in_a_body_has_its_inherited_members() {
    assert_names(
        "\
open class Has { val p = 2 }
open class HasNone
class Outer {
    val p = 1
    class N {
        fun expression() = object : Has() { fun g() = p }
        fun other() = object : HasNone() { fun g() = «p» }
        fun local() { class L : Has() { fun g() = p } }
        fun within(o: Outer) = with(o) { object { fun g() = p } }
        fun below(o: Outer) = with(o) { run { p } }
    }
}
",
    );
}

/// An implicit `it` is a lambda's parameter, even when the outer class has
/// a member of that name.
#[test]
fn an_implicit_lambda_parameter_is_no_outer_member() {
    assert_names(
        "\
class Outer {
    val it = 1
    class N {
        fun f(n: Int) = n.let { it }
        fun direct() = «it»
        fun named(n: Int) = n.let { m -> «it» }
    }
}
",
    );
}

/// A qualified name has its receiver, and a reference names no value.
#[test]
fn a_qualified_name_is_not_a_bare_name() {
    assert_names(
        "class Outer { val p = 1; fun q() = 1\n\
         class N { fun f(o: Outer) = o.p + o.q(); fun g() = Outer::p } }",
    );
}

/// What a body can reach under the name comes before the outer member.
#[test]
fn a_nearer_binding_answers_the_name() {
    for nested in [
        "class N { fun f(p: Int) = p }",
        "class N { fun f(): Int { val p = 2; return p } }",
        "class N { fun f() { for (p in 1..2) p } }",
        "class N { fun f() = { p: Int -> p } }",
        "class N(val p: Int) { fun f() = p }",
        "class N(p: Int) { val copy = p }",
        "class N { val p = 2; fun f() = p }",
        "class N : Has() { fun f() = p }",
        "class N { companion object { val p = 2 }\n fun f() = p }",
        "class N { inner class M { val p = 2; fun f() = p } }",
        "class N { val p = 2; inner class M { fun f() = p } }",
        "class N : Has() { inner class M { fun f() = p } }",
        "class N { fun f() = when (val p = 3) { 3 -> p; else -> 0 } }",
        "class N { fun f() = try { 1 } catch (p: Exception) { p } }",
        "class N { fun f(r: Any) { val (p, _) = r; p } }",
        "class N { interface I { val p: Int }\n abstract class C : I { fun f() = p } }",
    ] {
        assert_names(&format!(
            "open class Has {{ val p = 2 }}\nclass Outer {{ val p = 1\n {nested} }}"
        ));
    }
}

/// A file-level or an imported declaration, and the companion of a class
/// around, are reachable with no instance.
#[test]
fn a_declaration_outside_the_classes_answers_the_name() {
    assert_names(
        "\
class Outer {
    val top = 2
    fun callee() = 2
    val shared = 1
    companion object { val shared = 2 }
    class N { fun f() = top + callee() + shared }
}
",
    );
    Project::new(
        &["package lib\nval far = 1\nfun remote() = 1\nobject O { val inside = 1 }"],
        "\
import lib.far
import lib.*
import lib.O.inside
class Outer {
    val far = 2
    val inside = 2
    fun remote() = 2
    class N { fun f() = far + remote() + inside }
}
",
    )
    .expect(KInaccessibleOuterClassReceiver);
}

/// A name written with no call is answered by no function, and a call by a
/// value too.
#[test]
fn a_read_sees_values_and_a_call_sees_both() {
    assert_names(
        "\
fun both() = 1
class Outer {
    val both = 1
    val action = { 1 }
    fun method() = 1
    class N {
        fun both() = 1
        fun read() = «both»
        fun called() = both()
        fun invoked() = «action»()
        fun notCalled() = method
        fun calledMethod() = «method»()
    }
}
",
    );
}

/// The holder is the nearest class around that has the name.
#[test]
fn the_nearest_class_with_the_member_is_the_holder() {
    let found = assert_names(
        "\
class Far {
    val p = 1
    val only = 1
    class Near {
        val p = 2
        class N { fun f() = «p» + «only» }
    }
}
",
    );
    assert_eq!(found, [["Near", "N"], ["Far", "N"]]);
}

/// A class or an object that is in scope under the name is found before the
/// outer member: one of a nested class, a supertype, a class around, a
/// companion object or the file. A read takes its object, and a call its
/// constructor.
#[test]
fn a_classifier_in_scope_answers_the_name() {
    let outer = |members: &str, nested: &str| {
        format!(
            "object topObject\nclass TopClass\n\
             open class Base {{ object inherited; class Made }}\n\
             class Outer {{\n val own = 1; val inherited = 1; val topObject = 1\n\
             fun own() = 1; fun Made() = 1; fun TopClass() = 1\n {members}\n {nested} }}"
        )
    };
    for (members, nested) in [
        ("", "class N { object own; fun f() = own }"),
        (
            "",
            "class N { class own { companion object }; fun f() = own }",
        ),
        ("", "class N { class own; fun f() = own() }"),
        ("", "class N { inner class own; fun f() = own() }"),
        ("", "class N { enum class own { A }; fun f() = own.A }"),
        (
            "",
            "class N { object own { operator fun invoke() = 1 }; fun f() = own() }",
        ),
        (
            "",
            "class N { inner class M { fun f() = own }; object own }",
        ),
        ("", "class N : Base() { fun f() = inherited }"),
        ("", "class N : Base() { fun f() = Made() }"),
        ("", "class N { fun f() = topObject }"),
        ("", "class N { fun f() = TopClass() }"),
        ("", "class N { fun f() { class own; own() } }"),
        ("class Near { object own; class N { fun f() = own } }", ""),
        (
            "companion object { object own }",
            "class N { fun f() = own }",
        ),
        (
            "companion object { class own }",
            "class N { fun f() = own() }",
        ),
        // Neither an object nor an interface has a constructor to call.
        ("", "class N { object own; fun f() = «own»() }"),
        ("", "interface I { interface own; fun f() = «own»() }"),
        // Another class around the use declares it.
        (
            "class M { object own }",
            "class N { fun f() = «own» + «own»() }",
        ),
    ] {
        assert_names(&outer(members, nested));
    }
}

/// A local is in scope from its declaration on.
#[test]
fn a_local_declared_after_the_name_does_not_answer_it() {
    assert_names(
        "class Outer { val p = 1\n class N { fun f() { «p»; val p = 2; p }\n\
         fun g() { run { val p = 2; p }; «p» } } }",
    );
}

#[test]
fn a_name_nothing_declares_is_not_reported() {
    assert_names("class Outer { val p = 1\n class N { fun f() = missing + absent() } }");
}

/// A Java field is read from an instance unless it is static, as a method
/// is.
#[test]
fn a_static_java_member_needs_no_instance() {
    let mut db = TestDb::new();
    db.add_java(
        "package app; public class Tool { public int own() { return 1; } \
         public static int shared() { return 1; } public static final int VALUE = 1; }",
    );
    Project::in_db(
        db,
        &[],
        "src/Use.kt",
        "package app\nclass Outer : Tool() {\n\
         class N { fun f() = «own»() + shared() + VALUE } }",
    )
    .expect(KInaccessibleOuterClassReceiver);
}

/// A receiver a function literal or an extension gives answers the name
/// when its class has it.
#[test]
fn an_implicit_receiver_with_the_member_answers_the_name() {
    assert_names(
        "\
class Plain
class Outer {
    val p = 1
    class N {
        fun given(o: Outer) = with(o) { p }
        fun applied(o: Outer) = o.apply { p }
        fun outside(o: Outer) = with(o) { p } + «p»
        fun other(o: Plain) = with(o) { «p» }
        fun nested(o: Outer, x: Plain) = with(o) { with(x) { p } }
        fun Outer.extended() = p
        fun Plain.extended() = «p»
        val Outer.property: Int get() = p
        val Plain.property: Int get() = «p»
    }
}
",
    );
}

/// A receiver that is no class, as a type parameter's value, could still
/// have the member.
#[test]
fn a_receiver_of_an_undecided_type_leaves_no_finding() {
    assert_names(
        "class Outer { val p = 1\n class N {\n\
         fun <T> T.generic() = p\n fun <T : Outer> T.bounded() = p } }",
    );
}

/// A call that resolves to nothing could give its literal any receiver, at
/// any depth, but not the names beside the literal.
#[test]
fn a_lambda_of_an_unresolved_call_leaves_no_finding() {
    assert_names(
        "\
class Outer {
    val p = 1
    class N {
        fun inside() = unknown { p }
        fun deeper() = unknown { run { p } }
        fun around() = run { unknown { p } + «p» }
        fun argument() = unknown(«p») { p }
        fun named() = unknown(1, { p })
        fun known() = run { «p» }
        fun after() { unknown { p }; «p»; run { «p» } }
    }
}
",
    );
}

#[test]
fn a_lambda_of_an_unresolved_anonymous_constructor_leaves_no_finding() {
    assert_names(
        "\
open class FunctionBase(f: () -> Int)
class Outer {
    val p = 1
    class N {
        fun unknownConstructor() = object : UnknownBase({ p }) {}
        fun knownConstructor() = object : FunctionBase({ «p» }) {}
        fun beside() { object : UnknownBase({ p }) {}; «p» }
    }
}
",
    );
}

/// A supertype that doesn't resolve contributes nothing, unless the file's
/// dependencies haven't all loaded: one of them may declare the name.
#[test]
fn an_unresolved_supertype_is_unknown_on_an_incomplete_classpath_alone() {
    let source = "class Outer { val p = 1\n class N : Missing() { fun f() = «p» }\n\
                  class Plain { fun f() = «p» } }";
    let mut project = Project::new(&[], source);
    project.expect(KInaccessibleOuterClassReceiver);

    let file = project.file.file_id(project.db.db());
    let incomplete = ClasspathCompleteness::new(project.db.db(), BTreeSet::from([file]));
    project.db.db_mut().set_classpath_completeness(incomplete);
    project.edit(&source.replacen("«p»", "p", 1));
    project.expect(KInaccessibleOuterClassReceiver);

    let other = ClasspathCompleteness::new(project.db.db(), BTreeSet::new());
    project.db.db_mut().set_classpath_completeness(other);
    project.edit(source);
    project.expect(KInaccessibleOuterClassReceiver);
}

/// As a supertype, so a receiver: a type that may still load can have the
/// member.
#[test]
fn an_unresolved_receiver_is_unknown_on_an_incomplete_classpath_alone() {
    let source = "class Plain\nclass Outer { val p = 1\n class N {\n\
                  fun Missing.extended() = «p»\n\
                  val Missing?.property: Int get() = «p»\n\
                  fun Plain.known() = «p»\n fun none() = «p» } }";
    let mut project = Project::new(&[], source);
    project.expect(KInaccessibleOuterClassReceiver);

    let file = project.file.file_id(project.db.db());
    let incomplete = ClasspathCompleteness::new(project.db.db(), BTreeSet::from([file]));
    project.db.db_mut().set_classpath_completeness(incomplete);
    project.edit(&source.replacen("«p»", "p", 2));
    project.expect(KInaccessibleOuterClassReceiver);

    project.edit(
        "class Outer { val p = 1\n class N {\n\
         fun <T> given(t: T, f: T.() -> Int) = f(t)\n\
         fun literal(m: Missing) = given(m) { p } } }",
    );
    project.expect(KInaccessibleOuterClassReceiver);
}

/// A property's value is lowered into more than one body, and its names
/// are reported once.
#[test]
fn a_name_lowered_into_several_bodies_is_reported_once() {
    assert_names(
        "class Outer { val p = 1\n class N { val a = «p»\n constructor()\n\
         constructor(n: Int)\n constructor(n: String) } }",
    );
}

/// The parameters of the primary constructor are in scope in the delegate
/// of a property, and stop being so once they are gone.
#[test]
fn removing_a_constructor_parameter_uncovers_the_outer_property() {
    let source = |parameter: &str, name: &str| {
        format!(
            "\
class Outer(private val state: String) {{
    private class Common{parameter} {{
        val length: Int by when ({name}.length) {{
            0 -> {name}::length
            else -> {name}::length
        }}
    }}
}}
"
        )
    };
    let mut project = Project::new(&[], &source("(state: CharSequence)", "state"));
    project.expect(KInaccessibleOuterClassReceiver);
    project.edit(&source("", "«state»"));
    project.expect(KInaccessibleOuterClassReceiver);
    project.edit(&source("(state: CharSequence)", "state"));
    project.expect(KInaccessibleOuterClassReceiver);
}

/// The receivers around a body are built once, however many of its names
/// and sibling literals ask for them.
#[test]
fn the_names_of_a_body_share_one_build_of_the_receivers_around_it() {
    let mut source = String::from("class Outer { val x = 1; class Nested { fun f() {\n");
    for _ in 0..100 {
        source.push_str("    unknownCall { x }\n");
    }
    source.push_str("    val direct = «x»\n    val next = «x»\n} } }\n");
    let (project, logs) = Project::logged(&[], &source);
    executions(&logs, "receivers_around_body");
    project.expect(KInaccessibleOuterClassReceiver);
    assert_eq!(executions(&logs, "receivers_around_body"), 1);
}

/// The receivers of a body follow an edit of its extension receiver, and
/// another body's are not built again.
#[test]
fn an_edit_of_a_receiver_rebuilds_that_of_its_body_alone() {
    let source = |receiver: &str, read: &str| {
        format!(
            "class Plain\nclass Outer {{ val p = 1\n class N {{\n\
             fun untouched() = «p»\n fun {receiver}.extended() = {read} }} }}"
        )
    };
    let (mut project, logs) = Project::logged(&[], &source("Plain", "«p»"));
    executions(&logs, "receivers_around_body");
    project.expect(KInaccessibleOuterClassReceiver);
    assert_eq!(executions(&logs, "receivers_around_body"), 2);

    project.edit(&source("Outer", "p"));
    project.expect(KInaccessibleOuterClassReceiver);
    assert_eq!(executions(&logs, "receivers_around_body"), 1);
}

/// The receivers hold no position and no body of another file, so an edit of
/// either builds none again. A class that a receiver's type now finds does.
#[test]
fn only_an_edit_that_can_change_a_receiver_builds_it_again() {
    const LIBRARY: &str = "package lib\nfun body() = 1";
    let source = "import lib.*\nclass Outer { val p = 1\n class N {\n\
                  fun Later.extended() = «p» } }";
    let (mut project, logs) = Project::logged(&[LIBRARY], source);
    executions(&logs, "receivers_around_body");
    project.expect(KInaccessibleOuterClassReceiver);
    assert_eq!(executions(&logs, "receivers_around_body"), 1);

    project.edit_library(0, &LIBRARY.replace("= 1", "= 1 + 1"));
    project.expect(KInaccessibleOuterClassReceiver);
    assert_eq!(executions(&logs, "receivers_around_body"), 0);

    project.edit(&source.replace("class Outer", "// moved\n\nclass Outer"));
    project.expect(KInaccessibleOuterClassReceiver);
    assert_eq!(executions(&logs, "receivers_around_body"), 0);

    project.edit_library(0, &format!("{LIBRARY}\nclass Later"));
    project.expect(KInaccessibleOuterClassReceiver);
    assert_eq!(executions(&logs, "receivers_around_body"), 1);
}
