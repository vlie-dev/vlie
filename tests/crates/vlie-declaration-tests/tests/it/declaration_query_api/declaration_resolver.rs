// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The scope a written type is read in: the classes around it, and the type
//! parameters that can be seen from there.

use std::sync::Arc;

use vlie_declaration_index::declaration_resolver::{class_named, nested_type_in, supertypes_in};
use vlie_declaration_index::{ClassViewKey, DirectSupertypes, TypeParameterScope, TypeScope};
use vlie_item_tree::{Item, ItemTree, MemberItem, TypeRef};
use vlie_salsa::{Db, FileId, TestDb, TypeId};

use super::{
    Archives, ClassFile, cancel_at_each_query, compile, depending, id, library_class, reading,
    shown, source_class,
};

const SCOPES: [TypeParameterScope; 3] = [
    TypeParameterScope::All,
    TypeParameterScope::Captured,
    TypeParameterScope::Hidden,
];

fn tree(db: &dyn Db, file: FileId) -> &Arc<ItemTree> {
    vlie_item_tree::queries::item_tree(db, db.lookup_file(file).unwrap())
}

/// The type of the field or property `name` of the top-level class `Types`.
fn written<'a>(db: &'a dyn Db, file: FileId, name: &str) -> &'a TypeRef {
    let class = tree(db, file)
        .items
        .iter()
        .find_map(|item| match item {
            Item::Class(class) if class.name.as_ref()?.as_str() == "Types" => Some(class),
            _ => None,
        })
        .unwrap();
    class
        .members
        .iter()
        .find_map(|member| match member {
            MemberItem::Field(field) if field.name.as_str() == name => Some(&field.type_ref),
            MemberItem::Property(property) if property.name.as_str() == name => {
                property.type_ref.as_ref()
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("no {name}"))
}

/// Java sees an outer class's type variables from anywhere within it
/// (JLS 6.3), Kotlin only those of classes it captures.
#[test]
fn a_file_starts_in_the_scope_of_its_language() {
    let mut fixture = TestDb::new();
    let (_, java) = fixture.add_java("class J {}");
    let (_, kotlin) = fixture.add_kotlin("class K");
    fixture.seal_workspace();
    let db = fixture.db();
    let of = |file| TypeParameterScope::for_file(db, file);
    assert_eq!(of(java), TypeParameterScope::All);
    assert_eq!(of(kotlin), TypeParameterScope::Captured);
    assert_eq!(of(FileId::new(99)), TypeParameterScope::All);

    assert_eq!(
        SCOPES.map(TypeParameterScope::includes),
        [true, true, false]
    );
    let hidden = [
        TypeParameterScope::All,
        TypeParameterScope::Hidden,
        TypeParameterScope::Hidden,
    ];
    assert_eq!(SCOPES.map(TypeParameterScope::without_capture), hidden);
    assert_eq!(SCOPES.map(TypeParameterScope::for_qualifier), hidden);
}

/// Only the first name of a qualified type is a qualifier. An annotation in
/// front changes nothing.
#[test]
fn a_head_before_a_dot_is_read_as_a_qualifier() {
    let mut fixture = TestDb::new();
    let (_, file) = fixture.add_kotlin(
        "annotation class A\n\
         class Types { val simple: T = x; val dotted: T.In = x; val marked: @A T.In = x\n\
         val nullable: T.In? = x; val action: (T.In) -> T = x; val of: T<p.In> = x }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    for (name, qualified) in [
        ("simple", false),
        ("dotted", true),
        ("marked", true),
        ("nullable", true),
        ("action", false),
        ("of", false),
    ] {
        for scope in SCOPES {
            let expected = if qualified {
                scope.for_qualifier()
            } else {
                scope
            };
            assert_eq!(scope.at_head(written(db, file, name)), expected, "{name}");
        }
    }
}

/// An inner class captures the parameters around it, and any other class
/// does not. Once they are gone no class further out brings them back.
#[test]
fn a_class_that_is_not_inner_ends_the_capture() {
    use TypeParameterScope::{All, Captured, Hidden};
    let text = "class Out<T> { inner class In { inner class Deep }\n class Static { inner class Deep }\n\
                interface I\n object O\n companion object }";
    let mut fixture = TestDb::new();
    let (_, file) = fixture.add_kotlin(text);
    let (_, java) = fixture.add_java("class J<T> { class In {} static class Static {} }");
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, file);
    for (path, expected) in [
        (&["Out"][..], Hidden),
        (&["Out", "In"], Captured),
        (&["Out", "In", "Deep"], Captured),
        (&["Out", "Static"], Hidden),
        (&["Out", "Static", "Deep"], Captured),
        (&["Out", "I"], Hidden),
        (&["Out", "O"], Hidden),
        (&["Out", "Companion"], Hidden),
        // Nothing says that a class without a declaration is static.
        (&["Out", "Gone"], Captured),
    ] {
        let class = source_class(db, file, "", path);
        for view in [view, view.declared(), ClassViewKey::POOL] {
            assert_eq!(Captured.outside(db, view, class), expected, "{path:?}");
            assert_eq!(Hidden.outside(db, view, class), Hidden);
            assert_eq!(All.outside(db, view, class), All);
        }
    }
    let of_java = |name| source_class(db, java, "", &["J", name]);
    assert_eq!(Captured.outside(db, view, of_java("In")), Captured);
    assert_eq!(Captured.outside(db, view, of_java("Static")), Hidden);

    let around = |paths: &[&[&str]], scope: TypeParameterScope| {
        let classes: Vec<TypeId<'_>> = paths
            .iter()
            .map(|path| source_class(db, file, "", path))
            .collect();
        let found: Vec<(TypeId<'_>, TypeParameterScope)> =
            scope.classes(db, view, &classes).collect();
        assert!(found.iter().map(|(class, _)| *class).eq(classes));
        found
            .into_iter()
            .map(|(_, scope)| scope)
            .collect::<Vec<_>>()
    };
    let inner: &[&[&str]] = &[&["Out", "In", "Deep"], &["Out", "In"], &["Out"]];
    let broken: &[&[&str]] = &[&["Out", "Static", "Deep"], &["Out", "Static"], &["Out"]];
    assert_eq!(around(inner, Captured), [Captured; 3]);
    assert_eq!(around(broken, Captured), [Captured, Captured, Hidden]);
    assert_eq!(around(broken, All), [All; 3]);
    assert_eq!(around(inner, Hidden), [Hidden; 3]);
    assert!(around(&[], Captured).is_empty());
}

/// A header sees what its class captures. Its own parameters hide a class of
/// the same name, and in Java those before a dot too (JLS 6.5.5.2).
#[test]
fn a_header_is_read_with_its_own_parameters() {
    let mut fixture = TestDb::new();
    let (_, kotlin) = fixture.add_kotlin(
        "annotation class A\nclass Out<T> { inner class In<P>; class Static<P> }\n\
         class Types { val p: P = x; val dotted: P.In = x; val other: Q = x\n\
         val of: Q<P> = x; val marked: @A P? = x; val action: () -> P = x; val head: Q.P = x }",
    );
    let (_, java) = fixture.add_java(
        "class J<T> { static class Static<P> {} } class Types { P p; P.In dotted; Q other; \
         Q<P> of; @A P marked; P[] action; Q.P head; int primitive; }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let (kotlin_out, java_out) = (
        [source_class(db, kotlin, "", &["Out"])],
        [source_class(db, java, "", &["J"])],
    );
    let own = ["P", "R"];
    let of_kotlin = |name| {
        let owner = source_class(db, kotlin, "", &["Out", name]);
        TypeScope::for_header(db, kotlin, owner, &kotlin_out, &own)
    };
    let nested = source_class(db, java, "", &["J", "Static"]);
    let of_java = TypeScope::for_header(db, java, nested, &java_out, &own);
    let parameters = [of_kotlin("In"), of_kotlin("Static"), of_java].map(|s| s.type_parameters);
    assert_eq!(
        parameters,
        [
            TypeParameterScope::Captured,
            TypeParameterScope::Hidden,
            TypeParameterScope::All
        ]
    );
    assert_eq!(of_java.header, Some(nested));
    assert_eq!(of_java.enclosing, java_out);
    for (name, in_kotlin, in_java) in [
        ("p", true, true),
        ("dotted", false, true),
        ("other", false, false),
        ("of", false, false),
        ("marked", true, true),
        ("action", false, false),
        ("head", false, false),
    ] {
        for owner in ["In", "Static"] {
            let found = of_kotlin(owner).shadows_head(written(db, kotlin, name));
            assert_eq!(found, in_kotlin, "{name} of {owner}");
        }
        assert_eq!(
            of_java.shadows_head(written(db, java, name)),
            in_java,
            "{name}"
        );
    }
    assert!(!of_java.shadows_head(written(db, java, "primitive")));
    let body = TypeScope::in_classes(db, java, &java_out);
    assert_eq!((body.header, body.own_parameters.len()), (None, 0));
    assert_eq!(body.type_parameters, TypeParameterScope::All);
    assert!(!body.shadows_head(written(db, java, "p")));
}

/// The class a name means where it is written: a member of the classes
/// around it, innermost first and inherited ones too (JLS 6.4.1), then what
/// the file imports.
#[test]
fn a_written_name_means_the_nearest_class() {
    let mut fixture = TestDb::new();
    fixture.add_java("package q; public class Import {} ");
    fixture.add_java("package q; public class Base { public static class Kept {} }");
    let (_, file) = fixture.add_java(
        "package p; import q.Import; \
         class Out<T> extends q.Base { class In { class Near {} } class Near {} class T {} \
           static class Import {} } \
         class Near {} class Free {} \
         class Types<V> { Near near; Kept kept; Import imported; Free free; q.Import full; \
           Out.Near dotted; V variable; T shadow; Gone gone; int primitive; Free[] array; }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let class = |path: &[&str]| source_class(db, file, "p", path);
    let (out, inner) = (class(&["Out"]), class(&["Out", "In"]));
    let (nearest, outer) = ([inner, out], [out]);
    for (name, in_nearest, in_outer, outside) in [
        ("near", "2:p.Out.In.Near", "2:p.Out.Near", "2:p.Near"),
        ("kept", "1:q.Base.Kept", "1:q.Base.Kept", "-"),
        ("imported", "2:p.Out.Import", "2:p.Out.Import", "0:q.Import"),
        ("free", "2:p.Free", "2:p.Free", "2:p.Free"),
        ("full", "0:q.Import", "0:q.Import", "0:q.Import"),
        ("dotted", "2:p.Out.Near", "2:p.Out.Near", "2:p.Out.Near"),
        ("gone", "-", "-", "-"),
        ("primitive", "-", "-", "-"),
        ("array", "-", "-", "-"),
    ] {
        for (enclosing, expected) in [
            (&nearest[..], in_nearest),
            (&outer, in_outer),
            (&[], outside),
        ] {
            let scope = TypeScope::in_classes(db, file, enclosing);
            let found = class_named(db, scope, written(db, file, name));
            let found = found.map_or("-".to_owned(), |class| shown(db, class));
            assert_eq!(found, expected, "{name} in {} classes", enclosing.len());
        }
    }
    // The header's own parameter hides the class, and no other name.
    let near = ["Near"];
    let header = TypeScope::for_header(db, file, inner, &outer, &near);
    assert_eq!(class_named(db, header, written(db, file, "near")), None);
    let dotted = class_named(db, header, written(db, file, "dotted")).unwrap();
    assert_eq!(shown(db, dotted), "2:p.Out.Near");
}

/// The superclass comes before the interfaces, which keep the order they are
/// written in, from either end.
#[test]
fn supertypes_are_listed_superclass_first() {
    let mut fixture = TestDb::new();
    let (_, file) = fixture.add_java(
        "class Base {} interface I {} interface J {} class C extends Base implements J, I {} \
         interface K extends I, J {} class Lost extends Gone implements I {}",
    );
    fixture.seal_workspace();
    let mut archives = Archives::new();
    archives.add("object.jar", &[ClassFile::new("java/lang/Object")]);
    archives.install(&mut fixture);
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, file);
    for (name, superclass, all, complete) in [
        ("C", Some("0:Base"), &["0:Base", "0:J", "0:I"][..], true),
        (
            "Base",
            Some("lib:java.lang.Object"),
            &["lib:java.lang.Object"],
            true,
        ),
        // An implicit superclass stands in for no written one.
        ("Lost", None, &["0:I"], false),
    ] {
        let found = supertypes_in(db, view, source_class(db, file, "", &[name]));
        assert_eq!(
            found.superclass.map(|tid| shown(db, tid)).as_deref(),
            superclass,
            "{name}"
        );
        assert_eq!(super::shown_all(db, found.iter()), all);
        let mut back = super::shown_all(db, found.iter().rev());
        back.reverse();
        assert_eq!(back, all);
        assert_eq!(found.complete, complete, "{name}");
    }
    let k = supertypes_in(db, view, source_class(db, file, "", &["K"]));
    assert_eq!(
        super::shown_all(db, k.interfaces.iter().copied()),
        ["0:I", "0:J"]
    );
    let none = DirectSupertypes::default();
    assert_eq!(none.iter().next(), None);
    assert!(!none.complete);
}

/// An inherited member type is found through the supertypes the view reads,
/// so two compilations can find two classes.
#[test]
fn an_inherited_member_type_follows_the_view() {
    let mut archives = Archives::new();
    let member = ("p/Base$In", "p/Base", "In", 0x0009);
    let inner = [member];
    let [with, class] = ["p/Base", "p/Base$In"].map(|name| ClassFile {
        inner: &inner,
        ..ClassFile::new(name)
    });
    let sub = ClassFile::extending("p/Sub", "p/Base");
    let full = archives.add("full.jar", &[with, class, sub.clone()]);
    let bare = archives.add("bare.jar", &[ClassFile::new("p/Base"), sub]);
    let mut fixture = TestDb::new();
    fixture.seal_workspace();
    archives.install(&mut fixture);
    compile(
        &mut fixture,
        &[],
        [("full", reading(&[&full])), ("bare", reading(&[&bare]))],
    );
    let db = fixture.db();
    let sub = library_class(db, "p", &["Sub"]);
    let base = library_class(db, "p", &["Base"]);
    let of = |name| ClassViewKey::of_compilation(db, id(name));
    for (view, class, name, expected) in [
        (of("full"), sub, "In", Some("lib:p.Base.In")),
        (of("full"), base, "In", Some("lib:p.Base.In")),
        (of("full"), sub, "Out", None),
        (of("bare"), sub, "In", None),
        (of("bare"), base, "In", None),
    ] {
        let found = nested_type_in(db, view, class, name).map(|tid| shown(db, tid));
        assert_eq!(found.as_deref(), expected, "{name} of {}", shown(db, class));
    }
}

/// Classes that inherit each other and import each other's members give an
/// answer wherever the read is cancelled.
#[test]
fn a_cancelled_lookup_through_a_cycle_is_made_again() {
    let prepare = |fixture: &mut TestDb| {
        let (_, a) = fixture.add_java(
            "package p; import static p.B.*; public class A extends B { \
             public static class OfA {} }",
        );
        let (_, b) = fixture.add_java(
            "package p; import static p.A.*; public class B extends A { \
             public static class OfB {} }",
        );
        fixture.seal_workspace();
        compile(
            fixture,
            &[(a, "a"), (b, "b")],
            [("a", depending(&["b"])), ("b", depending(&["a"]))],
        );
    };
    let queries = cancel_at_each_query(prepare, |db| {
        let a = source_class(db, FileId::new(0), "p", &["A"]);
        let view = ClassViewKey::of_file(db, FileId::new(0));
        let member = |name| nested_type_in(db, view, a, name).map(|tid| shown(db, tid));
        let found = [member("OfA"), member("OfB"), member("Gone")];
        assert_eq!(
            found,
            [Some("0:p.A.OfA".into()), Some("1:p.B.OfB".into()), None]
        );
        found
    });
    assert!(queries > 3, "{queries}");
}
