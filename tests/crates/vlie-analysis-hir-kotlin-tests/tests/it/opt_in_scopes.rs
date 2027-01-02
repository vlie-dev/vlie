// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Where an opt-in or a propagated marker covers the uses of what the
//! marker marks.

use vlie_diagnostics::DiagnosticKind::KOptInUsageError;

use crate::support::{OPT_IN, Project, SCOPE_FUNCTIONS};

/// Two markers, and what each marks.
const API: &str = "\
package api
@RequiresOptIn annotation class Marker
@RequiresOptIn annotation class Other
@Marker fun api(): Int = 1
@Other fun other(): Int = 1
object Outer { @RequiresOptIn annotation class Nested }
@Outer.Nested fun nested(): Int = 1
";

#[track_caller]
fn assert_uses(source: &str) {
    let source = format!("package app\nimport api.*\n{source}");
    Project::new(&[OPT_IN, SCOPE_FUNCTIONS, API], &source).expect(KOptInUsageError);
}

#[test]
fn an_annotation_that_names_the_marker_covers_its_uses() {
    for annotation in [
        "@OptIn(Marker::class)",
        "@OptIn(Other::class, Marker::class)",
        "@OptIn(Marker::class, Other::class)",
        "@OptIn(api.Marker::class)",
        "@OptIn(markerClass = arrayOf(Marker::class))",
        "@OptIn(markerClass = [Marker::class])",
        "@OptIn(*[Marker::class])",
        "@OptIn(*arrayOf(Other::class, Marker::class))",
        "@OptIn(Other::class, *[Marker::class])",
        "@OptIn(markerClass = *arrayOf(Marker::class))",
        "@OptIn((Marker::class))",
        "@UseExperimental(Marker::class)",
        "@kotlin.OptIn(Marker::class)",
        "@OptIn(Other::class) @OptIn(Marker::class)",
        "@Marker",
        "@api.Marker",
    ] {
        assert_uses(&format!("{annotation} fun use() = api()"));
    }
}

#[test]
fn an_annotation_that_names_another_marker_covers_nothing() {
    for annotation in [
        "@OptIn(Other::class)",
        "@OptIn",
        "@OptIn()",
        "@OptIn(Missing::class)",
        "@OptIn(*[Other::class])",
        "@OptIn(*[])",
        "@OptIn(Marker)",
        "@OptIn(\"Marker\")",
        "@Other",
        "@Missing(Marker::class)",
        "@Listed(Marker::class)",
        "@app.OptIn(Marker::class)",
        "@Suppress(\"UNUSED\")",
    ] {
        assert_uses(&format!(
            "annotation class Listed(val c: kotlin.reflect.KClass<*>)\n\
             annotation class OptIn(vararg val c: kotlin.reflect.KClass<*>)\n\
             {annotation} fun use() = «api()»"
        ));
    }
}

/// A class named `OptIn` that is nested in one of `kotlin` opts in to
/// nothing.
#[test]
fn a_nested_class_named_as_the_opt_in_covers_nothing() {
    let nested = "package kotlin\nclass Outer {\n\
                  annotation class OptIn(vararg val c: kotlin.reflect.KClass<*>) }";
    Project::new(
        &[OPT_IN, API, nested],
        "import api.*\n@kotlin.Outer.OptIn(Marker::class) fun use() = «api()»\n\
         @kotlin.OptIn(Marker::class) fun accepted() = api()",
    )
    .expect(KOptInUsageError);
}

/// The marker named by an import alias, by a name of the class around the
/// annotation, or by its outer class is the same marker.
#[test]
fn a_marker_keeps_its_identity_under_another_name() {
    for source in [
        "import api.Marker as Alias\n@OptIn(Alias::class) fun use() = api()",
        "import api.Marker as Alias\n@Alias fun use() = api()",
        "import kotlin.OptIn as Accept\n@Accept(Marker::class) fun use() = api()",
        "@OptIn(Outer.Nested::class) fun use() = nested()",
        "@Outer.Nested fun use() = nested()",
        "import api.Outer.Nested\n@OptIn(Nested::class) fun use() = nested()",
        "@OptIn(Nested::class) fun use() = «nested()»",
    ] {
        assert_uses(source);
    }
}

/// The name of a marker is looked up from the annotation outward, through
/// the classes, objects and companions around it.
#[test]
fn a_marker_name_is_resolved_in_the_classes_around_the_annotation() {
    let own = |around: &str| {
        format!(
            "class Host {{\n    annotation class Marker\n    \
             @RequiresOptIn annotation class Own\n    @Own fun own() = 1\n    {around}\n}}"
        )
    };
    for source in [
        own("@OptIn(Own::class) fun use() = own()"),
        own("@Own fun use() = own()"),
        own("inner class Deep { @OptIn(Own::class) fun use() = own() }"),
        // `Host.Marker` hides the one of the imported package.
        own("@OptIn(Marker::class) fun use() = «api()»"),
        own("inner class Deep { @Marker fun use() = «api()» }"),
        // A class's own annotations are written outside its body.
        "@OptIn(Own::class) class Host {\n    @RequiresOptIn annotation class Own\n    \
         @Own fun own() = 1\n    fun use() = «own()»\n}"
            .to_owned(),
        "@OptIn(Host.Own::class) class Host {\n    @RequiresOptIn annotation class Own\n    \
         @Own fun own() = 1\n    fun use() = own()\n}"
            .to_owned(),
        "class Host {\n    companion object {\n        \
         @RequiresOptIn annotation class Own\n        @Own fun own() = 1\n        \
         @OptIn(Own::class) fun use() = own()\n    }\n}"
            .to_owned(),
        "object `a b` {\n    @RequiresOptIn annotation class Own\n    @Own fun own() = 1\n    \
         @OptIn(Own::class) fun use() = own()\n}"
            .to_owned(),
    ] {
        assert_uses(&source);
    }
}

#[test]
fn a_file_annotation_covers_the_whole_file() {
    for (annotation, used) in [
        ("@file:OptIn(api.Marker::class)", "api()"),
        ("@file:api.Marker", "api()"),
        ("@file:OptIn(api.Other::class)", "«api()»"),
        ("@file:Suppress(\"UNUSED\")", "«api()»"),
    ] {
        let source = format!(
            "{annotation}\npackage app\nimport api.*\nval top = {used}\n\
             class C {{ fun use() = {used} }}\nfun use() {{ {used} }}"
        );
        Project::new(&[OPT_IN, API], &source).expect(KOptInUsageError);
    }
}

/// Every declaration around the use can opt in, and none beside it.
#[test]
fn an_opt_in_covers_what_its_declaration_holds() {
    assert_uses(
        "\
@OptIn(Marker::class) class C(val p: Int = api()) {
    val member = api()
    init { api() }
    inner class D { fun use() = api() }
    companion object { fun use() = api() }
}
@OptIn(Marker::class) object O { fun use() = api() }
@OptIn(Marker::class) interface I { fun use() = api() }
@OptIn(Marker::class) val top = api()
@OptIn(Marker::class) fun use(n: Int = api()) { run { api() } }
class E {
    @OptIn(Marker::class) fun covered() = api()
    fun beside() = «api()»
    @OptIn(Marker::class) constructor() { api() }
    constructor(n: Int) { «api()» }
    @OptIn(Marker::class) constructor(n: String) : this(api())
}
fun beside(n: Int = «api()») { «api()» }
",
    );
}

#[test]
fn an_opt_in_covers_one_statement_expression_or_local_declaration() {
    assert_uses(
        "\
fun take(a: Int, b: Int) {}
fun use(n: Int): Int {
    @OptIn(Marker::class) val covered = api()
    val beside = «api()»
    @OptIn(Marker::class) api()
    @OptIn(Marker::class) fun local() = api()
    fun besideLocal() = «api()»
    @OptIn(Marker::class) class L { fun use() = api() }
    take(@OptIn(Marker::class) api(), «api()»)
    run @OptIn(Marker::class) { api() }
    run { «api()» }
    if (n > 0) @OptIn(Marker::class) api() else «api()»
    val literal = object {
        @OptIn(Marker::class) fun use() = api()
        fun beside() = «api()»
    }
    @OptIn(Marker::class)
    return api()
}
",
    );
}

/// A use-site target limits an annotation on a property to the part it
/// targets, and one without a target covers them all.
#[test]
fn a_use_site_target_limits_an_opt_in_to_a_part_of_a_property() {
    for (target, value, getter, setter) in [
        ("", true, true, true),
        ("property:", true, true, true),
        ("get:", false, true, false),
        ("set:", false, false, true),
        ("setparam:", false, false, true),
        ("field:", false, false, false),
        ("delegate:", false, false, false),
    ] {
        let used = |covered: bool| if covered { "api()" } else { "«api()»" };
        assert_uses(&format!(
            "class C {{\n    @{target}OptIn(Marker::class)\n    var p: Int = {}\n        \
             get() = {}\n        set(v) {{ {} }}\n}}",
            used(value),
            used(getter),
            used(setter)
        ));
    }
}

#[test]
fn an_accessor_opts_in_for_itself() {
    assert_uses(
        "\
class C {
    var p: Int = «api()»
        @OptIn(Marker::class) get() = api()
        set(v) { «api()» }
}
",
    );
}

#[test]
fn a_property_delegate_is_covered_with_its_property() {
    let lazy = "class Lazy(val f: () -> Int) {\n    \
                operator fun getValue(a: Any?, p: Any?) = f()\n}\n";
    for (annotation, used) in [
        ("@OptIn(Marker::class)", "api()"),
        ("@get:OptIn(Marker::class)", "«api()»"),
        ("", "«api()»"),
    ] {
        assert_uses(&format!("{lazy}{annotation} val p by Lazy {{ {used} }}"));
    }
}

#[test]
fn a_constructor_parameter_covers_its_default_value() {
    for (annotation, used) in [
        ("@OptIn(Marker::class)", "api()"),
        ("@param:OptIn(Marker::class)", "api()"),
        ("@property:OptIn(Marker::class)", "api()"),
        ("@get:OptIn(Marker::class)", "«api()»"),
        ("@field:OptIn(Marker::class)", "«api()»"),
        ("", "«api()»"),
    ] {
        assert_uses(&format!(
            "class C({annotation} val a: Int = {used}, val b: Int = «api()»)"
        ));
    }
}

/// The primary constructor calls the superclass's, so its opt-in covers
/// the supertype list and nothing of the class body.
#[test]
fn a_primary_constructor_covers_the_superclass_call() {
    assert_uses(
        "\
open class Base(n: Int)
class C @OptIn(Marker::class) constructor(val p: Int = api()) : Base(api()) {
    val member = «api()»
}
class D @OptIn(Other::class) constructor() : Base(«api()»)
class E() : Base(«api()»)
",
    );
}

/// What one container accepts is remembered by its place, and not for
/// another container of the same kind.
#[test]
fn nested_containers_each_accept_their_own_marker() {
    assert_uses(
        "\
@OptIn(Marker::class) class C {
    @OptIn(Other::class) fun both() { api(); other(); api(); other() }
    fun one() { api(); «other()»; «other()» }
}
class D {
    @OptIn(Other::class) fun one() { «api()»; other() }
}
",
    );
}

/// The judgment follows an edit of the annotation, in this file or in the
/// one that declares the API.
#[test]
fn editing_an_opt_in_updates_the_report() {
    let source = |annotation: &str, used: &str| {
        format!("package app\nimport api.*\n{annotation} fun use() = {used}")
    };
    let mut project = Project::new(&[OPT_IN, API], &source("", "«api()»"));
    project.expect(KOptInUsageError);
    for (annotation, used) in [
        ("@OptIn(Marker::class)", "api()"),
        ("@OptIn(Other::class)", "«api()»"),
        ("@Marker", "api()"),
        ("", "«api()»"),
    ] {
        project.edit(&source(annotation, used));
        project.expect(KOptInUsageError);
    }
    project.edit_library(1, &API.replace("@Marker fun", "fun"));
    assert!(project.findings(KOptInUsageError).is_empty());
}
