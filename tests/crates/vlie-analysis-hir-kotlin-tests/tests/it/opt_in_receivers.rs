// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The class whose own markers a use of a member requires: the one it is
//! called on, unless its declaration names that class by a typealias.

use vlie_diagnostics::DiagnosticKind::KOptInUsageError;
use vlie_salsa::TestDb;

use crate::support::{OPT_IN, Project, SCOPE_FUNCTIONS};

/// A marked class below an unmarked one, and a class that opts in to its
/// marked superclass.
const CLASSES: &str = "\
package lib
@RequiresOptIn annotation class Marker
open class Base {
    val size = 1
    fun run(): Int = 1
}
@Marker open class Marked : Base() {
    fun own(): Int = 1
    fun Int.mixed(): Int = this
    companion object { fun made(): Int = 1 }
}
@OptIn(Marker::class) class Accepted : Marked()
@OptIn(Marker::class) typealias MarkedAlias = Marked
typealias AcceptedAlias = Accepted
@OptIn(Marker::class) typealias MarkedList = List<Marked>
";

#[track_caller]
fn assert_uses(source: &str) -> Vec<Vec<String>> {
    let source = format!("package app\nimport lib.*\n{source}");
    Project::new(&[OPT_IN, SCOPE_FUNCTIONS, CLASSES], &source).expect(KOptInUsageError)
}

#[test]
fn a_member_requires_the_markers_of_the_class_it_is_called_on() {
    let found = assert_uses(
        "\
fun marked(c: Marked, n: Marked?) {
    «c.run()»; «c.own()»; «c.size»; «n?.run()»; «n!!.size»
    with(c) { «run()»; «size»; «own()»; «this.run()» }
    with(c) { «1.mixed()» }
}
fun base(c: Base) { c.run(); c.size; with(c) { run() } }
fun accepted(c: Accepted) { c.run(); c.own(); c.size; with(c) { own(); size } }
",
    );
    assert!(found.iter().all(|args| args[1] == "Marker"));
    assert_eq!(found[0], ["run", "Marker"]);
    assert_eq!(found[2], ["size", "Marker"]);
}

/// A constructor and a static member have no receiver, so they require the
/// markers of the class that declares them.
#[test]
fn a_constructor_or_static_member_requires_its_own_classs_markers() {
    assert_uses(
        "\
fun use() {
    «Marked()»
    Accepted()
    Base()
}
",
    );
    let java = "package lib;\n@Marker public class Tool {\n    \
                public static int shared() { return 1; }\n    \
                public static final int VALUE = 1;\n    public int own() { return 1; }\n}";
    let uses = "package app\nimport lib.*\nclass Mine : Tool()\n\
                fun use(t: Tool) { «Tool.shared()»; «Tool.VALUE»; «t.own()» }";
    let uses = uses.replace(
        "class Mine : Tool()",
        "@OptIn(Marker::class) class Mine : Tool()",
    );
    let mut db = TestDb::new();
    db.add_java(java);
    Project::in_db(db, &[OPT_IN, CLASSES], "src/Use.kt", &uses).expect(KOptInUsageError);
}

/// An object named as the receiver is of its own class, not of the one
/// that declares the member.
#[test]
fn an_object_receiver_requires_the_objects_own_markers() {
    assert_uses(
        "\
@OptIn(Marker::class) object Single : Marked()
@Marker object Hidden : Base()
class Host { @OptIn(Marker::class) companion object : Marked() }
class HiddenHost { @Marker companion object : Base() }
fun use() {
    Single.run(); Single.size; with(Single) { run() }
    «Hidden.run()»; «Hidden.size»
    Host.run(); Host.size; Host.Companion.run()
    «HiddenHost.run()»; «HiddenHost.size»
}
",
    );
}

/// A file's top-level functions have no class, whatever the file holds.
#[test]
fn a_top_level_function_requires_no_class_marker() {
    assert_uses("fun api() = 1\nfun Base.extended() = 1\nfun use(b: Base) { api(); b.extended() }");
}

/// The value of a type parameter is of no class.
#[test]
fn a_receiver_of_a_type_parameter_requires_nothing() {
    assert_uses(
        "@OptIn(Marker::class) fun <T : Marked> bounded(t: T) = t\n\
         fun <T : Base> use(t: T) { t.run(); t.size }",
    );
}

/// The nearest implicit receiver that has the member is the one it is
/// called on.
#[test]
fn an_implicit_receiver_is_the_nearest_that_has_the_member() {
    assert_uses(
        "\
class Plain { fun plain() = 1 }
@OptIn(Marker::class) class Inside : Marked() {
    fun use() { run(); size; own() }
    fun use(other: Plain) = with(other) { plain(); run(); own() }
}
fun use(m: Marked, p: Plain, b: Base) {
    with(m) { with(p) { «run()»; plain() } }
    with(m) { with(b) { run(); size } }
    with(b) { with(m) { «run()» } }
}
",
    );
}

/// kotlinc keeps the alias a declaration writes and reads its annotations,
/// not those of the class it names.
#[test]
fn a_receiver_declared_by_a_typealias_requires_nothing() {
    assert_uses(
        "\
@OptIn(Marker::class) class Holder(val aliased: MarkedAlias, val absent: MarkedAlias?) {
    fun make(): MarkedAlias = aliased
    fun plain(): Marked = aliased
    val computed: MarkedAlias get() = aliased
    val direct: Marked = aliased
}
@OptIn(Marker::class) fun top(h: Holder): MarkedAlias = h.aliased
@OptIn(Marker::class) fun direct(h: Holder): Marked = h.aliased
@OptIn(Marker::class) val topValue: MarkedAlias = Marked()
@OptIn(Marker::class) val topDirect: Marked = Marked()
fun use(h: Holder, p: MarkedAlias, d: Marked, a: AcceptedAlias) {
    h.aliased.run(); h.aliased.size; h.aliased.own()
    h.absent?.own(); h.absent!!.run(); h.absent!!.size
    h.make().own(); h.computed.own()
    top(h).own(); topValue.own()
    p.own(); p.size
    a.own(); a.run()
    «h.plain().own()»; «h.direct.own()»
    «direct(h).own()»; «topDirect.own()»
    «d.own()»
}
",
    );
}

/// An implicit receiver is of its class, whatever its declaration writes.
#[test]
fn an_implicit_receiver_declared_by_a_typealias_requires_its_class() {
    assert_uses(
        "fun use(p: MarkedAlias, a: AcceptedAlias) { with(p) { «run()» }; with(a) { run() } }",
    );
}

/// An inferred local has the type its initializer was declared with, and a
/// written type is its own.
#[test]
fn a_local_is_read_as_its_declaration_or_its_initializer() {
    assert_uses(
        "\
@OptIn(Marker::class) class Holder(val aliased: MarkedAlias, val direct: Marked)
@OptIn(Marker::class) fun use(h: Holder, p: MarkedAlias) {}
fun locals(h: Holder, p: MarkedAlias) {
    val inferred = h.aliased
    val copy = inferred
    val third = copy
    inferred.own(); copy.own(); third.own(); third.size
    val parameter = p
    parameter.own()
    val safe = p?.let { it }
    val asserted = h.aliased!!
    asserted.own()
    val direct = h.direct
    val directCopy = direct
    «direct.own()»; «directCopy.own()»
    @OptIn(Marker::class) val written: MarkedAlias = h.direct
    written.own()
    @OptIn(Marker::class) val unwritten: Marked = h.aliased
    «unwritten.own()»
}
",
    );
}

/// A binding no declaration gives a type to is no alias: a lambda's
/// parameter, a loop variable, a destructured entry and an initializer
/// that is another expression.
#[test]
fn a_binding_with_no_written_type_is_no_alias() {
    assert_uses(
        "\
class Two(val first: Int)
@OptIn(Marker::class) operator fun Two.component1(): Marked = Marked()
@OptIn(Marker::class) class Many { operator fun iterator(): Many = this
    operator fun hasNext() = true
    operator fun next(): Marked = Marked() }
@OptIn(Marker::class) fun each(f: (Marked) -> Unit) {}
fun use(p: MarkedAlias, two: Two, many: Many, flag: Boolean) {
    val (entry) = two
    «entry.own()»
    for (item in many) { «item.own()» }
    each { «it.own()» }
    each { named -> «named.own()» }
    val chosen = if (flag) p else p
    «chosen.own()»
    «(if (flag) p else p).own()»
}
",
    );
}

/// A captured local belongs to the body around the local class or the
/// object that reads it.
#[test]
fn a_captured_alias_is_followed_into_the_declaring_body() {
    assert_uses(
        "\
@OptIn(Marker::class) class Holder(val aliased: MarkedAlias, val direct: Marked)
fun use(h: Holder, p: MarkedAlias, d: Marked) {
    val value = h.aliased
    val copy = value
    val direct = h.direct
    class Reader {
        val first = value
        fun read() = value.own() + copy.own() + p.own() + «direct.own()» + «d.own()»
        fun local(): Int { val again = copy; return again.own() }
    }
    val literal = object { fun read() = copy.own() + «direct.own()» }
    val lambda = { value.own() + «direct.own()» }
}
",
    );
}

/// A typealias is one by what its name denotes where it is written.
#[test]
fn a_written_name_is_an_alias_by_its_own_scope() {
    assert_uses(
        "\
class Other { fun own() = 1 }
@OptIn(Marker::class) class Shadow {
    class MarkedAlias : Marked()
    fun make(): MarkedAlias = MarkedAlias()
    fun outer(): lib.MarkedAlias = Marked()
}
@Marker class Plain { fun own() = 1 }
@OptIn(Marker::class) class Maker {
    fun plain(): Plain = Plain()
    fun nullable(): lib.MarkedAlias? = null
}
fun use(s: Shadow, m: Maker) {
    s.make().own()
    s.outer().own()
    «m.plain().own()»
    m.nullable()?.own()
}
",
    );
}

/// An initializer that reads itself establishes no alias, and the walk of
/// it ends.
#[test]
fn a_cyclic_initializer_is_no_alias() {
    assert_uses(
        "\
fun use() {
    val a = b
    val b = a
    a.own()
    val c = c
    c.own()
}
",
    );
}

/// The receiver's alias follows an edit of the file that declares it.
#[test]
fn editing_the_declared_type_updates_the_report() {
    let holder = "package app\nimport lib.*\n\
                  @OptIn(Marker::class) class Holder(val value: MarkedAlias)";
    let uses = "package app\nfun use(h: Holder) { val v = h.value; v.own() }";
    let mut project = Project::new(&[OPT_IN, CLASSES, holder], uses);
    project.expect(KOptInUsageError);
    project.edit_library(2, &holder.replace("MarkedAlias", "Marked"));
    assert_eq!(project.findings(KOptInUsageError).len(), 1);
    project.edit_library(2, holder);
    project.expect(KOptInUsageError);
}
