// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a typealias declares, how a written type names one, and the type it
//! stands for where it is used.

use std::sync::Arc;

use parking_lot::Mutex;
use vlie_binary_declarations::kotlin_model::KotlinVisibility;
use vlie_declaration_index::decl_provider::kotlin_api::SinceKotlinVersion;
use vlie_declaration_index::{ClassViewKey, KotlinApiAvailability, TypeAliasLoc, TypeScope};
use vlie_declarations_kotlin::type_aliases::kotlin_visibility;
use vlie_declarations_kotlin::{
    ClassifierLookup, MAX_TYPE_REF_NODES, alias_on_cycle, aliased_type, aliased_with_params,
    class_and_enclosing, classifier_in_declaration_scope, declared_type_alias,
    enclosing_type_alias_in_scope, enclosing_type_alias_named,
    enclosing_type_alias_named_in_header, expand_enclosing_type_alias, expand_type_alias,
    expand_type_alias_loc, expanded_alias_decl, package_type_alias, type_alias_api_availability,
    type_alias_decl, type_alias_in_declaration_scope, type_alias_in_scope, type_alias_named,
};
use vlie_item_tree::item_tree::Visibility;
use vlie_item_tree::{Name, TypeRef};
use vlie_salsa::{ClasspathInput, FileId, TestDb};
use vlie_type_model::Nullability;

use crate::alias_support::{Module, World, type_ref};

/// A written type as Kotlin source spells it, arguments and nullability
/// included.
fn written(ty: &TypeRef) -> String {
    match ty {
        TypeRef::Named {
            qualifier,
            name,
            type_args,
            nullable,
            ..
        } => {
            let mut text = qualifier
                .iter()
                .chain([name])
                .map(Name::as_str)
                .collect::<Vec<_>>()
                .join(".");
            if !type_args.is_empty() {
                let args: Vec<String> = type_args.iter().map(written).collect();
                text = format!("{text}<{}>", args.join(", "));
            }
            if *nullable == Nullability::Nullable {
                text.push('?');
            }
            text
        }
        TypeRef::Error => "error".to_owned(),
        other => format!("{other:?}"),
    }
}

fn nullable(ty: TypeRef) -> TypeRef {
    ty.or_nullable(Nullability::Nullable)
}

fn alias_at<'w>(world: &'w World, file: &str, around: &str, name: &str) -> TypeAliasLoc<'w> {
    world
        .at(file, around)
        .found(name)
        .as_alias()
        .unwrap_or_else(|| panic!("`{name}` is no alias"))
}

/// Each visibility of Kotlin metadata is that of a declaration. What only the
/// instance or the function sees is private.
#[test]
fn metadata_visibilities_are_those_of_declarations() {
    for (metadata, expected) in [
        (KotlinVisibility::Public, Visibility::Public),
        (KotlinVisibility::Internal, Visibility::Internal),
        (KotlinVisibility::Protected, Visibility::Protected),
        (KotlinVisibility::Private, Visibility::Private),
        (KotlinVisibility::PrivateToThis, Visibility::Private),
        (KotlinVisibility::Local, Visibility::Private),
    ] {
        assert_eq!(kotlin_visibility(metadata), expected, "{metadata:?}");
    }
}

/// A source alias declares what is written, a library alias what its metadata
/// records, with every name qualified.
#[test]
fn an_alias_declares_its_parameters_its_type_and_its_visibility() {
    let world = World::with_library(&[(
        "p/Use.kt",
        r"package p
import lib.*
typealias Plain = Shown
internal typealias Inside<A, B> = Pair2<B, A?>
private typealias Closed = Missing
class Holder {
    protected typealias InHolder<X> = Pair2<X, X>
    typealias Maybe = Shown?
}
",
    )]);
    for (around, name, params, aliased, visibility) in [
        ("", "Plain", vec![], "Shown", Visibility::Public),
        (
            "",
            "Inside",
            vec!["A", "B"],
            "Pair2<B, A?>",
            Visibility::Internal,
        ),
        ("", "Closed", vec![], "Missing", Visibility::Private),
        (
            "p:Holder",
            "InHolder",
            vec!["X"],
            "Pair2<X, X>",
            Visibility::Protected,
        ),
        ("p:Holder", "Maybe", vec![], "Shown?", Visibility::Public),
        ("", "PublicTop", vec![], "lib.Shown", Visibility::Public),
        (
            "",
            "Swapped",
            vec!["A", "B"],
            "lib.Pair2<B, A>",
            Visibility::Public,
        ),
        (
            "",
            "Owner.PublicAlias",
            vec![],
            "lib.Shown",
            Visibility::Public,
        ),
    ] {
        let loc = alias_at(&world, "p/Use.kt", around, name);
        let decl = type_alias_decl(world.db(), world.file("p/Use.kt"), loc).expect(name);
        let declared: Vec<&str> = decl.type_params.iter().map(Name::as_str).collect();
        assert_eq!(declared, params, "the parameters of `{name}`");
        assert_eq!(written(&decl.aliased), aliased, "the type of `{name}`");
        assert_eq!(decl.visibility, visibility, "the visibility of `{name}`");
    }
}

/// The aliases of a library class keep the visibility that the metadata records.
#[test]
fn library_members_declare_their_visibility() {
    let world = World::with_library(&[("use/Use.kt", "package use\n")]);
    let file = world.file("use/Use.kt");
    let view = ClassViewKey::of_file(world.db(), file);
    let owner = world.class("use/Use.kt", "lib:Owner");
    for (name, expected) in [
        ("PublicAlias", Visibility::Public),
        ("PrivateAlias", Visibility::Private),
        ("InternalAlias", Visibility::Internal),
        ("ProtectedAlias", Visibility::Protected),
        ("HiddenAlias", Visibility::Public),
    ] {
        let loc = declared_type_alias(world.db(), view, owner, name).expect(name);
        let decl = type_alias_decl(world.db(), file, loc).expect(name);
        assert_eq!(decl.visibility, expected, "`{name}`");
    }
}

/// A class declares the aliases in its own body: none of a superclass, of a
/// companion object or of a nested class.
#[test]
fn a_class_declares_the_aliases_of_its_own_body() {
    let world = World::with_library(&[
        (
            "p/Use.kt",
            r"package p
open class Base { typealias OfBase = Int }
class Sub : Base() {
    fun first() {}
    typealias OfSub = Int
    typealias OfSub = String
    class In { typealias OfIn = Int }
    companion object { typealias OfCompanion = Int }
}
",
        ),
        ("j/J.java", "package j;\npublic class J { int OfSub; }\n"),
    ]);
    let file = world.file("p/Use.kt");
    let view = ClassViewKey::of_file(world.db(), file);
    for (owner, name, expected) in [
        ("p:Sub", "OfSub", Some("Int")),
        ("p:Sub", "OfBase", None),
        ("p:Sub", "OfIn", None),
        ("p:Sub", "OfCompanion", None),
        ("p:Sub", "first", None),
        ("p:Sub.In", "OfIn", Some("Int")),
        ("p:Sub.Companion", "OfCompanion", Some("Int")),
        ("j:J", "OfSub", None),
        ("lib:Owner", "PublicAlias", Some("lib.Shown")),
        ("lib:Owner", "CompanionAlias", None),
        ("lib:Owner", "PublicIn", None),
        ("lib:Shown", "PublicAlias", None),
        ("jlib:JOwner", "PublicAlias", None),
    ] {
        let owner_id = world.class("p/Use.kt", owner);
        let found = declared_type_alias(world.db(), view, owner_id, name)
            .and_then(|loc| type_alias_decl(world.db(), file, loc))
            .map(|decl| written(&decl.aliased));
        assert_eq!(found.as_deref(), expected, "`{name}` of {owner}");
    }
}

/// An identity without an alias declares nothing and stands for nothing.
#[test]
fn an_identity_without_an_alias_declares_nothing() {
    let world = World::with_library(&[(
        "p/Use.kt",
        "package p\nclass C { fun f() {} }\ntypealias A = Int\n",
    )]);
    let file = world.file("p/Use.kt");
    let member = |owner: &str, index| TypeAliasLoc::Member {
        owner: world.class("p/Use.kt", owner),
        index,
    };
    for (case, loc) in [
        (
            "a class at the slot",
            TypeAliasLoc::Source {
                file,
                item_index: 0,
            },
        ),
        (
            "an unknown file",
            TypeAliasLoc::Source {
                file: FileId::new(999),
                item_index: 0,
            },
        ),
        ("a function at the member slot", member("p:C", 0)),
        ("no member at the slot", member("p:C", 7)),
        (
            "a source identity of a library class",
            member("lib:Owner", 0),
        ),
        (
            "no alias at the library slot",
            TypeAliasLoc::Library {
                facade: world.class("p/Use.kt", "lib:Owner"),
                index: 77,
            },
        ),
    ] {
        assert_eq!(type_alias_decl(world.db(), file, loc), None, "{case}");
        assert!(
            expanded_alias_decl(world.db(), file, loc).is_none(),
            "{case}"
        );
        assert_eq!(aliased_type(world.db(), file, loc), None, "{case}");
        assert_eq!(
            expand_type_alias_loc(world.db(), file, loc, &type_ref("A", vec![])),
            None,
            "{case}"
        );
        assert_eq!(
            type_alias_api_availability(world.db(), file, loc),
            KotlinApiAvailability::ALWAYS,
            "{case}"
        );
        assert!(!alias_on_cycle(world.db(), loc), "{case}");
    }
}

/// An import of a package's alias finds the accessible one first, then an
/// internal one in the source of a dependency, which an access check reports.
#[test]
fn a_package_alias_is_found_by_its_access() {
    let core = [
        (
            "core/Core.kt",
            "package core\ninternal typealias Inside = Int\nprivate typealias Closed = Int\n\
             typealias Open = Int\ninternal typealias Twice = Int\n",
        ),
        ("core/More.kt", "package core\ntypealias Twice = String\n"),
    ];
    let world = World::of_modules(&[
        Module {
            name: "core",
            files: &core,
            ..Module::default()
        },
        Module {
            name: "app",
            files: &[("app/Use.kt", "package app\n")],
            depends_on: &["core"],
            ..Module::default()
        },
        Module {
            name: "friend",
            files: &[("friend/Use.kt", "package friend\n")],
            depends_on: &["core"],
            friends: &["core"],
            friend_of_library: true,
            ..Module::default()
        },
        Module {
            name: "apart",
            files: &[("apart/Use.kt", "package apart\n")],
            ..Module::default()
        },
    ]);
    let found = |file: &str, package: &str, name: &str| {
        let file = world.file(file);
        package_type_alias(world.db(), file, package, name)
            .and_then(|loc| type_alias_decl(world.db(), file, loc))
            .map(|decl| written(&decl.aliased))
    };
    for (file, package, name, expected) in [
        ("core/Core.kt", "core", "Closed", Some("Int")),
        ("core/More.kt", "core", "Closed", None),
        ("core/More.kt", "core", "Inside", Some("Int")),
        ("app/Use.kt", "core", "Open", Some("Int")),
        ("app/Use.kt", "core", "Inside", Some("Int")),
        ("app/Use.kt", "core", "Closed", None),
        // The public one goes before the internal one of an earlier file.
        ("app/Use.kt", "core", "Twice", Some("String")),
        ("core/Core.kt", "core", "Twice", Some("Int")),
        ("apart/Use.kt", "core", "Open", None),
        ("apart/Use.kt", "core", "Inside", None),
        ("app/Use.kt", "core", "Missing", None),
        ("app/Use.kt", "nowhere", "Open", None),
        ("app/Use.kt", "", "Open", None),
        ("app/Use.kt", "lib", "PublicTop", Some("lib.Shown")),
        ("app/Use.kt", "lib", "HiddenTop", Some("lib.Shown")),
        ("app/Use.kt", "lib", "InternalTop", None),
        ("app/Use.kt", "lib", "PrivateTop", None),
        ("app/Use.kt", "lib", "PublicAlias", None),
        ("app/Use.kt", "jlib", "PublicTop", None),
        ("friend/Use.kt", "lib", "InternalTop", Some("lib.Shown")),
        ("friend/Use.kt", "lib", "PrivateTop", None),
        ("friend/Use.kt", "core", "Inside", Some("Int")),
    ] {
        assert_eq!(
            found(file, package, name).as_deref(),
            expected,
            "`{package}.{name}` in {file}"
        );
    }
}

/// The aliases of a library package are read from its metadata once. An edit of
/// source reads nothing again, and another classpath does.
#[test]
fn library_aliases_are_read_again_only_for_another_classpath() {
    let logs = Arc::new(Mutex::new(Some(Vec::new())));
    let mut db = TestDb::with_logs(Arc::clone(&logs));
    let empty = ClasspathInput::new(db.db(), Arc::from([]));
    db.db_mut().set_classpath(empty);
    let mut world = World::in_db(db, &[("use/Use.kt", "package use\nfun f() = 1\n")]);
    let look = |world: &World| {
        logs.lock().replace(Vec::new());
        let file = world.file("use/Use.kt");
        let found = package_type_alias(world.db(), file, "lib", "PublicTop").is_some();
        let log = logs.lock().replace(Vec::new()).unwrap_or_default();
        let runs = log
            .iter()
            .filter(|line| line.contains("classpath_type_aliases"))
            .count();
        (found, runs)
    };
    assert_eq!(look(&world), (false, 0), "an empty classpath");

    let jar = vlie_salsa::JarEntry::new(crate::alias_support::library_path(), [7; 16]);
    let classpath = ClasspathInput::new(world.db.db(), Arc::from([jar]));
    world.db.db_mut().set_classpath(classpath);
    assert_eq!(look(&world), (true, 1), "the library is there");
    assert_eq!(look(&world), (true, 0), "the same question again");
    world.edit(
        "use/Use.kt",
        "package use\n// more\nfun f() = 2\ntypealias PublicTop = Int\n",
    );
    assert_eq!(look(&world), (true, 0), "an edit of source");

    let empty = ClasspathInput::new(world.db.db(), Arc::from([]));
    world.db.db_mut().set_classpath(empty);
    assert!(!look(&world).0, "the library is gone");
}

const SCOPES: &str = r"package p
import lib.*
typealias Top = Int
typealias Shade = Int
open class Base { typealias Inherited = Int }
class Outer<T, Shade> : Base() {
    typealias Own = Int
    class Top2
    class Nested { typealias Deep = Int }
    inner class Inner
    companion object { typealias OfCompanion = Int }
}
";

/// The alias a written type names: outside every class, through the classes
/// around it alone, and through both.
#[test]
fn a_written_type_names_an_alias_by_its_scope() {
    let world = World::with_library(&[("p/Use.kt", SCOPES)]);
    let file = world.file("p/Use.kt");
    let outer = class_and_enclosing(world.db(), world.class("p/Use.kt", "p:Outer"));
    let text = |found: Option<TypeAliasLoc<'_>>| {
        found.map_or_else(|| "none".to_owned(), |loc| world.alias_text(file, loc))
    };
    let library = "library alias lib:LibraryKt.PublicTop";
    for (name, outside, through_classes, both) in [
        ("Top", "alias p:Top", "none", "alias p:Top"),
        ("Own", "none", "alias p:Outer.Own", "alias p:Outer.Own"),
        (
            "Inherited",
            "none",
            "alias p:Base.Inherited",
            "alias p:Base.Inherited",
        ),
        (
            "OfCompanion",
            "none",
            "alias p:Outer.Companion.OfCompanion",
            "alias p:Outer.Companion.OfCompanion",
        ),
        (
            "Nested.Deep",
            "none",
            "alias p:Outer.Nested.Deep",
            "alias p:Outer.Nested.Deep",
        ),
        (
            "Outer.Own",
            "alias p:Outer.Own",
            "alias p:Outer.Own",
            "alias p:Outer.Own",
        ),
        // A qualified name that ends at the top level passes no class.
        ("p.Top", "alias p:Top", "none", "alias p:Top"),
        ("lib.PublicTop", library, "none", library),
        ("PublicTop", library, "none", library),
        (
            "Owner.PublicAlias",
            "library alias lib:Owner.PublicAlias",
            "library alias lib:Owner.PublicAlias",
            "library alias lib:Owner.PublicAlias",
        ),
        // The type parameter of the class hides the alias of the file.
        ("Shade", "alias p:Shade", "none", "none"),
        ("Top2", "none", "none", "none"),
        ("Missing", "none", "none", "none"),
    ] {
        let ty = type_ref(name, vec![]);
        let db = world.db();
        assert_eq!(
            text(type_alias_named(db, file, &ty)),
            outside,
            "`{name}` outside"
        );
        assert_eq!(
            text(enclosing_type_alias_named(db, file, &outer, &ty)),
            through_classes,
            "`{name}` through the classes"
        );
        assert_eq!(
            text(type_alias_in_scope(db, file, &outer, &ty)),
            both,
            "`{name}` in scope"
        );
        assert_eq!(
            text(enclosing_type_alias_named(db, file, &[], &ty)),
            "none",
            "`{name}` without a class"
        );
    }
}

/// A type that isn't a name names no alias, and an annotation around a name
/// changes nothing.
#[test]
fn only_a_named_type_names_an_alias() {
    let world = World::new(&[("p/Use.kt", "package p\nclass C { typealias A = Int }\n")]);
    let db = world.db();
    let file = world.file("p/Use.kt");
    let enclosing = [world.class("p/Use.kt", "p:C")];
    let scope = TypeScope::in_classes(db, file, &enclosing);
    for (case, ty, found) in [
        ("a name", type_ref("A", vec![]), true),
        ("a nullable name", nullable(type_ref("A", vec![])), true),
        (
            "an annotated name",
            TypeRef::Annotated {
                annotations: Box::default(),
                outward: 0,
                inner: Box::new(type_ref("A", vec![])),
            },
            true,
        ),
        (
            "a definitely non-null name",
            TypeRef::DefinitelyNonNull(Box::new(type_ref("A", vec![]))),
            false,
        ),
        ("an error", TypeRef::Error, false),
    ] {
        assert_eq!(
            enclosing_type_alias_in_scope(db, scope, &ty).is_some(),
            found,
            "{case}"
        );
        assert_eq!(
            type_alias_in_declaration_scope(db, scope, &ty).is_some(),
            found,
            "{case}"
        );
        assert_eq!(
            classifier_in_declaration_scope(db, scope, &ty).is_some(),
            found,
            "{case}"
        );
        assert_eq!(
            expand_enclosing_type_alias(db, file, &enclosing, &ty).is_some(),
            found,
            "{case}"
        );
        assert_eq!(
            type_alias_named(db, file, &ty),
            None,
            "{case} outside the class"
        );
    }
}

/// A declaration's own type parameter hides an alias of its name, and hides none
/// before a dot.
#[test]
fn own_parameters_of_a_declaration_hide_an_alias() {
    let world = World::new(&[(
        "p/Use.kt",
        "package p\nclass Out { typealias A = Int }\ntypealias B = Int\nclass C { typealias A = Int }\n",
    )]);
    let db = world.db();
    let enclosing = [world.class("p/Use.kt", "p:C")];
    let scope = |own_parameters| TypeScope {
        own_parameters,
        ..TypeScope::in_classes(db, world.file("p/Use.kt"), &enclosing)
    };
    for (name, parameters, found) in [
        ("A", &[][..], true),
        ("A", &["A"], false),
        ("B", &["A"], true),
        ("B", &["A", "B"], false),
        ("Out.A", &["Out", "A"], true),
    ] {
        let ty = type_ref(name, vec![]);
        let scope = scope(parameters);
        let case = format!("`{name}` beside {parameters:?}");
        assert_eq!(
            type_alias_in_declaration_scope(db, scope, &ty).is_some(),
            found,
            "{case}"
        );
        assert_eq!(
            classifier_in_declaration_scope(db, scope, &ty).is_some(),
            found,
            "{case}"
        );
        // `B` belongs to the file and not to a class around the use.
        assert_eq!(
            enclosing_type_alias_in_scope(db, scope, &ty).is_some(),
            found && name != "B",
            "{case}"
        );
    }
}

/// The binding of a written type includes a declaration that the scope has no
/// access to, which the alias lookup leaves out.
#[test]
fn the_classifier_of_a_written_type_may_be_inaccessible() {
    let world = World::new(&[
        (
            "p/Own.kt",
            "package p\nprivate typealias A = Int\nprivate class C\nclass D\n",
        ),
        ("p/Use.kt", "package p\n"),
    ]);
    let file = world.file("p/Use.kt");
    let scope = TypeScope::in_classes(world.db(), file, &[]);
    for (name, expected, is_alias) in [
        ("A", "alias p:A", true),
        ("C", "p:C", false),
        ("D", "p:D", false),
        ("E", "unresolved", false),
    ] {
        let ty = type_ref(name, vec![]);
        let found = classifier_in_declaration_scope(world.db(), scope, &ty).expect("a name");
        assert_eq!(world.text(file, found), expected, "`{name}`");
        assert_eq!(
            type_alias_in_declaration_scope(world.db(), scope, &ty),
            found.as_alias(),
            "`{name}` as an alias"
        );
        assert_eq!(found.as_alias().is_some(), is_alias, "`{name}` is an alias");
    }
}

/// A header sees the members of the classes around its class, and not its own.
#[test]
fn a_header_names_the_aliases_around_its_class() {
    let world = World::new(&[(
        "p/Use.kt",
        r"package p
class Outer<T> {
    typealias Around = Int
    class Nested<U> { typealias Own = Int; typealias U2 = Int }
    companion object { typealias OfCompanion = Int }
}
",
    )]);
    let file = world.file("p/Use.kt");
    let enclosing = [world.class("p/Use.kt", "p:Outer")];
    let named = |name: &str, header: &str| {
        let header = Some(world.class("p/Use.kt", header));
        let ty = type_ref(name, vec![]);
        enclosing_type_alias_named_in_header(world.db(), file, &enclosing, &ty, header)
            .map_or_else(|| "none".to_owned(), |loc| world.alias_text(file, loc))
    };
    for (name, header, expected) in [
        ("Around", "p:Outer.Nested", "alias p:Outer.Around"),
        ("Own", "p:Outer.Nested", "none"),
        ("Nested.Own", "p:Outer.Nested", "alias p:Outer.Nested.Own"),
        (
            "OfCompanion",
            "p:Outer.Nested",
            "alias p:Outer.Companion.OfCompanion",
        ),
        ("OfCompanion", "p:Outer.Companion", "none"),
        ("Around", "p:Outer.Companion", "alias p:Outer.Around"),
    ] {
        assert_eq!(
            named(name, header),
            expected,
            "`{name}` in the header of {header}"
        );
    }
}

/// A Java file names no alias, as Java has none.
#[test]
fn java_names_no_alias() {
    let world = World::new(&[
        (
            "p/K.kt",
            "package p\ntypealias A = Int\nclass K { typealias B = Int }\n",
        ),
        ("p/J.java", "package p;\nclass J {}\n"),
    ]);
    let java = world.file("p/J.java");
    let enclosing = [world.class("p/K.kt", "p:K")];
    for name in ["A", "B", "K.B"] {
        let ty = type_ref(name, vec![]);
        assert_eq!(type_alias_named(world.db(), java, &ty), None, "`{name}`");
        assert_eq!(
            enclosing_type_alias_named(world.db(), java, &enclosing, &ty),
            None,
            "`{name}` in a class"
        );
        assert_eq!(
            expand_type_alias(world.db(), java, &ty),
            None,
            "`{name}` expanded"
        );
    }
}

/// A class with the classes around it, the innermost first.
#[test]
fn a_class_is_listed_before_the_classes_around_it() {
    let world = World::with_library(&[(
        "p/Use.kt",
        "package p\nclass A { class B { object C } ; companion object }\n",
    )]);
    for (class, expected) in [
        ("p:A", vec!["p:A"]),
        ("p:A.B", vec!["p:A.B", "p:A"]),
        ("p:A.B.C", vec!["p:A.B.C", "p:A.B", "p:A"]),
        ("p:A.Companion", vec!["p:A.Companion", "p:A"]),
        (
            "lib:Owner.PublicIn",
            vec!["lib:Owner.PublicIn", "lib:Owner"],
        ),
    ] {
        let listed: Vec<String> = class_and_enclosing(world.db(), world.class("p/Use.kt", class))
            .into_iter()
            .map(|class| world.class_text(class))
            .collect();
        assert_eq!(listed, expected, "{class}");
    }
}

const USES: &str = r"package p
import lib.Callback
import lib.Swapped
import lib.PublicTop
class Box<X>
class Two<X, Y>
class Tag
typealias Simple = Tag
typealias Maybe = Tag?
typealias Of<X> = Box<X>
typealias OfMaybe<X> = Box<X?>
typealias Flip<X, Y> = Two<Y, X>
typealias Itself<X> = X
typealias ItselfMaybe<X> = X?
typealias Chain<X> = Flip<X, Of<X>>
typealias Unused<X> = Tag
class Holder { typealias Member<X> = Box<X> }
";

/// The type of a use: the alias's own with the arguments of the use put in for
/// its parameters, nullable where the use, the alias or the argument says so.
#[test]
fn a_use_of_an_alias_expands_to_its_type() {
    let world = World::with_library(&[("p/Use.kt", USES)]);
    let file = world.file("p/Use.kt");
    let tag = || type_ref("Tag", vec![]);
    let other = || type_ref("Other", vec![]);
    for (ty, expected) in [
        (type_ref("Simple", vec![]), "p.Tag"),
        (nullable(type_ref("Simple", vec![])), "p.Tag?"),
        (type_ref("Maybe", vec![]), "p.Tag?"),
        (nullable(type_ref("Maybe", vec![])), "p.Tag?"),
        (type_ref("Of", vec![tag()]), "p.Box<Tag>"),
        (type_ref("Of", vec![nullable(tag())]), "p.Box<Tag?>"),
        (nullable(type_ref("Of", vec![tag()])), "p.Box<Tag>?"),
        (type_ref("OfMaybe", vec![tag()]), "p.Box<Tag?>"),
        (type_ref("Flip", vec![tag(), other()]), "p.Two<Other, Tag>"),
        (type_ref("Itself", vec![tag()]), "Tag"),
        (nullable(type_ref("Itself", vec![tag()])), "Tag?"),
        (type_ref("ItselfMaybe", vec![tag()]), "Tag?"),
        (type_ref("Chain", vec![tag()]), "p.Two<p.Box<Tag>, Tag>"),
        (type_ref("Unused", vec![tag()]), "p.Tag"),
        (type_ref("Holder.Member", vec![tag()]), "p.Box<Tag>"),
        (type_ref("PublicTop", vec![]), "lib.Shown"),
        (
            type_ref("Swapped", vec![tag(), other()]),
            "lib.Pair2<Other, Tag>",
        ),
        // Too few arguments leave a hole, and one too many changes nothing.
        (type_ref("Flip", vec![tag()]), "p.Two<error, Tag>"),
        (type_ref("Of", vec![tag(), other()]), "p.Box<Tag>"),
    ] {
        let found = expand_type_alias(world.db(), file, &ty).expect("an alias");
        assert_eq!(written(&found), expected, "`{}`", written(&ty));
    }
    for name in ["Box", "Tag", "Missing"] {
        let ty = type_ref(name, vec![]);
        assert_eq!(expand_type_alias(world.db(), file, &ty), None, "`{name}`");
    }
}

/// A generic alias without arguments is a bare type, whose arguments a cast
/// infers, so the class stays bare. An alias of its own parameter has no class
/// to keep.
#[test]
fn a_generic_alias_without_arguments_keeps_a_bare_class() {
    let world = World::with_library(&[("p/Use.kt", USES)]);
    let file = world.file("p/Use.kt");
    for (ty, expected) in [
        (type_ref("Of", vec![]), "p.Box"),
        (nullable(type_ref("Of", vec![])), "p.Box?"),
        (type_ref("Flip", vec![]), "p.Two"),
        (type_ref("Swapped", vec![]), "lib.Pair2"),
        (type_ref("Unused", vec![]), "p.Tag"),
        (type_ref("Itself", vec![]), "error"),
    ] {
        let found = expand_type_alias(world.db(), file, &ty).expect("an alias");
        assert_eq!(written(&found), expected, "`{}`", written(&ty));
    }
    let callback = expand_type_alias(world.db(), file, &type_ref("Callback", vec![]));
    assert!(
        matches!(callback, Some(TypeRef::Function { .. })),
        "a function type isn't bare: {callback:?}"
    );
}

/// The expansion of a use keeps within the node limit whatever its arguments
/// are, and is an error beyond it.
#[test]
fn a_use_with_large_arguments_stops_at_the_node_limit() {
    let world = World::new(&[(
        "p/Use.kt",
        "package p\nclass Box<X>\nclass Two<X, Y>\ntypealias Of<X> = Box<X>\n\
         typealias Both<X> = Two<X, X>\n",
    )]);
    let file = world.file("p/Use.kt");
    // A type of exactly `nodes` nodes.
    let sized = |nodes: usize| {
        (1..nodes).fold(type_ref("Leaf", vec![]), |inner, _| {
            type_ref("Box", vec![inner])
        })
    };
    let wide = |nodes: usize| type_ref("Many", vec![type_ref("Leaf", vec![]); nodes - 1]);
    assert_eq!(written(&sized(3)), "Box<Box<Leaf>>");
    for (alias, nodes, fits) in [
        ("Of", MAX_TYPE_REF_NODES - 1, true),
        ("Of", MAX_TYPE_REF_NODES, false),
        ("Of", MAX_TYPE_REF_NODES + 1, false),
        ("Both", (MAX_TYPE_REF_NODES - 1) / 2, true),
        ("Both", MAX_TYPE_REF_NODES / 2, false),
    ] {
        let ty = type_ref(alias, vec![wide(nodes)]);
        let found = expand_type_alias(world.db(), file, &ty).expect("an alias");
        assert_eq!(
            !matches!(found, TypeRef::Error),
            fits,
            "`{alias}` of an argument of {nodes} nodes"
        );
    }
}

/// [`aliased_with_params`] gives the parameters with the type they stand in, and
/// [`aliased_type`] the type alone.
#[test]
fn the_type_of_an_alias_names_its_parameters() {
    let world = World::with_library(&[("p/Use.kt", USES)]);
    let file = world.file("p/Use.kt");
    for (name, params, aliased) in [
        ("Simple", vec![], "p.Tag"),
        ("Maybe", vec![], "p.Tag?"),
        ("OfMaybe", vec!["X"], "p.Box<X?>"),
        ("Chain", vec!["X"], "p.Two<p.Box<X>, X>"),
        ("Holder.Member", vec!["X"], "p.Box<X>"),
        ("Swapped", vec!["A", "B"], "lib.Pair2<B, A>"),
    ] {
        let loc = alias_at(&world, "p/Use.kt", "", name);
        let (found, ty) = aliased_with_params(world.db(), file, loc).expect(name);
        let found: Vec<&str> = found.iter().map(Name::as_str).collect();
        assert_eq!(
            (found, written(&ty).as_str()),
            (params, aliased),
            "`{name}`"
        );
        assert_eq!(aliased_type(world.db(), file, loc), Some(ty), "`{name}`");
    }
}

/// An alias is on a cycle where its expansion leads back to it, and not where it
/// only names one that is.
#[test]
fn an_alias_is_on_a_cycle_that_leads_back_to_it() {
    let world = World::with_library(&[(
        "p/Use.kt",
        r"package p
import lib.PublicTop
typealias Self = Self
typealias A = B
typealias B = C?
typealias C = List<A>
typealias ToCycle = A
typealias Plain = Int
class K { typealias M = N; typealias N = M; typealias Out = Plain }
",
    )]);
    for (around, name, expected) in [
        ("", "Self", true),
        ("", "A", true),
        ("", "B", true),
        ("", "C", true),
        ("", "ToCycle", false),
        ("", "Plain", false),
        ("", "PublicTop", false),
        ("p:K", "M", true),
        ("p:K", "N", true),
        ("p:K", "Out", false),
    ] {
        let loc = alias_at(&world, "p/Use.kt", around, name);
        assert_eq!(alias_on_cycle(world.db(), loc), expected, "`{name}`");
    }
}

/// An alias is available where both it and the class it stands for are, each by
/// its own annotations. A hidden one stays available, as a use of it still binds
/// and is a deprecation error.
#[test]
fn an_alias_needs_the_api_of_its_class_too() {
    let world = World::with_library(&[(
        "p/Use.kt",
        r#"package p
import lib.*
@SinceKotlin("2.1") class New
@Deprecated("", level = DeprecationLevel.HIDDEN) class Gone
class Plain
typealias OfPlain = Plain
typealias OfNew = New
typealias OfGone = Gone
@SinceKotlin("2.2") typealias Newer = New
@SinceKotlin("2.0") typealias Older = New
@Deprecated("", level = DeprecationLevel.HIDDEN) typealias Hidden = Plain
@Deprecated("") typealias Warned = Plain
typealias OfFunction = () -> New
typealias OfMissing = Missing
class K {
    @SinceKotlin("2.3") typealias Member = Plain
    typealias PlainMember = New
}
"#,
    )]);
    let since = |major, minor| KotlinApiAvailability {
        property: Some(SinceKotlinVersion::new(major, minor, 0)),
        ..KotlinApiAvailability::ALWAYS
    };
    for (name, expected) in [
        ("OfPlain", KotlinApiAvailability::ALWAYS),
        ("OfNew", since(2, 1)),
        ("Newer", since(2, 2)),
        ("Older", since(2, 1)),
        ("Hidden", KotlinApiAvailability::ALWAYS),
        ("Warned", KotlinApiAvailability::ALWAYS),
        ("OfGone", KotlinApiAvailability::ALWAYS),
        ("OfFunction", KotlinApiAvailability::ALWAYS),
        ("OfMissing", KotlinApiAvailability::ALWAYS),
        ("K.Member", since(2, 3)),
        ("K.PlainMember", since(2, 1)),
        ("PublicTop", KotlinApiAvailability::ALWAYS),
        ("NewerTop", since(2, 2)),
    ] {
        let loc = alias_at(&world, "p/Use.kt", "", name);
        assert_eq!(
            type_alias_api_availability(world.db(), world.file("p/Use.kt"), loc),
            expected,
            "`{name}`"
        );
    }
}

/// A lookup that found a type parameter or nothing is neither an alias nor a
/// class.
#[test]
fn a_lookup_is_an_alias_or_a_class() {
    let world = World::new(&[("p/Use.kt", "package p\nclass C<T>\ntypealias A = Int\n")]);
    let site = world.at("p/Use.kt", "p:C").with_parameters(&["Q"]);
    for (name, alias, class) in [
        ("A", true, false),
        ("C", false, true),
        ("T", false, false),
        ("Q", false, false),
        ("Nowhere", false, false),
    ] {
        let found = site.found(name);
        assert_eq!(found.as_alias().is_some(), alias, "`{name}` as an alias");
        assert_eq!(found.as_class().is_some(), class, "`{name}` as a class");
    }
    assert_eq!(ClassifierLookup::Ambiguous.as_alias(), None);
    assert_eq!(ClassifierLookup::Ambiguous.as_class(), None);
}
