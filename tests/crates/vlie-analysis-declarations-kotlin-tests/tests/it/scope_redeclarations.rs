// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which declarations of one file share a scope and a name: members, locals
//! and the declarations of a script. kotlinc 2.5.0 gives each verdict.

use vlie_analysis_declarations_kotlin::semantic::redeclaration::{
    KotlinClassifierRedeclarationCheck, KotlinConflictingOverloadsCheck, KotlinRedeclarationCheck,
};
use vlie_diagnostics::DiagnosticKind::{
    KClassifierRedeclaration as Classifier, KConflictingOverloads as Overload,
    KRedeclaration as Property,
};

use crate::marked::Fixture;

fn properties() -> Fixture {
    Fixture::new(|| Box::new(KotlinRedeclarationCheck))
}

fn classifiers() -> Fixture {
    Fixture::new(|| Box::new(KotlinClassifierRedeclarationCheck))
}

fn overloads() -> Fixture {
    Fixture::new(|| Box::new(KotlinConflictingOverloadsCheck))
}

// Properties

#[test]
fn every_property_of_a_scope_that_shares_a_name_is_reported() {
    for (source, name, count) in [
        ("class C { val «a» = 1; var «a» = 2 }", "a", 2),
        (
            "class C { val «a» = 1; val «a» = 2; val b = 1; val «a» = 3 }",
            "a",
            3,
        ),
        ("class C { private val «a» = 1; val «`a`» = 2 }", "a", 2),
        ("interface I { val «a»: Int; val «a»: String }", "a", 2),
        ("object O { val «a» = 1; val «a» = 2 }", "a", 2),
        ("enum class E { X; val «a» = 1; val «a» = 2 }", "a", 2),
        ("val o = object { val «a» = 1; val «a» = 2 }", "a", 2),
        ("fun f() { val «a» = 1; val «a» = 2 }", "a", 2),
        ("val f = { val «a» = 1; val «a» = 2 }", "a", 2),
        ("class C { init { val «a» = 1; val «a» = 2 } }", "a", 2),
        (
            "class C { val String.«a» get() = 1; val String.«a» get() = 2 }",
            "a",
            2,
        ),
        ("val «a» = 1\nval «a» = 2\nval «a» = 3", "a", 3),
    ] {
        properties().reports(source, &vec![(Property, &[name][..]); count]);
    }
}

#[test]
fn a_property_of_another_scope_may_have_the_same_name() {
    for source in [
        "val a = 1\nclass C { val a = 1; class D { val a = 1 }; companion object { val a = 1 } }",
        "fun f() { val a = 1; run { val a = 2 }; for (i in 1..2) { val a = 3 } }",
        "fun f() { if (true) { val a = 1 } else { val a = 2 } }",
        "fun f() { val a = 1 }\nfun g() { val a = 1 }",
        "fun f(a: Int) { val a = a }",
        "class C { val a = 1; val String.a get() = 1; val Int.a get() = 1 }",
        "class C { val String.a get() = 1; val String?.a get() = 1 }",
        "class C { val a = 1; fun a() {} }",
    ] {
        properties().silent(source);
    }
}

/// kotlinc gives no name to a local or a script property spelled `_`, and a
/// member is named by it.
#[test]
fn an_underscore_names_a_member_and_no_local() {
    properties().silent("fun f() { val _ = 1; val _ = 2; val `_` = 3 }");
    properties().reports(
        "fun f() { val _ = 1; val «`_`» = 2; val «`_`» = 3 }",
        &[(Property, &["_"]), (Property, &["_"])],
    );
    properties().reports(
        "class C { val «_» = 1; val «_» = 2; val «`_`» = 3 }",
        &[(Property, &["_"][..]); 3],
    );
    properties().script().silent("val _ = 1\nval _ = 2");
}

#[test]
fn a_primary_constructor_and_an_enum_class_declare_properties_too() {
    for source in [
        "class C(val «a»: Int) { val «a» = 1 }",
        "class C(val «a»: Int, private var «a»: Int)",
        "annotation class C(val «a»: Int, val «a»: String)",
        "class C(vararg val «a»: Int) { var «a» = 1 }",
        "enum class E { «a», «a» }",
        "enum class E { «a»; val «a» = 1 }",
    ] {
        properties().reports(source, &[(Property, &["a"][..]); 2]);
    }
    for source in [
        "class C(a: Int) { val a = 1 }",
        "class C(val a: Int) { class D(val a: Int) { companion object { val a = 1 } } }",
        "class C(val a: Int) { val Int.a get() = 1 }",
        "enum class E { a; companion object { val a = 1 } }",
        "enum class E { a; fun a() {} }",
    ] {
        properties().silent(source);
    }
}

// Properties and classifiers

#[test]
fn a_property_and_a_classifier_of_one_scope_cannot_share_a_name() {
    for source in [
        "class C { val «N» = 1; class «N» }",
        "class C { object «N»; var «N» = 1 }",
        "class C { private val «N» = 1; interface «`N`» }",
        "class C { val «N» = 1; inner class «N» }",
        "class C { val «N» = 1; companion object «N» }",
        "class C { companion object { val «N» = 1; class «N» } }",
        "class C(val «N»: Int) { class «N» }",
        "enum class E { «N»; class «N» }",
        "fun f() { val «N» = 1; class «N» }",
        "val f = { val «N» = 1; class «N» }",
    ] {
        properties().reports(source, &[(Property, &["N"][..]); 2]);
        classifiers().silent(&source.replace(['«', '»'], ""));
    }
}

#[test]
fn a_classifier_shares_its_name_with_an_extension_a_function_and_other_scopes() {
    for source in [
        "class C { val Int.N get() = 1; class N }",
        "class C { fun N(x: Int) {}; class N }",
        "class C { val N = 1; companion object { class N } }",
        "class C(N: Int) { class N }",
        "fun f(N: Int) { class N }",
        "fun f() { val N = 1; if (true) { class N } }",
        // The companion has no name of its own to report.
        "class C { companion object; class N }",
    ] {
        properties().silent(source);
    }
}

/// Two classifiers of one name are a K05002, and a property that stands beside
/// them is still a redeclaration.
#[test]
fn a_classifier_that_collides_with_another_is_not_reported_for_a_property_too() {
    let source = "class C { class N; object N; val «N» = 1 }";
    properties().reports(source, &[(Property, &["N"])]);
    classifiers().reports(
        "class C { class «N»; object «N»; val N = 1 }",
        &[(Classifier, &["N"][..]); 2],
    );
    properties().reports(
        "class C { class «N»; val «N» = 1; val «N» = 2 }",
        &[(Property, &["N"][..]); 3],
    );
}

#[test]
fn a_receiver_that_does_not_resolve_is_never_taken_for_another() {
    properties().silent("class C { val Missing.a get() = 1; val Missing.a get() = 1 }");
    properties()
        .malformed()
        .silent("class C { val = 1; val = 2 }");
}

#[test]
fn context_parameters_tell_two_member_properties_apart() {
    properties()
        .silent("class C { context(a: Int) val p get() = 1; context(a: String) val p get() = 1 }");
    properties().reports(
        "class C { context(a: Int) val «p» get() = 1; context(b: Int) val «p» get() = 1 }",
        &[(Property, &["p"]), (Property, &["p"])],
    );
    properties().silent(
        "class C { context(a: Missing) val p get() = 1; context(a: Missing) val p get() = 1 }",
    );
}

// Classifiers

#[test]
fn every_kind_of_nested_classifier_shares_one_name() {
    classifiers().reports(
        "class C { class «N»; interface «N»; object «N»; enum class «`N`» }",
        &[(Classifier, &["N"][..]); 4],
    );
    classifiers().reports(
        "fun f() { class «L»; class «L»(val x: Int) }",
        &[(Classifier, &["L"][..]); 2],
    );
    classifiers().reports(
        "class «T»\ntypealias «T» = Int",
        &[(Classifier, &["T"][..]); 2],
    );
}

#[test]
fn a_classifier_of_another_scope_may_have_the_same_name() {
    for source in [
        "class N { class N { class N } }",
        "class A { class N }\nclass B { class N }",
        "class C { class N; companion object { class N } }",
        "fun f() { class L }\nfun g() { class L }",
        // An object without a name is the `Companion`.
        "class C { companion object }\nclass D { companion object }",
    ] {
        classifiers().silent(source);
    }
}

// Scripts

/// Nothing outside a script is in its scope, and everything in it is in one.
#[test]
fn the_declarations_of_a_script_share_its_scope() {
    properties()
        .script()
        .with("Other.kt", "val a = 1")
        .reports("val «a» = 1\nval «a» = 2", &[(Property, &["a"][..]); 2]);
    classifiers().script().reports(
        "class «C»\ntypealias «C» = Int",
        &[(Classifier, &["C"][..]); 2],
    );
    overloads()
        .script()
        .reports("fun «f»() {}\nfun «f»() {}", &[(Overload, &["f"][..]); 2]);
    properties()
        .script()
        .with("Other.kt", "val a = 1\nclass C")
        .silent("val a = 1\nclass C");
}

/// The classes of a script are nested in its class, and its properties are
/// not: kotlinc compiles `val N = 1; class N`. A class in the script has no
/// such exception.
#[test]
fn a_property_and_a_class_of_a_script_can_share_a_name() {
    properties().script().silent("val N = 1\nclass N\nobject N");
    properties().script().reports(
        "val C = 1\nclass C { val «N» = 1; class «N» }",
        &[(Property, &["N"][..]); 2],
    );
}

/// The lambda and the script both start at the first character.
#[test]
fn a_lambda_at_the_start_of_a_script_is_a_scope_of_its_own() {
    properties().script().silent("{ val x = 1; x }\nval x = 2");
}

// Functions

#[test]
fn functions_conflict_in_every_scope_they_can_stand_in() {
    for (source, count) in [
        ("fun «f»() {}\nprivate fun «f»() {}\nfun «`f`»() {}", 3),
        ("class C { private fun «f»() {}; fun «f»() {} }", 2),
        ("interface I { fun «f»(); fun «f»() }", 2),
        ("enum class E { X; fun «f»() {}; fun «f»() {} }", 2),
        ("val o = object { fun «f»() {}; fun «f»() {} }", 2),
        ("fun g() { fun «f»() {}; fun «f»() {} }", 2),
    ] {
        overloads().reports(source, &vec![(Overload, &["f"][..]); count]);
    }
    for source in [
        "fun f() {}\nclass C { fun f() {}; companion object { fun f() {} } }",
        "fun g() { fun f() {}; if (true) { fun f() {} } }",
        "class C { fun f() {} }\nclass D { fun f() {} }",
        // The functions of an expression have no name.
        "val a = fun() {}\nval b = fun() {}",
    ] {
        overloads().silent(source);
    }
}

// Hidden declarations

/// A `@Deprecated` at the hidden level, by whatever name the annotation and
/// the level are written.
#[test]
fn a_hidden_member_gives_its_name_up() {
    for annotation in [
        "@Deprecated(\"\", level = DeprecationLevel.HIDDEN)",
        "@Deprecated(\"\", ReplaceWith(\"\"), DeprecationLevel.HIDDEN)",
        "@Deprecated(\"\", level = kotlin.DeprecationLevel.HIDDEN)",
        "@kotlin.Deprecated(\"\", level = DeprecationLevel.HIDDEN)",
        "@`Deprecated`(\"\", level = DeprecationLevel.`HIDDEN`)",
        "@[Suppress(\"\") Deprecated(\"\", level = DeprecationLevel.HIDDEN)]",
        "@Suppress(\"\") @Deprecated(\"\", level = DeprecationLevel.HIDDEN)",
        "@Deprecated(\"\", level = (DeprecationLevel.HIDDEN))",
        "@Deprecated(\"\", ReplaceWith(\"\"), ((DeprecationLevel.HIDDEN)))",
    ] {
        overloads().silent(&format!(
            "class C {{ {annotation} fun f() {{}}; fun f() {{}} }}"
        ));
        overloads().silent(&format!("{annotation} fun f() {{}}\nfun f() {{}}"));
        properties().silent(&format!("class C {{ {annotation} val a = 1; val a = 2 }}"));
        properties().silent(&format!("{annotation} val a = 1\nval a = 2"));
    }
    overloads().silent(
        "import kotlin.Deprecated as Gone
@Gone(\"\", level = DeprecationLevel.HIDDEN) fun f() {}
fun f() {}",
    );
}

#[test]
fn a_deprecated_member_that_is_not_hidden_keeps_its_name() {
    for annotation in [
        "@Deprecated(\"\")",
        "@Deprecated(\"HIDDEN\")",
        "@Deprecated(\"DeprecationLevel.HIDDEN\", level = DeprecationLevel.ERROR)",
        "@Deprecated(\"\", level = ((DeprecationLevel.ERROR)))",
        "@[Deprecated(\"\") Uses(DeprecationLevel.HIDDEN)]",
        "@Uses(DeprecationLevel.HIDDEN)",
    ] {
        let uses = "annotation class Uses(val level: DeprecationLevel)";
        overloads().with("Uses.kt", uses).reports(
            &format!("class C {{ {annotation} fun «f»() {{}}; fun «f»() {{}} }}"),
            &[(Overload, &["f"][..]); 2],
        );
        properties().with("Uses.kt", uses).reports(
            &format!("class C {{ {annotation} val «a» = 1; val «a» = 2 }}"),
            &[(Property, &["a"][..]); 2],
        );
    }
}

/// An import gives the entry, and the enum, other names. The entry is found
/// through it, and its text says nothing.
#[test]
fn the_level_is_the_entry_its_import_names() {
    for (import, level) in [
        ("kotlin.DeprecationLevel.HIDDEN as Gone", "Gone"),
        ("kotlin.DeprecationLevel.HIDDEN as Gone", "(Gone)"),
        ("kotlin.DeprecationLevel.HIDDEN", "HIDDEN"),
        ("kotlin.DeprecationLevel.*", "HIDDEN"),
        ("kotlin.DeprecationLevel as Level", "Level.HIDDEN"),
    ] {
        let hidden = format!("@Deprecated(\"\", level = {level})");
        overloads().silent(&format!(
            "import {import}\n{hidden} fun f() {{}}\nfun f() {{}}"
        ));
        properties().silent(&format!("import {import}\n{hidden} val a = 1\nval a = 2"));
    }
    for (import, level) in [
        ("kotlin.DeprecationLevel.ERROR as HIDDEN", "HIDDEN"),
        ("kotlin.DeprecationLevel.WARNING as Gone", "Gone"),
    ] {
        overloads().reports(
            &format!(
                "import {import}
@Deprecated(\"\", level = {level}) fun «f»() {{}}
fun «f»() {{}}"
            ),
            &[(Overload, &["f"][..]); 2],
        );
    }
}

#[test]
fn a_named_import_never_changes_a_qualified_deprecation_entry() {
    let imports = "import kotlin.DeprecationLevel.ERROR as HIDDEN\n\
        import kotlin.DeprecationLevel.HIDDEN as Gone\n";
    for level in [
        "DeprecationLevel.HIDDEN",
        "(kotlin.DeprecationLevel.HIDDEN)",
        "Gone",
    ] {
        let hidden = format!("@Deprecated(\"\", level = {level})");
        overloads().silent(&format!("{imports}{hidden} fun f() {{}}\nfun f() {{}}"));
        properties().silent(&format!("{imports}{hidden} val a = 1\nval a = 2"));
    }
    for level in ["HIDDEN", "DeprecationLevel.ERROR"] {
        let visible = format!("@Deprecated(\"\", level = {level})");
        overloads().reports(
            &format!("{imports}{visible} fun «f»() {{}}\nfun «f»() {{}}"),
            &[(Overload, &["f"][..]); 2],
        );
        properties().reports(
            &format!("{imports}{visible} val «a» = 1\nval «a» = 2"),
            &[(Property, &["a"][..]); 2],
        );
    }
}

/// An annotation of a property's own site or of an accessor hides the property
/// from the code that uses it, and not from its namesake.
#[test]
fn a_property_is_hidden_from_its_namesake_as_a_whole() {
    let level = "Deprecated(\"\", level = DeprecationLevel.HIDDEN)";
    properties().silent(&format!("class C {{ @all:{level} val a = 1; val a = 2 }}"));
    for site in ["property", "get"] {
        properties().reports(
            &format!("class C {{ @{site}:{level} val «a» = 1; val «a» = 2 }}"),
            &[(Property, &["a"][..]); 2],
        );
        properties().reports(
            &format!("@{site}:{level} val «a» = 1\nval «a» = 2"),
            &[(Property, &["a"][..]); 2],
        );
    }
    properties().reports(
        &format!("class C {{ val «a» = 1\n@{level} get\nval «a» = 2 }}"),
        &[(Property, &["a"][..]); 2],
    );
}

/// `source` with `#` standing for a `@Deprecated` at the hidden level.
fn with_hidden(source: &str) -> String {
    source.replace('#', "@Deprecated(\"\", level = DeprecationLevel.HIDDEN)")
}

/// A member that a class can override keeps its place in the table of its
/// class, so the two must both be final for one to give its name up.
#[test]
fn a_hidden_member_that_can_be_overridden_keeps_its_name() {
    for source in [
        "open class C { # open fun «f»() {}; open fun «f»() {} }",
        "open class C { # fun «f»() {}; open fun «f»() {} }",
        "open class C { # open fun «f»() {}; fun «f»() {} }",
        "abstract class C { # abstract fun «f»(); abstract fun «f»() }",
        "sealed class C { # open fun «f»() {}; open fun «f»() {} }",
        "interface C { # fun «f»() {}; fun «f»() {} }",
        "enum class C { X; # open fun «f»() {}; open fun «f»() {} }",
        "open class B { open fun f() {} }
open class C : B() { # override fun «f»() {}; override fun «f»() {} }",
    ] {
        overloads().reports(&with_hidden(source), &[(Overload, &["f"][..]); 2]);
    }
    for source in [
        "interface C { # val «a»: Int; val «a»: Int }",
        "open class C { # open val «a» get() = 1; open val «a» get() = 1 }",
        "open class C(# open val «a»: Int) { val «a» = 1 }",
    ] {
        properties().reports(&with_hidden(source), &[(Property, &["a"][..]); 2]);
    }
}

/// Each row is a kind of class. Its columns are the modifiers of a hidden
/// member, and under each those of the member it stands beside. kotlinc 2.5.0
/// reports both members where a row has an `x`.
#[test]
fn a_hidden_member_and_its_twin_are_judged_by_both_modifiers_and_the_class() {
    const MODIFIERS: [&str; 4] = ["", "open ", "final ", "private "];
    let rows = [
        ("class C {", ".... .... .... ...."),
        ("open class C {", ".x.. xxxx .x.. .x.."),
        ("abstract class C {", ".x.. xxxx .x.. .x.."),
        ("sealed class C {", ".x.. xxxx .x.. .x.."),
        ("interface C {", "xxxx xxxx xx.. xx.."),
        ("enum class C { E;", ".x.. xxxx .x.. .x.."),
        ("object C {", ".... .... .... ...."),
    ];
    for (class, verdicts) in rows {
        let text: String = MODIFIERS
            .iter()
            .flat_map(|hidden| MODIFIERS.iter().map(move |other| (hidden, other)))
            .map(|(hidden, other)| {
                with_hidden(&format!(
                    "{class} # {hidden}fun f() {{}}; {other}fun f() {{}} }}\n"
                ))
            })
            .collect();
        let mut expected = Vec::new();
        for (line, verdict) in verdicts.replace(' ', "").chars().enumerate() {
            if verdict == 'x' {
                expected.extend([(line, Overload, "f"); 2]);
            }
        }
        assert_eq!(overloads().kinds(&text), expected, "{class}");
    }
}

#[test]
fn a_hidden_member_that_nothing_can_override_gives_its_name_up() {
    for source in [
        "open class C { # fun f() {}; fun f() {} }",
        "open class C { # private fun f() {}; private fun f() {} }",
        "class C { # open fun f() {}; open fun f() {} }",
        "object C { # open fun f() {}; open fun f() {} }",
        "val o = object { # open fun f() {}; open fun f() {} }",
        "interface C { # private fun f() {}; private fun f() {} }",
        "enum class C { X; # fun f() {}; fun f() {} }",
        "open class B { open fun f() {} }
class C : B() { # override fun f() {}; override fun f() {} }",
        "open class B { open fun f() {} }
open class C : B() { # final override fun f() {}; final override fun f() {} }",
        "fun g() { class C { # fun f() {}; fun f() {} } }",
    ] {
        overloads().silent(&with_hidden(source));
    }
    properties().silent(&with_hidden("open class C { # val a = 1; val a = 2 }"));
    properties().silent(&with_hidden("class C(# val a: Int) { val a = 1 }"));
}

/// kotlinc reads no deprecation of a declaration inside a body.
#[test]
fn a_hidden_local_keeps_its_name() {
    overloads().reports(
        &with_hidden("fun g() { # fun «f»() {}; fun «f»() {} }"),
        &[(Overload, &["f"][..]); 2],
    );
    properties().reports(
        &with_hidden("fun g() { # val «a» = 1; val «a» = 2 }"),
        &[(Property, &["a"][..]); 2],
    );
}

/// A classifier takes the name of a property from every code, hidden or not.
#[test]
fn a_hidden_property_collides_with_a_classifier() {
    properties().reports(
        &with_hidden("class C { # val «N» = 1; class «N» }"),
        &[(Property, &["N"][..]); 2],
    );
}

/// The API version of the file says whether a `hiddenSince` has come.
#[test]
fn a_declaration_is_hidden_from_the_version_its_annotation_states() {
    let source = "@Deprecated(\"\") @DeprecatedSinceKotlin(hiddenSince = \"2.4\") fun «f»() {}
fun «f»() {}";
    let at = |version| {
        let overloads = overloads().flag("-language-version").flag("2.5");
        overloads.flag("-api-version").flag(version)
    };
    at("2.3").reports(source, &[(Overload, &["f"][..]); 2]);
    for version in ["2.4", "2.5"] {
        at(version).silent(&source.replace(['«', '»'], ""));
    }
    at("2.5").reports(
        &source.replace("hiddenSince", "errorSince"),
        &[(Overload, &["f"][..]); 2],
    );
}

#[test]
fn the_declarations_beside_a_hidden_one_still_collide() {
    let hidden = "@Deprecated(\"\", level = DeprecationLevel.HIDDEN)";
    overloads().reports(
        &format!("{hidden} fun f() {{}}\nfun «f»() {{}}\nfun «f»() {{}}"),
        &[(Overload, &["f"][..]); 2],
    );
    overloads().silent(&format!("{hidden} fun f() {{}}\n{hidden} fun f() {{}}"));
}

/// The package's own `Deprecated` comes before Kotlin's.
#[test]
fn an_annotation_of_the_same_name_hides_nothing() {
    overloads()
        .with(
            "Own.kt",
            "package p\nannotation class Deprecated(val m: String, val level: DeprecationLevel)",
        )
        .reports(
            "package p
@Deprecated(\"\", level = DeprecationLevel.HIDDEN) fun «f»() {}
fun «f»() {}",
            &[(Overload, &["f"][..]); 2],
        );
}

#[test]
fn a_hidden_classifier_keeps_its_name() {
    classifiers().reports(
        "class C {
    @Deprecated(\"\", level = DeprecationLevel.HIDDEN) class «N»
    class «N»
}",
        &[(Classifier, &["N"][..]); 2],
    );
}
