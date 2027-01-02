// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which written names use a named import, and which denote another
//! declaration.

use vlie_diagnostics::DiagnosticKind::KUnusedImport;

use crate::support::{Project, SCOPE_FUNCTIONS};

const LIB: &str = "\
package lib
open class Box(val n: Int = 0) { class Inside; fun member() = 1 }
class Held<T>
interface Face
annotation class Tag
typealias Alias = Box
object Registry { val size = 1; fun lookup() = 1 }
class Maker { companion object { val made = 1; fun create() = 1 } }
open class Parent { fun inherited() = 1 }
object Child : Parent()
enum class Color { RED, BLUE }
val answer: Int = 42
var counter: Int = 0
val action: () -> Int = { 1 }
fun helper(): Int = 1
fun other(): Int = 1
fun String.shout(): String = this
val String.initial: Int get() = 1
infix fun Int.near(o: Int): Boolean = true
fun `fall back`() {}
";

#[track_caller]
fn assert_imports(source: &str) -> Vec<Vec<String>> {
    let source = format!("package app\n{source}");
    Project::new(&[SCOPE_FUNCTIONS, LIB], &source).expect(KUnusedImport)
}

/// Assert that `import lib.<path>` is used by `uses` exactly when `used`.
#[track_caller]
fn assert_use(path: &str, uses: &str, used: bool) {
    let import = format!("import lib.{path}");
    let import = if used {
        import
    } else {
        format!("«{import}»")
    };
    assert_imports(&format!("{import}\n{uses}"));
}

/// The report covers the directive and names the path as written.
#[test]
fn an_import_nothing_uses_is_reported_by_its_path() {
    let found = assert_imports(
        "\
«import lib.Box»
«import lib.helper as renamed»
/* a comment */ «import lib.`fall back`»
«import lib.Color.RED;»
import lib.answer
fun use() = answer
",
    );
    assert_eq!(
        found,
        [
            ["lib.Box"],
            ["lib.helper"],
            ["lib.fall back"],
            ["lib.Color.RED"]
        ]
    );
}

#[test]
fn a_file_without_a_named_import_reports_nothing() {
    for source in ["", "fun use() = 1", "import lib.*\nfun use() = 1", "import"] {
        assert_imports(source);
    }
}

#[test]
fn a_type_position_uses_an_imported_class() {
    for uses in [
        "val v: Box? = null",
        "fun f(b: Box) {}",
        "fun f(): Box = TODO()",
        "class C : Box()",
        "fun Box.f() {}",
        "val Box.p: Int get() = 1",
        "fun <T : Box> f() {}",
        "fun <T> f() where T : Box {}",
        "val v: List<Box>? = null",
        "val v: (Box) -> Unit = {}",
        "val v: Box.Inside? = null",
        "fun f(a: Any) = a is Box",
        "fun f(a: Any) = a as Box",
        "fun f(a: Any) = when (a) { is Box -> 1; else -> 2 }",
        "typealias A = Box",
        "val v = Box()",
        "val v = Box::class",
        "val v = Box::member",
        "val v = ::Box",
        "val v = Box.Inside()",
    ] {
        assert_use("Box", uses, true);
    }
    assert_use("Tag", "@Tag class C", true);
    assert_use("Tag", "@file:Tag class C", true);
    assert_use("Alias", "val v: Alias? = null", true);
    assert_use("Alias", "val v = Alias()", true);
    assert_use("Registry", "val v = Registry.size", true);
}

#[test]
fn a_value_position_uses_an_imported_function_or_property() {
    for (path, uses) in [
        ("helper", "val v = helper()"),
        ("helper", "val v = ::helper"),
        ("helper", "fun f(n: Int = helper()) = n"),
        ("helper", "val v = \"${helper()}\""),
        ("answer", "val v = answer"),
        ("answer", "val v = \"$answer\""),
        ("answer", "val v = answer.toString()"),
        ("counter", "fun f() { counter = 1 }"),
        ("counter", "fun f() { counter += 1 }"),
        ("action", "val v = action()"),
        ("shout", "val v = \"\".shout()"),
        ("shout", "fun f(s: String?) = s?.shout()"),
        ("shout", "val v = String::shout"),
        ("initial", "val v = \"\".initial"),
        ("near", "val v = 1 near 2"),
        ("near", "val v = 1.near(2)"),
        ("`fall back`", "fun f() = `fall back`()"),
        ("Color.RED", "val v = RED"),
        ("Registry.lookup", "val v = lookup()"),
        ("Registry.size", "val v = size"),
        ("Maker.Companion.create", "val v = create()"),
        ("Maker.Companion.made", "val v = made"),
        // The object's superclass declares the function.
        ("Child.inherited", "val v = inherited()"),
    ] {
        assert_use(path, uses, true);
        assert_use(path, "fun f() = 1", false);
    }
}

/// An alias is used by its own name alone.
#[test]
fn an_alias_is_used_by_the_name_it_gives() {
    for (path, uses, used) in [
        ("Box as Crate", "val v: Crate? = null", true),
        ("Box as Crate", "val v: lib.Box? = null", false),
        ("helper as aid", "val v = aid()", true),
        ("helper as aid", "fun helper() = 1\nval v = helper()", false),
        ("answer as reply", "val v = \"$reply\"", true),
        ("answer as reply", "fun f(reply: Int) = \"$reply\"", false),
        ("shout as yell", "val v = \"\".yell()", true),
    ] {
        assert_use(path, uses, used);
    }
}

/// A local, a parameter, a member, or another declaration the name
/// resolves to is no use of the import.
#[test]
fn a_name_that_denotes_another_declaration_is_no_use() {
    for (path, uses) in [
        ("answer", "fun f(answer: Int) = answer"),
        ("answer", "fun f(answer: Int) = \"$answer\""),
        ("answer", "fun f(): Int { val answer = 1; return answer }"),
        ("answer", "class C { val answer = 1; fun f() = answer }"),
        (
            "answer",
            "class C { val answer = 1; fun f() = \"$answer\" }",
        ),
        ("answer", "class C(val answer: Int)\nfun f(c: C) = c.answer"),
        (
            "answer",
            "class C(val answer: Int)\nfun f(c: C?) = c?.answer",
        ),
        ("answer", "class C(val answer: Int)\nval v = C::answer"),
        ("helper", "class C { fun helper() = 1; fun f() = helper() }"),
        (
            "helper",
            "class C { fun helper() = 1 }\nfun f(c: C) = c.helper()",
        ),
        (
            "helper",
            "class C { fun helper() = 1 }\nfun f(c: C?) = c?.helper()",
        ),
        ("helper", "class C { fun helper() = 1 }\nval v = C::helper"),
        (
            "shout",
            "class C { fun shout() = 1 }\nfun f(c: C) = c.shout()",
        ),
        (
            "near",
            "class C { infix fun near(n: Int) = 1 }\nfun f(c: C) = c near 1",
        ),
    ] {
        assert_use(path, uses, false);
    }
}

/// One scope that shadows the name hides the import in that scope alone.
#[test]
fn a_use_beside_a_shadowing_declaration_keeps_the_import() {
    for (path, uses) in [
        ("answer", "fun f(answer: Int) = answer\nval v = answer"),
        (
            "helper",
            "class C { fun helper() = 1; fun f() = helper() }\nval v = helper()",
        ),
        ("Box", "class C<Box>(val b: Box)\nval v: Box? = null"),
        (
            "Box",
            "class C { class Box; val b: Box? = null }\nval v: Box? = null",
        ),
    ] {
        assert_use(path, uses, true);
    }
}

/// A call of a value under the imported function's name is undecided, for
/// the function may be what it calls.
#[test]
fn a_call_that_may_choose_the_import_over_a_local_keeps_it() {
    assert_use("helper", "fun f() { val helper = 1; helper() }", true);
    assert_use("action", "fun f(action: () -> Int) = action()", false);
}

/// A type name is shadowed by a type parameter, a classifier of a class
/// body around it, or an earlier one of a block.
#[test]
fn a_classifier_or_type_parameter_around_a_type_name_shadows_it() {
    for (uses, used) in [
        ("class C<Box>(val b: Box)", false),
        ("fun <Box> f(b: Box) {}", false),
        ("val <Box> Held<Box>.p: Int get() = 1", false),
        ("interface I<Box> { fun f(b: Box) }", false),
        ("class C<T>(val b: Box)", true),
        ("class C { class Box; val b: Box? = null }", false),
        ("class C { val b: Box? = null; class Box }", false),
        ("class C { object Box; val b: Box? = null }", false),
        (
            "class C { class Box; inner class D { val b: Box? = null } }",
            false,
        ),
        ("class C { class Other; val b: Box? = null }", true),
        ("fun f() { class Box; val b: Box? = null }", false),
        ("fun f() { val b: Box? = null; class Box }", true),
        ("fun f() { run { class Box }; val b: Box? = null }", true),
        // A nested class doesn't see the type parameters around it.
        ("class C<Box> { class D(val b: Box) }", true),
        ("class C<Box> { fun f(b: Box) {} }", false),
    ] {
        let uses = if uses.contains("Held") {
            format!("import lib.Held\n{uses}")
        } else {
            uses.to_owned()
        };
        assert_use("Box", &uses, used);
    }
}

/// A later segment of a qualified type is a member of the one before it.
#[test]
fn only_the_first_segment_of_a_qualified_type_is_looked_up() {
    let outer = "class Outer { class Box }\n";
    for (uses, used) in [
        ("val v: Outer.Box? = null", false),
        ("val v: Outer . Box? = null", false),
        ("val v: Box.Inside? = null", true),
        ("val v: app.Outer.Box? = null", false),
    ] {
        assert_use("Box", &format!("{outer}{uses}"), used);
    }
}

/// A classifier named in an expression is the import unless it resolves to
/// another class of the name.
#[test]
fn a_class_named_in_an_expression_is_judged_by_the_class_it_is() {
    for (uses, used) in [
        ("class C { class Box; fun f() = Box() }", false),
        (
            "class C { object Box { val n = 1 }; fun f() = Box.n }",
            false,
        ),
        ("class C { class Box; fun f() = Box::class }", false),
        (
            "class C { class Box; fun f() = Box() }\nval v = Box()",
            true,
        ),
    ] {
        assert_use("Box", uses, used);
    }
}

/// An import can bring in a class and a function of one name, and a nested
/// class is neither.
#[test]
fn a_nested_class_is_neither_the_class_nor_the_function_imported() {
    let factory = "package far\nclass Dual\nfun Dual(n: Int) = n";
    for (import, uses) in [
        (
            "«import far.Dual»",
            "class C { class Dual; fun f() = Dual() }",
        ),
        ("import far.Dual", "fun f() = Dual()"),
        ("import far.Dual", "fun f() = Dual(1)"),
    ] {
        Project::new(&[factory], &format!("package app\n{import}\n{uses}")).expect(KUnusedImport);
    }
}

/// A declaration's own name refers to nothing, and neither do the package
/// and the other imports.
#[test]
fn a_declared_name_and_a_directive_are_no_use() {
    for uses in [
        "class C { fun helper() {} }",
        "fun f(helper: Int) {}",
        "class C { val helper = 1 }",
        "import lib.helper as other\nval v = other()",
        "val v = \"helper\"",
    ] {
        assert_use("helper", uses, false);
    }
    Project::new(
        &[LIB],
        "package helper.app\n«import lib.helper»\nfun use() = 1",
    )
    .expect(KUnusedImport);
}

/// A word of a comment keeps an import, as a link of a documentation
/// comment does.
#[test]
fn a_word_of_a_comment_keeps_an_import() {
    for (comment, used) in [
        ("/** Reads [Box]. */", true),
        ("/** @see Box */", true),
        ("/** [lib.Box.member] */", true),
        ("// Box", true),
        ("/* `Box` */", true),
        ("/** Reads [Boxes]. */", false),
        ("// Box_ or _Box or Box2", false),
        ("// box", false),
    ] {
        assert_use("Box", &format!("{comment}\nfun f() = 1"), used);
    }
}

/// A named argument or a label may be spelled as the import, and keeps it:
/// the check takes no place it doesn't know as another declaration.
#[test]
fn a_place_the_check_cannot_judge_keeps_the_import() {
    for uses in [
        "fun take(helper: Int) {}\nfun f() = take(helper = 1)",
        "fun f() { helper@ for (i in 1..2) { break@helper } }",
        "fun f() = missing.helper()",
        "fun f() = missing.helper",
    ] {
        assert_use("helper", uses, true);
    }
}

/// After an error in a body the other names of the file are unsettled, but
/// a local is still one.
#[test]
fn a_broken_body_leaves_only_locals_decided() {
    let member = "class C { fun helper() = 1; fun f() = helper() }";
    assert_use("helper", member, false);
    assert_use("helper", &format!("{member}\nfun g() = missing()"), true);
    assert_use("helper", &format!("{member}\nfun g() {{ val = ) }}"), true);
    assert_use(
        "answer",
        "fun f(answer: Int) = answer\nfun g() = missing()",
        false,
    );
}

/// The import error is the report, and which of two conflicting imports to
/// drop is the author's choice.
#[test]
fn an_import_with_an_error_of_its_own_is_kept() {
    let other = "package other\nclass Box\nfun helper() = 1";
    Project::new(
        &[LIB, other],
        "\
package app
import lib.Missing
import missing.Box as Gone
import lib.Box
import other.Box
«import lib.answer»
fun use() = 1
",
    )
    .expect(KUnusedImport);
}

/// Two functions of one name are overloads, so neither import is an error.
#[test]
fn an_overload_imported_from_two_packages_is_judged_by_the_call() {
    let other = "package other\nfun helper(n: Int) = n";
    Project::new(
        &[LIB, other],
        "package app\nimport lib.helper\n«import other.helper»\nfun use() = helper()",
    )
    .expect(KUnusedImport);
}

/// An imported name must be its own segment: `xplus` of the package `a` is
/// no `plus` of the package `a.x`.
#[test]
fn a_member_is_imported_by_its_whole_last_segment() {
    Project::new(
        &[
            "package a.x\nclass V\noperator fun V.plus(o: V) = o",
            "package a\nimport a.x.V\nfun V.xplus(o: V) = o",
        ],
        "package app\nimport a.x.V\nimport a.x.plus as add\n«import a.xplus as plus»\n\
         fun use(v: V) = v.add(v)",
    )
    .expect(KUnusedImport);
}

/// A declaration of the package with no name is imported by its name alone.
#[test]
fn a_member_of_the_root_package_is_imported_by_its_name() {
    Project::new(
        &["fun rooted() = 1\nfun idle() = 1\nclass V\noperator fun V.plus(o: V) = o"],
        "package app\nimport rooted\n«import idle»\nimport V\nimport plus\n\
         fun use(v: V) = v + v\nval n = rooted()",
    )
    .expect(KUnusedImport);
}

/// A script's own statements use imports as the bodies of its functions do.
#[test]
fn the_statements_of_a_script_use_imports() {
    Project::script(
        &[SCOPE_FUNCTIONS, LIB],
        "\
import lib.helper
import lib.Box
import lib.answer
import lib.counter
«import lib.shout»
«import lib.other»
val v = helper()
val b: Box? = null
println(\"$answer\")
fun inside() { counter = 1 }
run { val other = 1; other }
",
    )
    .expect(KUnusedImport);
}

/// Shadowing the imported name in the file unuses it, and removing the
/// declaration uses it again.
#[test]
fn shadowing_and_unshadowing_a_name_updates_the_report() {
    let source = |import: &str, parameter: &str| {
        format!("package app\n{import}\nfun use({parameter}) = answer")
    };
    let used = source("import lib.answer", "");
    let mut project = Project::new(&[LIB], &used);
    project.expect(KUnusedImport);
    for _ in 0..2 {
        project.edit(&source("«import lib.answer»", "answer: Int"));
        project.expect(KUnusedImport);
        project.edit(&used);
        project.expect(KUnusedImport);
    }
}

/// The library's own edit decides too: an import is an error, not unused,
/// once its declaration is gone.
#[test]
fn removing_the_imported_declaration_silences_the_report() {
    let mut project = Project::new(&[LIB], "package app\n«import lib.helper»\nfun use() = 1");
    project.expect(KUnusedImport);
    project.edit_library(0, &LIB.replace("fun helper()", "fun gone()"));
    assert!(project.findings(KUnusedImport).is_empty());
    project.edit_library(0, LIB);
    project.expect(KUnusedImport);
}
