// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The order in which a Kotlin name looks through the scopes around it, and
//! what a qualified name, an import and a value make of it. kotlinc 2.4.20
//! gives every answer here.

use std::sync::Arc;

use parking_lot::Mutex;
use vlie_declaration_index::declaration_resolver::class_named;
use vlie_declaration_index::{ClassViewKey, TypeParameterScope};
use vlie_declarations_kotlin::{
    ClassifierLookup, ClassifierScope, companion_classifier_scope,
    lookup_kotlin_inherited_classifier, resolve_kotlin_classifier_with_imports,
    star_imported_classifier, value_of_ambiguous_classifier,
};
use vlie_item_tree::Name;
use vlie_item_tree::queries::file_header;
use vlie_salsa::{FileId, TestDb};

use crate::alias_support::{World, file_scope, split_name, type_ref};

const CLASS_SCOPES: &str = r"package p
class T { class InT }
class N { class InN }
class Comp
class SupComp
class InI
class Outside
open class Sup {
    class Own
    class Comp
    class Far
    typealias AX = Int
    companion object { class SupComp }
}
open class Mid : Sup() {
    class Comp
    class MidN { class Y; typealias YA = Int }
}
interface I { class InI }
class Box<T, N> : Mid(), I {
    class N { class InNested }
    class Own
    companion object { class Comp; class Only }
    inner class In<U> { inner class Deeper }
    class Nest<V>
    object O
}
enum class E { A { }; class K }
";

/// Inside a class the type parameters come first, then the classifiers the
/// class declares, those of its companion object, and those it inherits from
/// the nearest superclass. An interface and the companion object of a
/// superclass pass none on.
#[test]
fn a_class_body_looks_from_its_parameters_out_to_its_superclasses() {
    let world = World::new(&[("p/Use.kt", CLASS_SCOPES)]);
    world.at("p/Use.kt", "p:Box").assert_names(&[
        ("T", "parameter 0 of p:Box"),
        ("N", "parameter 1 of p:Box"),
        ("Own", "p:Box.Own"),
        ("Comp", "p:Box.Companion.Comp"),
        ("Only", "p:Box.Companion.Only"),
        ("Far", "p:Sup.Far"),
        ("MidN", "p:Mid.MidN"),
        ("AX", "alias p:Sup.AX"),
        ("SupComp", "p:SupComp"),
        ("InI", "p:InI"),
        ("Outside", "p:Outside"),
        ("Nowhere", "unresolved"),
    ]);
}

/// A type parameter reaches the code of an `inner` class and stops at any other
/// class, whose names go on to the classifiers outside.
#[test]
fn type_parameters_stop_at_a_class_that_is_not_inner() {
    let world = World::new(&[("p/Use.kt", CLASS_SCOPES)]);
    for (around, table) in [
        (
            "p:Box.In",
            [
                ("U", "parameter 0 of p:Box.In"),
                ("T", "parameter 0 of p:Box"),
                ("N", "parameter 1 of p:Box"),
            ],
        ),
        (
            "p:Box.In.Deeper",
            [
                ("U", "parameter 0 of p:Box.In"),
                ("T", "parameter 0 of p:Box"),
                ("N", "parameter 1 of p:Box"),
            ],
        ),
        (
            "p:Box.Nest",
            [
                ("V", "parameter 0 of p:Box.Nest"),
                ("T", "p:T"),
                ("N", "p:Box.N"),
            ],
        ),
        (
            "p:Box.O",
            [("T", "p:T"), ("N", "p:Box.N"), ("U", "unresolved")],
        ),
        (
            "p:Box.Companion",
            [
                ("T", "p:T"),
                ("N", "p:Box.N"),
                ("Comp", "p:Box.Companion.Comp"),
            ],
        ),
    ] {
        let site = world.at("p/Use.kt", around);
        for (written, expected) in table {
            assert_eq!(site.lookup(written), expected, "`{written}` in {around}");
        }
    }
}

/// A type parameter qualifies nothing. The name before a dot is looked up
/// without it, and a class that lacks the rest of the name leaves it to the next
/// scope.
#[test]
fn a_qualifier_passes_type_parameters_and_classes_without_the_member() {
    let world = World::new(&[("p/Use.kt", CLASS_SCOPES)]);
    world.at("p/Use.kt", "p:Box").assert_names(&[
        ("T.InT", "p:T.InT"),
        ("N.InNested", "p:Box.N.InNested"),
        ("N.InN", "p:N.InN"),
        ("N.Nowhere", "unresolved"),
        ("MidN.Y", "p:Mid.MidN.Y"),
        ("MidN.YA", "alias p:Mid.MidN.YA"),
        ("AX.Y", "unresolved"),
        ("p.Box.Own", "p:Box.Own"),
    ]);
    world
        .at("p/Use.kt", "p:E")
        .assert_names(&[("K", "p:E.K"), ("E.K", "p:E.K")]);
}

/// The parameters of the declaration itself come before every scope, for a
/// simple name alone.
#[test]
fn own_type_parameters_come_first() {
    let world = World::new(&[("p/Use.kt", CLASS_SCOPES)]);
    let site = world
        .at("p/Use.kt", "p:Box")
        .with_parameters(&["Own", "T", "Own"]);
    site.assert_names(&[
        ("Own", "own parameter 0"),
        ("T", "own parameter 1"),
        ("N", "parameter 1 of p:Box"),
        ("T.InT", "p:T.InT"),
    ]);
}

/// A name in the header of a class sees the class's parameters, and neither its
/// members nor, in the header of a companion object, the companion's own.
#[test]
fn a_class_header_sees_no_member_of_the_class() {
    let world = World::new(&[(
        "p/Use.kt",
        r"package p
class In
class Comp
open class Arg<X>
class Outer<T> : Arg<In>() {
    class In
    class Nested<V> : Arg<In>()
    inner class Inner : Arg<T>()
    companion object : Arg<Comp>() { class Comp }
}
",
    )]);
    let header = |class| world.at_header("p/Use.kt", class);
    header("p:Outer").assert_names(&[("In", "p:In"), ("Comp", "p:Comp")]);
    header("p:Outer.Nested").assert_names(&[
        ("In", "p:Outer.In"),
        ("Comp", "p:Outer.Companion.Comp"),
        ("T", "unresolved"),
    ]);
    header("p:Outer.Inner").assert_names(&[("In", "p:Outer.In"), ("T", "parameter 0 of p:Outer")]);
    header("p:Outer.Companion").assert_names(&[
        ("In", "p:Outer.In"),
        ("Comp", "p:Comp"),
        ("T", "unresolved"),
    ]);
}

/// [`companion_classifier_scope`] is the companion object, where the name isn't
/// in the companion's own header.
#[test]
fn the_companion_scope_leaves_out_the_header_of_the_companion() {
    let world = World::new(&[(
        "p/Use.kt",
        "package p\nclass With { companion object Named; class In }\nclass Without { object Plain }\n",
    )]);
    let view = ClassViewKey::of_file(world.db(), world.file("p/Use.kt"));
    let class = |path| world.class("p/Use.kt", path);
    let companion = class("p:With.Named");
    for (owner, header, expected) in [
        (class("p:With"), None, Some(companion)),
        (class("p:With"), Some(class("p:With.In")), Some(companion)),
        (class("p:With"), Some(companion), None),
        (class("p:Without"), None, None),
    ] {
        assert_eq!(
            companion_classifier_scope(world.db(), view, owner, header),
            expected,
            "{} with the header {header:?}",
            world.class_text(owner)
        );
    }
}

/// [`lookup_kotlin_inherited_classifier`] asks the superclasses alone, the
/// nearest first.
#[test]
fn the_inherited_lookup_skips_the_class_itself() {
    let world = World::new(&[("p/Use.kt", CLASS_SCOPES)]);
    let file = world.file("p/Use.kt");
    let inherited = |class: &str, name: &str| {
        let site = world.at("p/Use.kt", class);
        lookup_kotlin_inherited_classifier(
            world.db(),
            site.scope(),
            world.class("p/Use.kt", class),
            name,
        )
        .map_or_else(|| "nothing".to_owned(), |found| world.text(file, found))
    };
    for (class, name, expected) in [
        ("p:Box", "Own", "p:Sup.Own"),
        ("p:Box", "Comp", "p:Mid.Comp"),
        ("p:Box", "AX", "alias p:Sup.AX"),
        ("p:Box", "Only", "nothing"),
        ("p:Box", "InI", "nothing"),
        ("p:Box", "T", "nothing"),
        ("p:Box", "Outside", "nothing"),
        ("p:Sup", "Own", "nothing"),
    ] {
        assert_eq!(inherited(class, name), expected, "`{name}` from {class}");
    }
}

/// An inherited hidden declaration answers only after the other superclasses.
#[test]
fn the_inherited_lookup_ranks_hidden_declarations_last() {
    let world = World::new(&[(
        "p/Use.kt",
        r#"package p
open class Top { class Both; private class Closed }
open class Near : Top() {
    @Deprecated("", level = DeprecationLevel.HIDDEN) class Both
    @Deprecated("", level = DeprecationLevel.HIDDEN) class Only
}
class Leaf : Near()
"#,
    )]);
    let site = world.at("p/Use.kt", "p:Leaf");
    let leaf = world.class("p/Use.kt", "p:Leaf");
    for (name, expected) in [
        ("Both", Some("p:Top.Both")),
        ("Only", Some("p:Near.Only")),
        ("Closed", None),
    ] {
        let found = lookup_kotlin_inherited_classifier(world.db(), site.scope(), leaf, name);
        assert_eq!(
            found.map(|found| world.text(site.file, found)).as_deref(),
            expected,
            "`{name}`"
        );
    }
}

/// The scopes of a file: named imports, the package, the named default imports,
/// star imports, and the default packages.
#[test]
fn a_file_looks_from_named_imports_out_to_the_default_packages() {
    let world = World::new(&[
        ("exp/Exp.kt", "package exp\nclass Plain\nclass Own\n"),
        (
            "star/Star.kt",
            "package star\nclass Plain\nclass Own\nclass Int\nclass String\nclass Runnable\n\
             class StringBuilder\nclass Starred\n",
        ),
        (
            "own/Own.kt",
            "package own\nclass Plain\nclass Own\nclass Int\n",
        ),
        (
            "own/Use.kt",
            "package own\nimport exp.Plain\nimport star.*\n",
        ),
        (
            "text/Builder.kt",
            "package kotlin.text\nclass StringBuilder\nclass Regex\n",
        ),
        (
            "java/lang/Regex.java",
            "package java.lang;\npublic class Regex {}\n",
        ),
        (
            "java/lang/Thread.java",
            "package java.lang;\npublic class Thread {}\n",
        ),
    ]);
    world.at("own/Use.kt", "").assert_names(&[
        ("Plain", "exp:Plain"),
        ("Own", "own:Own"),
        ("Int", "own:Int"),
        // `String` is a default import by name, `StringBuilder` is not.
        ("String", "kotlin:String"),
        ("StringBuilder", "star:StringBuilder"),
        ("Starred", "star:Starred"),
        // Every default package of Kotlin goes before `java.lang`.
        ("Regex", "kotlin.text:Regex"),
        ("Thread", "java.lang:Thread"),
        ("Long", "kotlin:Long"),
        ("Map", "kotlin.collections:Map"),
        ("Nowhere", "unresolved"),
    ]);
}

/// A named import that renames a declaration takes it out of every other scope
/// of the file, under its old name alone.
#[test]
fn a_renamed_declaration_loses_its_old_name() {
    let world = World::new(&[
        (
            "exp/Exp.kt",
            "package exp\nclass Gone\nclass Kept\nclass Twice\nobject Ob { class In }\n\
             typealias GoneA = Int\n",
        ),
        (
            "use/Use.kt",
            "package use\nimport exp.Gone as New\nimport exp.GoneA as NewA\n\
             import exp.Twice as Other\nimport exp.Twice\nimport exp.*\n\
             import use.Own as Mine\nimport kotlin.String as Text\nimport kotlin.Long as Wide\n\
             class Own\n",
        ),
    ]);
    world.at("use/Use.kt", "").assert_names(&[
        ("New", "exp:Gone"),
        ("Gone", "unresolved"),
        ("NewA", "alias exp:GoneA"),
        ("GoneA", "unresolved"),
        ("Kept", "exp:Kept"),
        ("Other", "exp:Twice"),
        ("Twice", "exp:Twice"),
        ("Mine", "use:Own"),
        ("Own", "unresolved"),
        ("Text", "kotlin:String"),
        ("String", "unresolved"),
        ("Long", "unresolved"),
        ("Gone.In", "unresolved"),
        ("exp.Gone", "exp:Gone"),
    ]);
}

/// Imports reach the classifiers a class declares itself, not those of its
/// companion object and not the inherited ones.
#[test]
fn an_import_of_a_class_member_needs_the_declaring_class() {
    let world = World::new(&[
        (
            "c/C.kt",
            r"package c
class Out {
    class In
    typealias InA = Int
    class Deep { class D }
    companion object { class Cm }
}
open class Base { class Nested; typealias NestedA = Int }
class Sub : Base() { class Own }
enum class En { ENTRY; class InEn }
",
        ),
        (
            "j/J.java",
            "package j;\npublic class J { public static class N {} }\n",
        ),
        ("j/S.java", "package j;\npublic class S extends J {}\n"),
        (
            "use/Named.kt",
            "package use\nimport c.Out.In\nimport c.Out.InA\nimport c.Out.In as Renamed\n\
             import c.Out.Deep.D\nimport c.Out.Cm\nimport c.Sub.Nested\nimport c.Sub.NestedA\n\
             import j.S.N\nimport c.Missing\nimport c.Out.Missing2\n",
        ),
        (
            "use/Star.kt",
            "package use\nimport c.Out.*\nimport c.Sub.*\nimport c.En.*\nimport j.S.*\n",
        ),
        (
            "use/Base.kt",
            "package use\nimport c.Base.*\nimport j.J.*\n",
        ),
    ]);
    world.at("use/Named.kt", "").assert_names(&[
        ("In", "c:Out.In"),
        ("InA", "alias c:Out.InA"),
        ("Renamed", "c:Out.In"),
        ("D", "c:Out.Deep.D"),
        ("Cm", "unresolved"),
        ("Nested", "unresolved"),
        ("NestedA", "unresolved"),
        ("N", "unresolved"),
        ("Missing", "unresolved"),
        ("Missing2", "unresolved"),
    ]);
    world.at("use/Star.kt", "").assert_names(&[
        ("In", "c:Out.In"),
        ("InA", "alias c:Out.InA"),
        ("Deep.D", "c:Out.Deep.D"),
        ("D", "unresolved"),
        ("Cm", "unresolved"),
        ("Own", "c:Sub.Own"),
        ("Nested", "unresolved"),
        ("NestedA", "unresolved"),
        ("InEn", "c:En.InEn"),
        ("ENTRY", "unresolved"),
        ("N", "unresolved"),
    ]);
    world.at("use/Base.kt", "").assert_names(&[
        ("Nested", "c:Base.Nested"),
        ("NestedA", "alias c:Base.NestedA"),
        ("N", "j:J.N"),
    ]);
}

/// A subclass passes no inherited classifier on through its name, in Kotlin and
/// in Java alike, though its own code sees them.
#[test]
fn a_qualifier_gives_only_the_classifiers_it_declares() {
    let world = World::new(&[
        (
            "p/Use.kt",
            r"package p
open class Base { class Nested; typealias BA = Int; companion object { class InComp } }
interface Face { class InFace }
open class Sub : Base(), Face { class Own }
class Leaf : Sub()
class JLeaf : j.S()
",
        ),
        (
            "j/J.java",
            "package j;\npublic class J { public static class N {} }\n",
        ),
        ("j/S.java", "package j;\npublic class S extends J {}\n"),
    ]);
    world.at("p/Use.kt", "p:Leaf").assert_names(&[
        ("Nested", "p:Base.Nested"),
        ("BA", "alias p:Base.BA"),
        ("Own", "p:Sub.Own"),
        ("Sub.Own", "p:Sub.Own"),
        ("Sub.Nested", "unresolved"),
        ("Sub.BA", "unresolved"),
        ("Sub.InFace", "unresolved"),
        ("p.Sub.Nested", "unresolved"),
        ("Base.InComp", "unresolved"),
        ("Base.Companion.InComp", "p:Base.Companion.InComp"),
        ("Face.InFace", "p:Face.InFace"),
        ("j.J.N", "j:J.N"),
        ("j.S.N", "unresolved"),
    ]);
    world
        .at("p/Use.kt", "p:JLeaf")
        .assert_names(&[("N", "j:J.N")]);
}

/// Java reaches an inherited member class through the subclass (JLS 6.5.5.2), of
/// a Java and of a Kotlin class alike, and by its simple name inside one. Kotlin
/// sees it by the simple name alone.
#[test]
fn java_names_an_inherited_class_through_the_subclass() {
    let world = World::new(&[
        (
            "p/Base.kt",
            "package p\nopen class Base { class Nested }\nopen class Sub : Base()\n\
             class Leaf : Sub()\n",
        ),
        (
            "p/JBase.java",
            "package p;\npublic class JBase { public static class JNested {} }\n",
        ),
        (
            "p/JSub.java",
            "package p;\npublic class JSub extends JBase {}\n",
        ),
        (
            "p/Use.java",
            "package p;\nclass Use extends JSub {}\nclass KUse extends Sub {}\n",
        ),
        ("p/KSub.kt", "package p\nclass KSub : JSub()\n"),
    ]);
    for (file, around, name, expected) in [
        ("p/Use.java", "", "JSub.JNested", Some("p:JBase.JNested")),
        ("p/Use.java", "", "Sub.Nested", Some("p:Base.Nested")),
        ("p/Use.java", "p:Use", "JNested", Some("p:JBase.JNested")),
        ("p/Use.java", "p:KUse", "Nested", Some("p:Base.Nested")),
        ("p/Base.kt", "p:Leaf", "Nested", Some("p:Base.Nested")),
        ("p/KSub.kt", "p:KSub", "JNested", Some("p:JBase.JNested")),
        ("p/Base.kt", "p:Leaf", "Missing", None),
    ] {
        let site = world.at(file, around);
        let found = class_named(world.db(), site.type_scope(), &type_ref(name, vec![]));
        assert_eq!(
            found.map(|class| world.class_text(class)).as_deref(),
            expected,
            "`{name}` in {around:?} of {file}"
        );
    }
}

/// The class that a written Kotlin type names is the one this lookup finds: both
/// follow one order of scopes.
#[test]
fn a_written_type_names_the_class_that_the_lookup_finds() {
    let world = World::new(&[
        (
            "p/Use.kt",
            r#"package p
import star.*
class T { class InT }
class N { class InN }
open class Base {
    class Nested
    @Deprecated("", level = DeprecationLevel.HIDDEN) class Hid
}
interface Face { class InFace }
class InFace
open class Sub : Base()
class Box<T, N> : Base(), Face { class N; class Nest }
"#,
        ),
        ("star/Star.kt", "package star\nclass Hid\n"),
    ]);
    let site = world.at("p/Use.kt", "p:Box");
    for (name, expected) in [
        ("T", None),
        ("T.InT", Some("p:T.InT")),
        ("N.InN", Some("p:N.InN")),
        ("Nested", Some("p:Base.Nested")),
        ("Sub.Nested", None),
        ("p.Sub.Nested", None),
        ("InFace", Some("p:InFace")),
        ("Box.InFace", None),
        ("Hid", Some("star:Hid")),
    ] {
        let named = class_named(world.db(), site.type_scope(), &type_ref(name, vec![]));
        for (found, by) in [(named, "type"), (site.found(name).as_class(), "lookup")] {
            assert_eq!(
                found.map(|class| world.class_text(class)).as_deref(),
                expected,
                "`{name}` by the {by}"
            );
        }
    }
}

/// A fully qualified name takes the longest prefix that is a package with the
/// rest of the name in it, and a shorter one where that has none.
#[test]
fn a_qualified_name_tries_the_longest_package_first() {
    let world = World::new(&[
        (
            "a/Foo.kt",
            "package lib\nclass Foo { class N; class Deep { class D; class D2 } }\n\
             class Foo2 { class N { class M } }\n",
        ),
        (
            "b/Foo.kt",
            "package lib.Foo\nclass N\nclass Deep { class D }\ntypealias Al = Int\n",
        ),
        ("use/Use.kt", "package use\n"),
        (
            "use/Imports.kt",
            "package use\nimport lib.Foo.N\nimport lib.Foo.Deep.D\n",
        ),
    ]);
    let site = world.at("use/Use.kt", "");
    site.assert_names(&[
        ("lib.Foo", "lib:Foo"),
        ("lib.Foo.N", "lib.Foo:N"),
        ("lib.Foo.Al", "alias lib.Foo:Al"),
        ("lib.Foo.Deep.D", "lib.Foo:Deep.D"),
        ("lib.Foo.Deep.D2", "lib:Foo.Deep.D2"),
        ("lib.Foo2.N.M", "lib:Foo2.N.M"),
        ("lib.Foo2.N.Nowhere", "unresolved"),
        ("lib.Nowhere.N", "unresolved"),
        ("lib", "unresolved"),
    ]);
    world
        .at("use/Imports.kt", "")
        .assert_names(&[("N", "lib.Foo:N"), ("D", "lib.Foo:Deep.D")]);
}

/// A class in scope goes before the package of its name, and a class of the
/// root package answers without a qualifier.
#[test]
fn a_scoped_class_goes_before_a_package_of_its_name() {
    let world = World::new(&[
        ("root.kt", "class Root { class In }\n"),
        ("x/X.kt", "package x\nclass In\nclass Other\n"),
        ("p/Use.kt", "package p\nclass x { class In }\n"),
        ("q.kt", "import x.In as XIn\n"),
    ]);
    world.at("p/Use.kt", "").assert_names(&[
        ("x.In", "p:x.In"),
        ("x.Other", "x:Other"),
        ("Root", "unresolved"),
        ("Root.In", ":Root.In"),
    ]);
    world.at("q.kt", "").assert_names(&[
        ("Root", ":Root"),
        ("Root.In", ":Root.In"),
        ("XIn", "x:In"),
    ]);
}

/// Several classifiers of one scope are ambiguous, and nothing further out
/// answers for them. The same classifier twice is one.
#[test]
fn several_classifiers_of_one_scope_are_ambiguous() {
    let world = World::new(&[
        (
            "a/A.kt",
            "package a\nclass C { class OnlyA; class Both }\ntypealias T = Int\nclass Mixed\n",
        ),
        (
            "b/B.kt",
            "package b\nclass C { class OnlyB; class Both }\ntypealias T = Int\ntypealias Mixed = Int\n",
        ),
        ("p/Own.kt", "package p\nclass C\nclass T\nclass Mixed\n"),
        (
            "p/Named.kt",
            "package p\nimport a.C\nimport b.C\nimport a.T\nimport b.T\nimport a.Mixed\nimport b.Mixed\n",
        ),
        ("s/Star.kt", "package s\nimport a.*\nimport b.*\n"),
        (
            "s/Same.kt",
            "package s\nimport a.C\nimport a.C\nimport a.T\nimport a.T\n",
        ),
    ]);
    for file in ["p/Named.kt", "s/Star.kt"] {
        world.at(file, "").assert_names(&[
            ("C", "ambiguous"),
            ("T", "ambiguous"),
            ("Mixed", "ambiguous"),
            ("C.OnlyA", "a:C.OnlyA"),
            ("C.OnlyB", "b:C.OnlyB"),
            ("C.Both", "ambiguous"),
            ("C.Neither", "unresolved"),
        ]);
    }
    world
        .at("s/Same.kt", "")
        .assert_names(&[("C", "a:C"), ("T", "alias a:T")]);
}

/// The library declares an annotation class such as `kotlin.jvm.Throws` and
/// repeats it as the typealias `kotlin.Throws`. Beside its class the typealias
/// doesn't count.
#[test]
fn a_repeated_annotation_of_the_standard_library_is_its_class() {
    let Some(stdlib) = vlie_binary_archives::detect_kotlin_stdlib() else {
        vlie_test_support::lacks("the Kotlin standard library", false);
        return;
    };
    let mut db = TestDb::new();
    let jars = Arc::from([vlie_salsa::JarEntry::new(stdlib, [0; 16])]);
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(classpath);
    let world = World::in_db(
        db,
        &[
            (
                "own/Own.kt",
                "package own\nannotation class Throws\nannotation class Other\n",
            ),
            (
                "p/Stars.kt",
                "package p\nimport kotlin.*\nimport kotlin.jvm.*\n",
            ),
            (
                "p/Named.kt",
                "package p\nimport kotlin.Throws\nimport kotlin.jvm.Throws\n",
            ),
            (
                "p/Mine.kt",
                "package p\nimport own.*\nimport kotlin.jvm.*\n",
            ),
        ],
    );
    for (file, expected) in [
        ("p/Stars.kt", "kotlin.jvm:Throws"),
        ("p/Named.kt", "kotlin.jvm:Throws"),
        // A class of the same name outside the library is no such repetition.
        ("p/Mine.kt", "ambiguous"),
    ] {
        assert_eq!(world.at(file, "").lookup("Throws"), expected, "{file}");
    }
}

/// [`star_imported_classifier`] reads the star imports that the file writes,
/// whatever its nearer scopes declare.
#[test]
fn the_star_imports_alone_answer_for_a_star_imported_name() {
    let world = World::new(&[
        (
            "a/A.kt",
            "package a\nclass Own\nclass Both\nclass Named\nprivate class Closed\n\
             private class Shut\n@Deprecated(\"\", level = DeprecationLevel.HIDDEN) class Hid\n\
             class Renamed\n",
        ),
        ("b/B.kt", "package b\nclass Both\nclass Shut\nclass Hid\n"),
        (
            "p/Use.kt",
            "package p\nimport a.*\nimport b.*\nimport a.Named\nimport a.Renamed as R\nclass Own\n",
        ),
        ("p/None.kt", "package p\n"),
    ]);
    let file = world.file("p/Use.kt");
    for (name, expected) in [
        ("Own", "a:Own"),
        ("Named", "a:Named"),
        ("Both", "ambiguous"),
        ("Shut", "b:Shut"),
        ("Hid", "b:Hid"),
        ("Closed", "a:Closed"),
        ("Renamed", "unresolved"),
        ("R", "unresolved"),
        ("String", "unresolved"),
    ] {
        let found = star_imported_classifier(world.db(), file, name);
        assert_eq!(world.text(file, found), expected, "`{name}`");
    }
    for (file, case) in [
        (world.file("p/None.kt"), "a file without star imports"),
        (FileId::new(999), "a file the workspace doesn't have"),
    ] {
        assert_eq!(
            star_imported_classifier(world.db(), file, "Both"),
            ClassifierLookup::Unresolved,
            "{case}"
        );
    }
}

/// An ambiguous name reads as a value where one of its classes alone has one:
/// an object, or a class with a companion object, also through a typealias.
#[test]
fn an_ambiguous_name_is_the_value_of_its_only_object() {
    let world = World::new(&[
        (
            "a/A.kt",
            "package a\nobject Ob\nclass Comp { companion object }\nclass None\nobject Two\n\
             typealias Al = Ob\ntypealias Fn = () -> Int\nobject Single\n",
        ),
        (
            "b/B.kt",
            "package b\nclass Ob\nclass Comp\nclass None\nobject Two\nclass Al\nobject Fn\n",
        ),
        ("p/Use.kt", "package p\nimport a.*\nimport b.*\n"),
    ]);
    let file = world.file("p/Use.kt");
    for (name, expected) in [
        ("Ob", Some("a:Ob")),
        ("Comp", Some("a:Comp")),
        ("Al", Some("a:Ob")),
        ("Fn", Some("b:Fn")),
        ("Single", Some("a:Single")),
        ("None", None),
        ("Two", None),
        ("Nowhere", None),
    ] {
        let value = value_of_ambiguous_classifier(world.db(), file, name);
        assert_eq!(
            value.map(|class| world.class_text(class)).as_deref(),
            expected,
            "`{name}`"
        );
    }
    assert_eq!(
        value_of_ambiguous_classifier(world.db(), FileId::new(999), "Ob"),
        None,
        "a file the workspace doesn't have"
    );
}

/// The imports of the caller replace those of the file, for a simple name and
/// for the first name of a qualified one, and nothing else changes.
#[test]
fn given_imports_replace_those_of_the_file() {
    let world = World::new(&[
        ("a/A.kt", "package a\nclass C { class In }\nclass Own\n"),
        ("b/B.kt", "package b\nclass C { class In }\nclass Own\n"),
        ("p/Use.kt", "package p\nimport a.*\nimport a.C\nclass Own\n"),
        ("p/Other.kt", "package p\nimport b.C\n"),
        ("p/Empty.kt", "package p\n"),
    ]);
    let file = world.file("p/Use.kt");
    let resolve = |imports: Option<&str>, written: &str| {
        let header = imports.map(|path| file_header(world.db(), world.source(path)));
        let (qualifier, name) = split_name(written);
        let found = resolve_kotlin_classifier_with_imports(
            world.db(),
            file_scope(file),
            header.as_deref().map(|header| header.imports.as_ref()),
            &qualifier,
            &name,
        );
        world.text(file, found)
    };
    for (imports, written, expected) in [
        (None, "C", "a:C"),
        (None, "C.In", "a:C.In"),
        (Some("p/Other.kt"), "C", "b:C"),
        (Some("p/Other.kt"), "C.In", "b:C.In"),
        (Some("p/Other.kt"), "Own", "p:Own"),
        (Some("p/Empty.kt"), "C", "unresolved"),
        (Some("p/Empty.kt"), "C.In", "unresolved"),
        (Some("p/Empty.kt"), "a.C.In", "a:C.In"),
        (Some("p/Empty.kt"), "String", "kotlin:String"),
    ] {
        assert_eq!(
            resolve(imports, written),
            expected,
            "`{written}` with the imports of {imports:?}"
        );
    }
}

/// A name outside Kotlin, an empty one and one of an unknown file resolve to
/// nothing.
#[test]
fn names_without_a_kotlin_file_resolve_to_nothing() {
    let world = World::new(&[
        ("p/K.kt", "package p\nclass C\n"),
        ("p/J.java", "package p;\nclass D {}\n"),
    ]);
    for (file, name, case) in [
        (world.file("p/J.java"), "C", "a Java file"),
        (world.file("p/K.kt"), "", "an empty name"),
        (FileId::new(999), "C", "an unknown file"),
    ] {
        let found = vlie_declarations_kotlin::lookup_kotlin_classifier(
            world.db(),
            file_scope(file),
            &[],
            &Name::new(name),
        );
        assert_eq!(found, ClassifierLookup::Unresolved, "{case}");
        assert_eq!((found.as_alias(), found.as_class()), (None, None), "{case}");
    }
}

/// A lookup remembers the enclosing class it reached a class through, which
/// gives an inner class its outer type arguments. A file scope has none.
#[test]
fn a_class_remembers_the_class_it_was_reached_through() {
    let world = World::new(&[("p/Use.kt", CLASS_SCOPES)]);
    let site = world.at("p/Use.kt", "p:Box.In");
    for (name, expected) in [
        ("In", Some("p:Box")),
        ("Far", Some("p:Box")),
        ("Deeper", Some("p:Box.In")),
        ("Comp", Some("p:Box.Companion")),
        ("Outside", None),
    ] {
        let ClassifierLookup::Class { via_enclosing, .. } = site.found(name) else {
            panic!("`{name}` is no class");
        };
        assert_eq!(
            via_enclosing
                .map(|class| world.class_text(class))
                .as_deref(),
            expected,
            "`{name}`"
        );
    }
}

/// An edit that changes what a name denotes changes the answer, and one that
/// doesn't runs no lookup again.
#[test]
fn a_file_lookup_runs_again_only_for_an_edit_that_can_change_it() {
    let logs = Arc::new(Mutex::new(Some(Vec::new())));
    let mut world = World::in_db(
        TestDb::with_logs(Arc::clone(&logs)),
        &[
            (
                "a/A.kt",
                "package a\nclass C { fun g(): Int { return 2 } }\n",
            ),
            ("b/B.kt", "package b\nclass C\n"),
            (
                "p/Use.kt",
                "package p\nimport a.C\nfun f(): Int { return 1 }\n",
            ),
        ],
    );
    let runs = |world: &World| {
        logs.lock().replace(Vec::new());
        let found = world.at("p/Use.kt", "").lookup("C");
        let log = logs.lock().replace(Vec::new()).unwrap_or_default();
        let count = log
            .iter()
            .filter(|line| line.contains("file_classifier"))
            .count();
        (found, count)
    };
    let (found, count) = runs(&world);
    assert_eq!(found, "a:C", "the import of `a`");
    assert!(count > 0, "the first lookup runs");

    for (case, path, text) in [
        (
            "a comment and a body of the file",
            "p/Use.kt",
            "package p\nimport a.C\n// more\nfun f(): Int { return 2 }\n",
        ),
        (
            "a body of another file",
            "a/A.kt",
            "package a\nclass C { fun g(): Int { return 3 } }\n",
        ),
    ] {
        world.edit(path, text);
        assert_eq!(runs(&world), ("a:C".to_owned(), 0), "{case}");
    }

    world.edit(
        "p/Use.kt",
        "package p\nimport b.C\nfun f(): Int { return 2 }\n",
    );
    let (found, count) = runs(&world);
    assert_eq!(found, "b:C", "the import of `b`");
    assert!(count > 0, "the edited import runs the lookup");

    world.edit("b/B.kt", "package b\nclass D\n");
    assert_eq!(runs(&world).0, "unresolved", "the class of `b` is gone");
    world.edit("b/B.kt", "package b\ntypealias C = Int\n");
    assert_eq!(runs(&world).0, "alias b:C", "an alias of the name");
}

/// The scope of an enclosing type parameter follows the caller's rule.
#[test]
fn the_parameter_scope_of_the_use_decides_about_type_parameters() {
    let world = World::new(&[("p/Use.kt", CLASS_SCOPES)]);
    let site = world.at("p/Use.kt", "p:Box.Nest");
    for (type_parameters, expected) in [
        (TypeParameterScope::All, "parameter 0 of p:Box"),
        (TypeParameterScope::Captured, "p:T"),
        (TypeParameterScope::Hidden, "p:T"),
    ] {
        let scope = ClassifierScope {
            type_parameters,
            ..site.scope()
        };
        let found = vlie_declarations_kotlin::lookup_kotlin_classifier(
            world.db(),
            scope,
            &[],
            &Name::new("T"),
        );
        assert_eq!(
            world.text(site.file, found),
            expected,
            "{type_parameters:?}"
        );
    }
}
