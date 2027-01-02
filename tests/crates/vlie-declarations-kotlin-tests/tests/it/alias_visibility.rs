// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which classes and typealiases a Kotlin name can reach from a use site:
//! private, internal, protected and package-private ones, from source and from
//! a library, and the hidden ones that give way. kotlinc 2.4.20 gives every
//! verdict here.

use vlie_core::KotlinVersion;
use vlie_declarations_kotlin::{ClassifierLookup, hidden_type_alias_visibility};
use vlie_item_tree::Visibility;

use crate::alias_support::{Module, Site, World, type_ref};

const LIBRARY_USE: &str = "package use\nimport lib.*\nimport jlib.*\n";

/// The top-level declarations of a library: a public one and one that is only
/// deprecated bind, a hidden one binds where nothing else has the name, and the
/// private and the internal ones are out of reach.
#[test]
fn library_declarations_are_reached_by_their_visibility() {
    let world = World::with_library(&[("use/Use.kt", LIBRARY_USE)]);
    let site = world.at("use/Use.kt", "");
    site.assert_names(&[
        ("PublicTop", "library alias lib:LibraryKt.PublicTop"),
        ("WarnedTop", "library alias lib:LibraryKt.WarnedTop"),
        ("HiddenTop", "library alias lib:LibraryKt.HiddenTop"),
        ("lib.PublicTop", "library alias lib:LibraryKt.PublicTop"),
        ("Shown", "lib:Shown"),
        ("HiddenClass", "lib:HiddenClass"),
        ("Missing", "unresolved"),
        ("lib.Missing", "unresolved"),
        ("nolib.PublicTop", "unresolved"),
    ]);
    site.assert_inaccessible(&[
        ("PrivateTop", "library alias lib:LibraryKt.PrivateTop"),
        ("lib.PrivateTop", "library alias lib:LibraryKt.PrivateTop"),
        ("InternalTop", "library alias lib:LibraryKt.InternalTop"),
        ("lib.InternalTop", "library alias lib:LibraryKt.InternalTop"),
        ("InternalClass", "lib:InternalClass"),
        ("PrivateClass", "lib:PrivateClass"),
        ("PackageTop", "jlib:PackageTop"),
        ("PackageTop.In", "jlib:PackageTop.In"),
    ]);
}

/// The members of a library class, through the name of the class.
#[test]
fn library_members_are_reached_by_their_visibility() {
    let world = World::with_library(&[("use/Use.kt", LIBRARY_USE)]);
    let site = world.at("use/Use.kt", "");
    site.assert_names(&[
        ("Owner.PublicIn", "lib:Owner.PublicIn"),
        ("Owner.PublicAlias", "library alias lib:Owner.PublicAlias"),
        ("Owner.HiddenIn", "lib:Owner.HiddenIn"),
        ("Owner.HiddenAlias", "library alias lib:Owner.HiddenAlias"),
        (
            "Owner.Companion.InCompanion",
            "lib:Owner.Companion.InCompanion",
        ),
        (
            "Owner.Companion.CompanionAlias",
            "library alias lib:Owner.Companion.CompanionAlias",
        ),
        ("Owner.InCompanion", "unresolved"),
        ("Owner.CompanionAlias", "unresolved"),
        ("JOwner.PublicIn", "jlib:JOwner.PublicIn"),
    ]);
    site.assert_inaccessible(&[
        ("Owner.PrivateIn", "lib:Owner.PrivateIn"),
        ("Owner.InternalIn", "lib:Owner.InternalIn"),
        ("Owner.ProtectedIn", "lib:Owner.ProtectedIn"),
        ("Owner.PrivateAlias", "library alias lib:Owner.PrivateAlias"),
        (
            "Owner.InternalAlias",
            "library alias lib:Owner.InternalAlias",
        ),
        (
            "Owner.ProtectedAlias",
            "library alias lib:Owner.ProtectedAlias",
        ),
        ("JOwner.ProtectedIn", "jlib:JOwner.ProtectedIn"),
        ("JOwner.PackageIn", "jlib:JOwner.PackageIn"),
        ("JOwner.PrivateIn", "jlib:JOwner.PrivateIn"),
    ]);
}

/// A subclass reaches the protected members of a library class, by the simple
/// name and through the class that declares them. Neither its companion object's
/// classifiers nor those of an interface are inherited.
#[test]
fn subclasses_reach_the_protected_members_of_a_library_class() {
    let world = World::with_library(&[(
        "use/Use.kt",
        "package use\nimport lib.*\nimport jlib.*\n\
         class Sub : Owner(), Face\nclass JSub : JOwner()\n",
    )]);
    let sub = world.at("use/Use.kt", "use:Sub");
    sub.assert_names(&[
        ("PublicIn", "lib:Owner.PublicIn"),
        ("ProtectedIn", "lib:Owner.ProtectedIn"),
        ("PublicAlias", "library alias lib:Owner.PublicAlias"),
        ("ProtectedAlias", "library alias lib:Owner.ProtectedAlias"),
        ("HiddenIn", "lib:Owner.HiddenIn"),
        ("HiddenAlias", "library alias lib:Owner.HiddenAlias"),
        ("Owner.ProtectedIn", "lib:Owner.ProtectedIn"),
        (
            "Owner.ProtectedAlias",
            "library alias lib:Owner.ProtectedAlias",
        ),
        ("InCompanion", "unresolved"),
        ("InFace", "unresolved"),
    ]);
    sub.assert_inaccessible(&[
        ("PrivateIn", "lib:Owner.PrivateIn"),
        ("InternalIn", "lib:Owner.InternalIn"),
        ("PrivateAlias", "library alias lib:Owner.PrivateAlias"),
        ("InternalAlias", "library alias lib:Owner.InternalAlias"),
    ]);
    let java = world.at("use/Use.kt", "use:JSub");
    java.assert_names(&[
        ("PublicIn", "jlib:JOwner.PublicIn"),
        ("ProtectedIn", "jlib:JOwner.ProtectedIn"),
    ]);
    java.assert_inaccessible(&[
        ("PackageIn", "jlib:JOwner.PackageIn"),
        ("PrivateIn", "jlib:JOwner.PrivateIn"),
    ]);
}

/// Java gives its package the package-private and the protected members. Kotlin
/// has no such access, so a protected member of a Kotlin class stays closed to
/// its package.
#[test]
fn package_access_opens_java_members_alone() {
    let world = World::with_library(&[
        ("jlib/Use.kt", "package jlib\n"),
        ("lib/Use.kt", "package lib\n"),
        (
            "q/J.java",
            "package q;\npublic class J {\n  protected static class P {}\n  \
             static class K {}\n  private static class V {}\n}\n",
        ),
        ("q/Top.java", "package q;\nclass Top {}\n"),
        (
            "q/K.kt",
            "package q\nopen class K { protected class P; protected typealias PA = Int }\n",
        ),
        ("r/Use.kt", "package r\n"),
    ]);
    let java = world.at("jlib/Use.kt", "");
    java.assert_names(&[
        ("PackageTop", "jlib:PackageTop"),
        ("PackageTop.In", "jlib:PackageTop.In"),
        ("JOwner.ProtectedIn", "jlib:JOwner.ProtectedIn"),
        ("JOwner.PackageIn", "jlib:JOwner.PackageIn"),
    ]);
    java.assert_inaccessible(&[("JOwner.PrivateIn", "jlib:JOwner.PrivateIn")]);
    let kotlin = world.at("lib/Use.kt", "");
    kotlin.assert_inaccessible(&[
        ("Owner.ProtectedIn", "lib:Owner.ProtectedIn"),
        (
            "Owner.ProtectedAlias",
            "library alias lib:Owner.ProtectedAlias",
        ),
        ("PrivateTop", "library alias lib:LibraryKt.PrivateTop"),
        ("PrivateClass", "lib:PrivateClass"),
    ]);

    let source = world.at("q/K.kt", "");
    source.assert_names(&[("J.P", "q:J.P"), ("J.K", "q:J.K"), ("Top", "q:Top")]);
    source.assert_inaccessible(&[("J.V", "q:J.V"), ("K.P", "q:K.P"), ("K.PA", "alias q:K.PA")]);
    let other = world.at("r/Use.kt", "");
    other.assert_inaccessible(&[
        ("q.J.P", "q:J.P"),
        ("q.J.K", "q:J.K"),
        ("q.J.V", "q:J.V"),
        ("q.Top", "q:Top"),
    ]);
}

/// `-Xfriend-paths` opens the internal declarations of a library, and no
/// private one.
#[test]
fn friends_of_a_library_reach_its_internal_declarations() {
    let world = World::of_modules(&[
        Module {
            name: "friend",
            files: &[("friend/Use.kt", LIBRARY_USE)],
            friend_of_library: true,
            ..Module::default()
        },
        Module {
            name: "stranger",
            files: &[("stranger/Use.kt", LIBRARY_USE)],
            ..Module::default()
        },
    ]);
    let internal = [
        ("InternalTop", "library alias lib:LibraryKt.InternalTop"),
        ("lib.InternalTop", "library alias lib:LibraryKt.InternalTop"),
        ("InternalClass", "lib:InternalClass"),
        ("Owner.InternalIn", "lib:Owner.InternalIn"),
        (
            "Owner.InternalAlias",
            "library alias lib:Owner.InternalAlias",
        ),
    ];
    let friend = world.at("friend/Use.kt", "");
    friend.assert_names(&internal);
    friend.assert_inaccessible(&[
        ("PrivateTop", "library alias lib:LibraryKt.PrivateTop"),
        ("Owner.PrivateAlias", "library alias lib:Owner.PrivateAlias"),
    ]);
    world
        .at("stranger/Use.kt", "")
        .assert_inaccessible(&internal);
}

/// Source of another module gives its internal declarations to its friends, its
/// public ones to every module that depends on it, and nothing to the others.
#[test]
fn modules_reach_the_internal_declarations_of_their_friends() {
    let core = [(
        "core/Core.kt",
        "package core\n\
         internal class Inside\nprivate class Closed\nclass Open {\n  \
         internal class In\n  internal typealias InA = Int\n  typealias OpenA = Int\n}\n\
         internal typealias InsideA = Open\nprivate typealias ClosedA = Open\n\
         typealias OpenA = Open\n",
    )];
    let world = World::of_modules(&[
        Module {
            name: "core",
            files: &core,
            ..Module::default()
        },
        Module {
            name: "test",
            files: &[("test/Use.kt", "package test\nimport core.*\n")],
            depends_on: &["core"],
            friends: &["core"],
            ..Module::default()
        },
        Module {
            name: "app",
            files: &[("app/Use.kt", "package app\nimport core.*\n")],
            depends_on: &["core"],
            ..Module::default()
        },
        Module {
            name: "apart",
            files: &[("apart/Use.kt", "package apart\nimport core.*\n")],
            ..Module::default()
        },
    ]);
    let public = [
        ("Open", "core:Open"),
        ("OpenA", "alias core:OpenA"),
        ("Open.OpenA", "alias core:Open.OpenA"),
    ];
    let internal = [
        ("Inside", "core:Inside"),
        ("InsideA", "alias core:InsideA"),
        ("core.InsideA", "alias core:InsideA"),
        ("Open.In", "core:Open.In"),
        ("Open.InA", "alias core:Open.InA"),
    ];
    let private = [("Closed", "core:Closed"), ("ClosedA", "alias core:ClosedA")];

    let friend = world.at("test/Use.kt", "");
    friend.assert_names(&public);
    friend.assert_names(&internal);
    friend.assert_inaccessible(&private);

    let dependent = world.at("app/Use.kt", "");
    dependent.assert_names(&public);
    dependent.assert_inaccessible(&internal);
    dependent.assert_inaccessible(&private);

    let apart = world.at("apart/Use.kt", "");
    for (name, _) in public.iter().chain(&internal).chain(&private) {
        assert_eq!(
            apart.resolve(name),
            "unresolved",
            "`{name}` of no dependency"
        );
    }
}

/// A private top-level declaration belongs to its file: another file of the
/// package sees the one of an outer scope, or reports the access when there is
/// none.
#[test]
fn private_top_level_declarations_stay_in_their_file() {
    let world = World::new(&[
        (
            "p/Own.kt",
            "package p\nprivate class Both\nprivate typealias BothA = Int\n\
             private class Alone\nprivate typealias AloneA = Int\n",
        ),
        ("p/Use.kt", "package p\nimport star.*\n"),
        (
            "star/Star.kt",
            "package star\nclass Both\ntypealias BothA = Int\n",
        ),
    ]);
    world.at("p/Own.kt", "").assert_names(&[
        ("Both", "p:Both"),
        ("BothA", "alias p:BothA"),
        ("Alone", "p:Alone"),
        ("AloneA", "alias p:AloneA"),
        ("p.AloneA", "alias p:AloneA"),
    ]);
    let other = world.at("p/Use.kt", "");
    other.assert_names(&[("Both", "star:Both"), ("BothA", "alias star:BothA")]);
    other.assert_inaccessible(&[
        ("Alone", "p:Alone"),
        ("AloneA", "alias p:AloneA"),
        ("p.Alone", "p:Alone"),
        ("p.AloneA", "alias p:AloneA"),
        ("p.BothA", "alias p:BothA"),
    ]);
}

/// Where several files give a name to one package, the file's own declaration
/// comes first, then one it has access to.
#[test]
fn a_file_takes_its_own_declaration_of_a_package_name_first() {
    let world = World::new(&[
        (
            "p/A.kt",
            "package p\nprivate class C\nprivate typealias T = Int\n",
        ),
        ("p/B.kt", "package p\nclass C\ntypealias T = Int\n"),
        ("p/D.kt", "package p\n"),
    ]);
    for (file, class_file, alias_file) in [
        ("p/A.kt", "p/A.kt", "p/A.kt"),
        ("p/B.kt", "p/B.kt", "p/B.kt"),
        ("p/D.kt", "p/B.kt", "p/B.kt"),
    ] {
        let site = world.at(file, "");
        let class = site.found("C").as_class().expect("a class");
        assert_eq!(
            class.origin(world.db()),
            vlie_salsa::DeclOrigin::Source(world.file(class_file)),
            "the class `C` in {file}"
        );
        let alias = site.found("T").as_alias().expect("an alias");
        let (declaring, _) =
            vlie_declarations_kotlin::source_alias_item(world.db(), alias).expect("a source alias");
        assert_eq!(declaring, world.file(alias_file), "the alias `T` in {file}");
    }
}

/// The private members of a class are open to the code inside it, its nested
/// classes included, and to no subclass or sibling.
#[test]
fn private_members_are_open_inside_their_class() {
    let world = World::new(&[(
        "p/Use.kt",
        r"package p
open class Outer {
    private class Hidden
    private typealias HiddenA = Int
    class In
    companion object {
        private class CompanionHidden
        protected class CompanionProtected
        protected typealias CompanionProtectedA = Int
    }
}
class Sub : Outer()
class Other
",
    )]);
    for around in ["p:Outer", "p:Outer.In", "p:Outer.Companion"] {
        world.at("p/Use.kt", around).assert_names(&[
            ("Hidden", "p:Outer.Hidden"),
            ("HiddenA", "alias p:Outer.HiddenA"),
            ("Outer.Hidden", "p:Outer.Hidden"),
            ("Outer.HiddenA", "alias p:Outer.HiddenA"),
            ("CompanionHidden", "p:Outer.Companion.CompanionHidden"),
            (
                "Outer.Companion.CompanionHidden",
                "p:Outer.Companion.CompanionHidden",
            ),
            (
                "CompanionProtectedA",
                "alias p:Outer.Companion.CompanionProtectedA",
            ),
        ]);
    }
    world.at("p/Use.kt", "p:Sub").assert_inaccessible(&[
        ("Hidden", "p:Outer.Hidden"),
        ("HiddenA", "alias p:Outer.HiddenA"),
        ("Outer.Hidden", "p:Outer.Hidden"),
        (
            "Outer.Companion.CompanionHidden",
            "p:Outer.Companion.CompanionHidden",
        ),
        (
            "Outer.Companion.CompanionProtected",
            "p:Outer.Companion.CompanionProtected",
        ),
    ]);
    for around in ["", "p:Other"] {
        world.at("p/Use.kt", around).assert_inaccessible(&[
            ("Outer.Hidden", "p:Outer.Hidden"),
            ("Outer.HiddenA", "alias p:Outer.HiddenA"),
        ]);
    }
}

/// A protected member is open to subclasses at any depth and to the classes
/// inside them, also through the class that declares it.
#[test]
fn protected_members_are_open_to_every_subclass() {
    let world = World::new(&[(
        "p/Use.kt",
        r"package p
open class Base {
    protected class Shared
    protected typealias SharedA = Int
}
open class Middle : Base()
class Leaf : Middle() {
    class InLeaf
}
class Apart
class Loop1 : Loop2()
open class Loop2 : Loop1()
",
    )]);
    for around in ["p:Base", "p:Middle", "p:Leaf", "p:Leaf.InLeaf"] {
        world.at("p/Use.kt", around).assert_names(&[
            ("Shared", "p:Base.Shared"),
            ("SharedA", "alias p:Base.SharedA"),
            ("Base.Shared", "p:Base.Shared"),
            ("Base.SharedA", "alias p:Base.SharedA"),
        ]);
    }
    // A cyclic hierarchy ends the walk over the superclasses.
    for around in ["", "p:Apart", "p:Loop2"] {
        world.at("p/Use.kt", around).assert_inaccessible(&[
            ("Base.Shared", "p:Base.Shared"),
            ("Base.SharedA", "alias p:Base.SharedA"),
        ]);
    }
}

/// A class in the middle of a name needs access of its own.
#[test]
fn every_class_of_a_qualifier_needs_access() {
    let world = World::new(&[
        (
            "p/Own.kt",
            "package p\nclass Open { private class Closed { class Deep; typealias DeepA = Int } }\n\
             private class Top { class In }\n",
        ),
        ("p/Use.kt", "package p\n"),
    ]);
    world.at("p/Use.kt", "").assert_inaccessible(&[
        ("Open.Closed.Deep", "p:Open.Closed.Deep"),
        ("Open.Closed.DeepA", "alias p:Open.Closed.DeepA"),
        ("p.Open.Closed.Deep", "p:Open.Closed.Deep"),
        ("Top.In", "p:Top.In"),
        ("p.Top.In", "p:Top.In"),
    ]);
    world.at("p/Own.kt", "p:Open").assert_names(&[
        ("Closed.Deep", "p:Open.Closed.Deep"),
        ("Open.Closed.DeepA", "alias p:Open.Closed.DeepA"),
        ("p.Open.Closed.Deep", "p:Open.Closed.Deep"),
        ("Top.In", "p:Top.In"),
    ]);
}

const HIDDEN: &str = "@Deprecated(\"\", level = DeprecationLevel.HIDDEN)";

/// A hidden declaration gives way to one of an outer scope, whatever scope it
/// stands in, and answers alone where nothing else has the name.
#[test]
fn hidden_declarations_give_way_to_outer_scopes() {
    let hid = format!(
        "package hid\n{HIDDEN} class C\n{HIDDEN} typealias A = Int\n\
         {HIDDEN} class Alone\n{HIDDEN} typealias AloneA = Int\n"
    );
    let own = format!(
        "package own\nimport hid.C\nimport hid.A\nimport hid.Alone\nimport hid.AloneA\n\
         import star.*\n\
         {HIDDEN} class Own\n{HIDDEN} typealias OwnA = Int\n\
         open class Base {{\n  {HIDDEN} class Nested\n  {HIDDEN} typealias NestedA = Int\n}}\n\
         class Around : Base() {{\n  {HIDDEN} class In\n  {HIDDEN} typealias InA = Int\n  \
         {HIDDEN} class Only\n  companion object {{ {HIDDEN} class InC }}\n}}\n"
    );
    let world = World::new(&[
        ("hid/Hid.kt", &hid),
        ("own/Own.kt", &own),
        (
            "star/Star.kt",
            "package star\nclass C\nclass A\nclass Own\nclass OwnA\nclass Nested\nclass NestedA\n\
             class In\nclass InA\nclass InC\n",
        ),
    ]);
    world.at("own/Own.kt", "own:Around").assert_names(&[
        ("C", "star:C"),
        ("A", "star:A"),
        ("Own", "star:Own"),
        ("OwnA", "star:OwnA"),
        ("Nested", "star:Nested"),
        ("NestedA", "star:NestedA"),
        ("In", "star:In"),
        ("InA", "star:InA"),
        ("InC", "star:InC"),
        ("Alone", "hid:Alone"),
        ("AloneA", "alias hid:AloneA"),
        ("Only", "own:Around.Only"),
        ("own.Own", "own:Own"),
        ("own.OwnA", "alias own:OwnA"),
        ("Around.In", "own:Around.In"),
    ]);
}

/// A hidden class still qualifies the names after it, as kotlinc asks about the
/// last name alone.
#[test]
fn hidden_classes_qualify_their_members() {
    let text =
        format!("package p\nimport star.*\n{HIDDEN} class H {{ class In; typealias A = Int }}\n");
    let world = World::new(&[
        ("p/Use.kt", &text),
        (
            "star/Star.kt",
            "package star\nclass H { class In; class Star }\n",
        ),
    ]);
    world.at("p/Use.kt", "").assert_names(&[
        ("H", "star:H"),
        ("H.In", "p:H.In"),
        ("H.A", "alias p:H.A"),
        ("p.H.In", "p:H.In"),
        ("H.Star", "star:H.Star"),
    ]);
}

/// An accessible declaration beats a hidden one, and one without access beats a
/// hidden one as well: the access error is the better report.
#[test]
fn hidden_declarations_rank_below_inaccessible_ones() {
    let hid = format!("package hid\n{HIDDEN} class C\n{HIDDEN} typealias A = Int\n");
    let world = World::new(&[
        ("hid/Hid.kt", &hid),
        (
            "p/Own.kt",
            "package p\nprivate class C\nprivate typealias A = String\n",
        ),
        (
            "p/Use.kt",
            "package p\nimport hid.C\nimport hid.A\ntypealias Through = A\n",
        ),
    ]);
    let site = world.at("p/Use.kt", "");
    for (name, accessible, bound) in [("C", "hid:C", "p:C"), ("A", "alias hid:A", "alias p:A")] {
        assert_eq!(site.lookup(name), accessible, "lookup of `{name}`");
        assert_eq!(site.resolve(name), bound, "binding of `{name}`");
    }
    assert_eq!(site.expansion("Through"), "kotlin:String");
}

/// `@SinceKotlin` above the API version of the file hides a declaration in the
/// same way, by the file's own version.
#[test]
fn declarations_newer_than_the_api_version_give_way() {
    let files = |module: &str| {
        (
            format!("{module}/Use.kt"),
            format!("package {module}\nimport lib.NewerTop\nimport {module}star.*\n"),
            format!("{module}/Star.kt"),
            format!("package {module}star\nclass NewerTop\n"),
        )
    };
    let (old, new) = (files("old"), files("new"));
    let old_files = [
        (old.0.as_str(), old.1.as_str()),
        (old.2.as_str(), old.3.as_str()),
        ("old/Alone.kt", "package alone\nimport lib.*\n"),
    ];
    let new_files = [
        (new.0.as_str(), new.1.as_str()),
        (new.2.as_str(), new.3.as_str()),
    ];
    let world = World::of_modules(&[
        Module {
            name: "old",
            files: &old_files,
            api: Some(KotlinVersion::V2_1),
            ..Module::default()
        },
        Module {
            name: "new",
            files: &new_files,
            api: Some(KotlinVersion::V2_2),
            ..Module::default()
        },
    ]);
    let library = "library alias lib:LibraryKt.NewerTop";
    for (file, expected) in [
        ("old/Use.kt", "oldstar:NewerTop"),
        ("old/Alone.kt", library),
        ("new/Use.kt", library),
    ] {
        world.at(file, "").assert_names(&[("NewerTop", expected)]);
    }
}

/// What hides the typealias `name` from `site`.
fn hides(world: &World, site: &Site<'_>, name: &str) -> Option<Visibility> {
    hidden_type_alias_visibility(world.db(), site.type_scope(), &type_ref(name, vec![]))
}

/// An alias out of reach is hidden by its own visibility. One in reach, a class
/// and an unknown name are hidden by none.
#[test]
fn an_alias_out_of_reach_is_hidden_by_its_visibility() {
    let world = World::with_library(&[
        (
            "p/Own.kt",
            r#"package p
class T
private class Closed
private typealias Mine = T
private typealias Action = () -> Unit
typealias Open = Closed
@Deprecated("", level = DeprecationLevel.HIDDEN) typealias Gone = T
open class Base {
    protected typealias Kept = T
    private typealias Secret = T
    typealias Shown = T
}
interface Taker<X>
class Owner : Taker<Owner.Secret2> { private typealias Secret2 = T }
class Sub : Base()
"#,
        ),
        ("p/Use.kt", "package p\nimport lib.*\n"),
    ]);
    let (private, protected) = (Some(Visibility::Private), Some(Visibility::Protected));
    for (file, around, name, expected) in [
        ("p/Own.kt", "", "Mine", None),
        ("p/Own.kt", "", "p.Mine", None),
        ("p/Use.kt", "", "Mine", private),
        ("p/Use.kt", "", "p.Mine", private),
        ("p/Use.kt", "", "Action", private),
        ("p/Use.kt", "", "Open", None),
        ("p/Use.kt", "", "Gone", None),
        ("p/Use.kt", "", "Closed", None),
        ("p/Use.kt", "", "T", None),
        ("p/Use.kt", "", "Unknown", None),
        ("p/Use.kt", "", "PublicTop", None),
        ("p/Use.kt", "", "PrivateTop", private),
        ("p/Use.kt", "", "InternalTop", Some(Visibility::Internal)),
        ("p/Own.kt", "", "Base.Shown", None),
        ("p/Own.kt", "", "Base.Kept", protected),
        ("p/Own.kt", "", "Base.Secret", private),
        ("p/Own.kt", "p:Base", "Base.Secret", None),
        ("p/Own.kt", "p:Base", "Secret", None),
        ("p/Own.kt", "p:Sub", "Kept", None),
        ("p/Own.kt", "p:Sub", "Base.Kept", None),
        ("p/Own.kt", "p:Sub", "Base.Secret", private),
        ("p/Own.kt", "", "Owner.Secret2", private),
    ] {
        let site = world.at(file, around);
        assert_eq!(
            hides(&world, &site, name),
            expected,
            "`{name}` in {file} at `{around}`"
        );
    }
    let header = world.at_header("p/Own.kt", "p:Owner");
    assert_eq!(
        hides(&world, &header, "Owner.Secret2"),
        None,
        "in its class's header"
    );
    assert_eq!(
        hides(&world, &header, "Base.Secret"),
        private,
        "in another class's header"
    );
}

/// An alias of an inaccessible classifier retains its type for visibility
/// diagnostics and error recovery.
#[test]
fn an_alias_of_an_alias_out_of_reach_keeps_its_type() {
    let world = World::new(&[
        (
            "p/Own.kt",
            "package p\nclass T\nprivate class Closed\nprivate typealias Mine = T\n",
        ),
        (
            "p/Use.kt",
            "package p\ntypealias OfAlias = Mine\ntypealias OfClass = Closed\n",
        ),
    ]);
    let site = world.at("p/Use.kt", "");
    assert_eq!(site.found("Mine"), ClassifierLookup::Unresolved);
    assert_eq!(site.found("Closed"), ClassifierLookup::Unresolved);
    for (name, expected) in [("OfAlias", "p:T"), ("OfClass", "p:Closed")] {
        assert_eq!(site.expansion(name), expected, "`{name}`");
    }
}
