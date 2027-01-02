// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Member types, the classes around them and companions.

use vlie_declaration_index::{
    ClassViewKey, NestedLookup, companion_type_id, companion_type_id_in, declared_nested_type_id,
    declared_nested_type_id_in, declared_nested_type_names_in, enclosing_class_type_id,
    enclosing_class_type_id_in, enclosing_instance_class, enclosing_instance_class_in,
    locate_class_path, navigate_class_item, source_declarations,
};
use vlie_salsa::{DeclOrigin, FileId, FqName, TestDb, TypeId};

use super::{
    Archives, ClassFile, PUBLIC, STATIC, compile, library_class, reading, shown, source_class,
};

/// A class path starts at a top-level class. A member class of the same
/// name elsewhere is another class.
#[test]
fn a_class_path_is_followed_from_the_top() {
    let mut fixture = TestDb::new();
    let (file, _) = fixture.add_java(
        "interface Other {} class A { int f; class B { void m() {} class A { class Deep {} } } } \
         class B { class C {} }",
    );
    fixture.seal_workspace();
    let tree = source_declarations(fixture.db(), file);
    for (path, place) in [
        (&["A"][..], Some((1, &[][..]))),
        (&["B"], Some((2, &[]))),
        (&["A", "B"], Some((1, &[1]))),
        (&["A", "B", "A"], Some((1, &[1, 1]))),
        (&["A", "B", "A", "Deep"], Some((1, &[1, 1, 0]))),
        (&["B", "C"], Some((2, &[0]))),
        (&["A", "C"], None),
        (&["Deep"], None),
        (&["A", "B", "C"], None),
        (&["A", "f"], None),
        (&["a"], None),
        (&[], None),
    ] {
        let names: Vec<smol_str::SmolStr> = path.iter().map(|name| (*name).into()).collect();
        let found = locate_class_path(tree, &names);
        assert_eq!(
            found.as_ref().map(|loc| (loc.top_level, &loc.nesting[..])),
            place,
            "{path:?}"
        );
        if let Some(loc) = found {
            let class = navigate_class_item(tree, &loc).unwrap();
            assert_eq!(
                class.name.as_ref().map(|name| name.as_str()),
                path.last().copied()
            );
        }
    }
}

/// A source class declares the member classes of its own body, in any file
/// that declares the class, and no inherited one.
#[test]
fn a_source_class_declares_the_members_of_its_body() {
    let mut fixture = TestDb::new();
    let (_, file) = fixture.add_java(
        "class Base { class Inherited {} } \
         class C extends Base { class Z {} interface A {} int B; void m() { class Local {} } }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let class = source_class(db, file, "", &["C"]);
    let names = |tid| declared_nested_type_names_in(db, ClassViewKey::POOL, tid);
    assert_eq!(names(class), ["A", "Z"]);
    for (name, declared) in [
        ("A", true),
        ("Z", true),
        ("B", false),
        ("Local", false),
        ("Inherited", false),
        ("C", false),
    ] {
        let found = declared_nested_type_id(db, class, name);
        assert_eq!(
            found,
            declared.then(|| source_class(db, file, "", &["C", name])),
            "{name}"
        );
    }
    // The answer of a lookup through the class, by whether it declares it.
    let member = source_class(db, file, "", &["C", "A"]);
    for (lookup, tid) in [
        (NestedLookup::Declared(member), Some(member)),
        (
            NestedLookup::Inherited {
                type_id: member,
                declaring: class,
            },
            Some(member),
        ),
        (NestedLookup::Absent, None),
    ] {
        assert_eq!(lookup.type_id(), tid);
    }
    let error = TypeId::new(db, DeclOrigin::Error, FqName::from_segments("", &["C"]));
    for missing in [
        source_class(db, file, "", &["Gone"]),
        source_class(db, FileId::new(9), "", &["C"]),
        error,
    ] {
        assert!(names(missing).is_empty(), "{}", shown(db, missing));
        assert!(declared_nested_type_id(db, missing, "A").is_none());
    }
    assert!(
        names(library_class(db, "", &["C"])).is_empty(),
        "no classpath"
    );
}

/// Member-class identity follows InnerClasses, including literal dollars
/// and names written with backticks in Kotlin. A name with the same binary
/// prefix can instead belong to a top-level class.
#[test]
fn a_library_class_declares_the_member_classes_its_reader_has() {
    let outer = ClassFile {
        inner: &[
            ("p/Outer$Lost", "p/Outer", "Lost", PUBLIC),
            ("p/Outer$Both", "p/Outer", "Both", PUBLIC),
            ("p/Outer$With$Dollar", "p/Outer", "With$Dollar", PUBLIC),
            ("p/Outer$1named", "p/Outer", "1named", PUBLIC),
        ],
        ..ClassFile::new("p/Outer")
    };
    let mut archives = Archives::new();
    let first = archives.add(
        "first.jar",
        &[
            outer,
            ClassFile {
                inner: &[("p/Outer$Both", "p/Outer", "Both", PUBLIC)],
                ..ClassFile::new("p/Outer$Both")
            },
            ClassFile {
                inner: &[("p/Outer$Both$Deep", "p/Outer$Both", "Deep", PUBLIC)],
                ..ClassFile::new("p/Outer$Both$Deep")
            },
            ClassFile {
                inner: &[("p/Outer$With$Dollar", "p/Outer", "With$Dollar", PUBLIC)],
                ..ClassFile::new("p/Outer$With$Dollar")
            },
            ClassFile {
                inner: &[("p/Outer$1named", "p/Outer", "1named", PUBLIC)],
                ..ClassFile::new("p/Outer$1named")
            },
            ClassFile::new("p/Outer$TopLevel"),
            ClassFile::new("p/Outer$1"),
            ClassFile::new("p/Outer$1Local"),
            ClassFile::new("p/Outer$"),
            ClassFile::new("p/OuterMost$No"),
            ClassFile::new("q/Outer$Elsewhere"),
        ],
    );
    let second = archives.add(
        "second.jar",
        &[
            ClassFile::new("p/Outer"),
            ClassFile {
                inner: &[("p/Outer$Second", "p/Outer", "Second", PUBLIC)],
                ..ClassFile::new("p/Outer$Second")
            },
        ],
    );
    let mut fixture = TestDb::new();
    let (_, java) = fixture.add_java("class J {}");
    let (_, kotlin) = fixture.add_kotlin("class K");
    let (_, newer) = fixture.add_java("class N {}");
    fixture.seal_workspace();
    archives.install(&mut fixture);
    compile(
        &mut fixture,
        &[(java, "java"), (kotlin, "kotlin"), (newer, "newer")],
        [
            ("java", reading(&[&first])),
            ("kotlin", reading(&[&first, &second])),
            ("newer", reading(&[&second])),
        ],
    );
    let db = fixture.db();
    let tid = library_class(db, "p", &["Outer"]);
    for (view, expected) in [
        (
            ClassViewKey::of_file(db, java),
            &["1named", "Both", "Lost", "With$Dollar"][..],
        ),
        (
            ClassViewKey::of_file(db, kotlin),
            &["1named", "Both", "Second", "With$Dollar"],
        ),
        (ClassViewKey::of_file(db, newer), &["Second"]),
        (
            ClassViewKey::POOL,
            &["1named", "Both", "Lost", "Second", "With$Dollar"],
        ),
    ] {
        let names = declared_nested_type_names_in(db, view, tid);
        assert_eq!(names, expected);
        for name in [
            "Both",
            "Lost",
            "Second",
            "Gone",
            "1named",
            "With$Dollar",
            "TopLevel",
            "1Local",
        ] {
            assert_eq!(
                declared_nested_type_id_in(db, view, tid, name),
                expected
                    .contains(&name)
                    .then(|| library_class(db, "p", &["Outer", name])),
                "{name}"
            );
        }
    }
    let both = library_class(db, "p", &["Outer", "Both"]);
    let deep = declared_nested_type_names_in(db, ClassViewKey::POOL, both);
    assert_eq!(deep, ["Deep"]);
}

/// The class around a member class is read from the same place, and a
/// library one only where its reader has both.
#[test]
fn a_member_class_has_the_class_around_it() {
    let inner = [("p/Outer$In", "p/Outer", "In", PUBLIC)];
    let nested = [("p/Outer$Static", "p/Outer", "Static", PUBLIC | STATIC)];
    let mut archives = Archives::new();
    let whole = archives.add(
        "whole.jar",
        &[
            ClassFile::new("p/Outer"),
            ClassFile {
                inner: &inner,
                ..ClassFile::new("p/Outer$In")
            },
            ClassFile {
                inner: &nested,
                ..ClassFile::new("p/Outer$Static")
            },
        ],
    );
    let part = archives.add(
        "part.jar",
        &[ClassFile {
            inner: &inner,
            ..ClassFile::new("p/Outer$In")
        }],
    );
    let mut fixture = TestDb::new();
    let (_, java) = fixture
        .add_java("class J { class In { class Deeper {} } static class Static {} interface I {} }");
    let (_, kotlin) = fixture.add_kotlin("class K { inner class In; class Nested }");
    let (_, partial) = fixture.add_java("class P {}");
    let (_, neither) = fixture.add_java("class N {}");
    fixture.seal_workspace();
    archives.install(&mut fixture);
    compile(
        &mut fixture,
        &[(java, "whole"), (partial, "part"), (neither, "neither")],
        [
            ("whole", reading(&[&whole])),
            ("part", reading(&[&part])),
            ("neither", reading(&[])),
        ],
    );
    let db = fixture.db();
    // Each type with the class around it, and with the one whose instance
    // it needs (JLS 8.1.3).
    for (tid, around, needs) in [
        (source_class(db, java, "", &["J"]), None, None),
        (
            source_class(db, java, "", &["J", "In"]),
            Some("0:J"),
            Some("0:J"),
        ),
        (
            source_class(db, java, "", &["J", "In", "Deeper"]),
            Some("0:J.In"),
            Some("0:J.In"),
        ),
        (
            source_class(db, java, "", &["J", "Static"]),
            Some("0:J"),
            None,
        ),
        (source_class(db, java, "", &["J", "I"]), Some("0:J"), None),
        (
            source_class(db, kotlin, "", &["K", "In"]),
            Some("1:K"),
            Some("1:K"),
        ),
        (
            source_class(db, kotlin, "", &["K", "Nested"]),
            Some("1:K"),
            None,
        ),
        (library_class(db, "p", &["Outer"]), None, None),
        (
            library_class(db, "p", &["Outer", "In"]),
            Some("lib:p.Outer"),
            Some("lib:p.Outer"),
        ),
        (
            library_class(db, "p", &["Outer", "Static"]),
            Some("lib:p.Outer"),
            None,
        ),
        (library_class(db, "p", &["Outer", "Gone"]), None, None),
        (library_class(db, "p", &[]), None, None),
    ] {
        let named = |found: Option<TypeId<'_>>| found.map(|tid| shown(db, tid));
        assert_eq!(
            named(enclosing_class_type_id(db, tid)).as_deref(),
            around,
            "{}",
            shown(db, tid)
        );
        assert_eq!(
            named(enclosing_instance_class(db, tid)).as_deref(),
            needs,
            "{}",
            shown(db, tid)
        );
    }
    let tid = library_class(db, "p", &["Outer", "In"]);
    for (from, found) in [(java, true), (partial, false), (neither, false)] {
        let view = ClassViewKey::of_file(db, from);
        assert_eq!(enclosing_class_type_id_in(db, view, tid).is_some(), found);
        assert_eq!(enclosing_instance_class_in(db, view, tid).is_some(), found);
    }
    let local = TypeId::new(
        db,
        DeclOrigin::Error,
        FqName::from_segments("", &["A", "B"]),
    );
    assert!(enclosing_class_type_id(db, local).is_none());
}

/// A companion keeps its own name and is found through its class alone.
#[test]
fn a_companion_is_the_member_its_class_names() {
    let mut fixture = TestDb::new();
    let (_, kotlin) = fixture.add_kotlin(
        "class Plain { object Companion }\n\
         class Default { companion object }\n\
         class Named { companion object Factory; class Nested { companion object } }\n\
         class None",
    );
    let (_, java) = fixture.add_java("class J { class Companion {} }");
    fixture.seal_workspace();
    let db = fixture.db();
    for (tid, expected) in [
        (source_class(db, kotlin, "", &["Plain"]), None),
        (
            source_class(db, kotlin, "", &["Default"]),
            Some("0:Default.Companion"),
        ),
        (
            source_class(db, kotlin, "", &["Named"]),
            Some("0:Named.Factory"),
        ),
        (
            source_class(db, kotlin, "", &["Named", "Nested"]),
            Some("0:Named.Nested.Companion"),
        ),
        (source_class(db, kotlin, "", &["None"]), None),
        (source_class(db, kotlin, "", &["Gone"]), None),
        (source_class(db, java, "", &["J"]), None),
        (library_class(db, "p", &["Gone"]), None),
    ] {
        let found = companion_type_id(db, tid);
        assert_eq!(
            found.map(|tid| shown(db, tid)).as_deref(),
            expected,
            "{}",
            shown(db, tid)
        );
        let of_file = companion_type_id_in(db, ClassViewKey::of_file(db, kotlin), tid);
        assert_eq!(of_file, found, "{}", shown(db, tid));
    }
}
