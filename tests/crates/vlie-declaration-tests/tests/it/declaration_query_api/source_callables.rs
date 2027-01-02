// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The source extensions of a receiver class, module by module.

use std::collections::BTreeMap;

use smol_str::SmolStr;
use vlie_declaration_index::{
    class_source_name, receiver_key, source_callables_named, source_extensions_on,
};
use vlie_library_index::ANY_RECEIVER;
use vlie_salsa::{Db, FileId, Language, ModuleAssignments, TestDb};

use super::{Archives, ClassFile, compile, library_class, refining, source_class};

/// Each extension on `receiver` as `<file>.<name>`.
fn on(db: &dyn Db, receiver: &str, name: Option<&str>) -> Vec<String> {
    source_extensions_on(db, receiver, name)
        .into_iter()
        .map(|(name, member)| format!("{}.{name}", member.file.index()))
        .collect()
}

fn assign(fixture: &mut TestDb, modules: &[(FileId, &str)]) {
    let modules: BTreeMap<FileId, SmolStr> = modules
        .iter()
        .map(|(file, module)| (*file, SmolStr::new(module)))
        .collect();
    let input = ModuleAssignments::new(fixture.db(), modules, BTreeMap::new());
    fixture.db_mut().set_module_assignments(input);
}

/// Those of one module are sorted by name, and a name asked for gives its
/// own ones from every module, overloads included.
#[test]
fn extensions_are_listed_by_module_and_name() {
    let mut fixture = TestDb::new();
    let (_, first) = fixture.add_kotlin(
        "package p\nclass C\nfun C.mid() {}\nfun C.zed() {}\nval C.abc: Int get() = 1\n\
         fun C.mid(a: Int) {}\nfun mid() {}\nfun abcd() {}\nclass Other\nfun Other.mid() {}",
    );
    let (_, same) = fixture.add_kotlin("package q\nimport p.C\nfun C.mid() {}\nfun C.low() {}");
    let (_, second) = fixture.add_kotlin("package r\nfun p.C.mid() {}\nfun p.C.abc() {}");
    let (_, without) = fixture.add_kotlin("package s\nfun mid() {}");
    fixture.seal_workspace();
    assign(
        &mut fixture,
        &[(first, "a"), (same, "a"), (second, "b"), (without, "c")],
    );
    let db = fixture.db();
    let all = on(db, "p.C", None);
    let (of_a, of_b) = all.split_at(6);
    assert_eq!(of_a, ["0.abc", "1.low", "0.mid", "0.mid", "1.mid", "0.zed"]);
    assert_eq!(of_b, ["2.abc", "2.mid"]);
    for (name, expected) in [
        ("abc", &["0.abc", "2.abc"][..]),
        ("low", &["1.low"]),
        ("mid", &["0.mid", "0.mid", "1.mid", "2.mid"]),
        ("zed", &["0.zed"]),
        ("abcd", &[]),
        ("ab", &[]),
        ("mi", &[]),
        ("zz", &[]),
        ("", &[]),
    ] {
        assert_eq!(on(db, "p.C", Some(name)), expected, "{name}");
    }
    assert_eq!(on(db, "p.Other", None), ["0.mid"]);
    assert!(on(db, "C", None).is_empty());
    assert!(on(db, "", None).is_empty());

    let found = source_extensions_on(db, "p.C", Some("abc"));
    let facts: Vec<(bool, bool, u32, String)> = found
        .iter()
        .map(|(_, member)| {
            let package = member.package.text(db).to_string();
            (
                member.is_extension,
                member.is_function,
                member.item_index,
                package,
            )
        })
        .collect();
    assert_eq!(
        facts,
        [(true, false, 3, "p".into()), (true, true, 1, "r".into())]
    );
}

/// A type parameter erases to `Any` whatever its bound is, and hides a class
/// of its name. Before a dot it hides none.
#[test]
fn a_type_parameter_receiver_is_any() {
    let mut fixture = TestDb::new();
    fixture.add_kotlin(
        "package p\nannotation class A\nclass T { class In }\nopen class Bound\n\
         fun <T> T.a() {}\nfun <T : Bound> T.b() {}\nfun <T> T?.c() {}\nfun <T> (@A T).d() {}\n\
         fun <T> (T & Any).e() {}\nval <T> T.f: Int get() = 1\nfun <U, T> T.g() {}\n\
         fun <T> T.In.h() {}\nfun T.i() {}\nfun <U> T.j() {}\nfun <U> p.T.k() {}\nfun <T> p.T.l() {}",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let any: Vec<String> = ('a'..='g').map(|name| format!("0.{name}")).collect();
    assert_eq!(on(db, ANY_RECEIVER, None), any);
    assert_eq!(on(db, "p.T.In", None), ["0.h"]);
    assert_eq!(on(db, "p.T", None), ["0.i", "0.j", "0.k", "0.l"]);
    assert!(on(db, "p.Bound", None).is_empty());
}

/// A receiver nothing declares, or that has no class, puts the extension
/// under no receiver. Its name is listed all the same.
#[test]
fn a_receiver_without_a_class_is_under_no_key() {
    let mut fixture = TestDb::new();
    fixture.add_kotlin(
        "package p\nclass C\nfun Gone.lost() {}\nfun C.Gone.lost() {}\nfun p.Gone.lost() {}\n\
         fun C.kept() {}\nfun .lost() {}",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    assert_eq!(on(db, "p.C", None), ["0.kept"]);
    for receiver in ["Gone", "p.Gone", "p.C.Gone", ANY_RECEIVER] {
        assert!(on(db, receiver, None).is_empty(), "{receiver}");
    }
    assert!(source_callables_named(db, "lost").len() >= 3);
}

/// Only top-level Kotlin declarations are in the table: no member, no Java
/// method, and nothing from a file without one.
#[test]
fn only_top_level_kotlin_extensions_count() {
    let mut fixture = TestDb::new();
    let (_, kotlin) = fixture.add_kotlin(
        "package p\nclass C\nclass Holder { fun C.member() {} }\ntypealias Alias = C\n\
         fun Alias.top() { fun C.local() {} }\nobject O { fun C.inObject() {} }",
    );
    let (_, java) = fixture.add_java("package p; class J { static void java(C receiver) {} }");
    let (_, empty) = fixture.add_kotlin("");
    let (_, script) = fixture.add_file_at(
        "/w/run.kts",
        "import p.C\nfun C.scripted() {}\nC().scripted()",
        Language::Kotlin,
    );
    fixture.seal_workspace();
    let unassigned = on(fixture.db(), "p.C", None);
    assign(
        &mut fixture,
        &[
            (kotlin, "a"),
            (java, "java"),
            (empty, "empty"),
            (script, "b"),
        ],
    );
    let db = fixture.db();
    assert!(on(db, "p.C", None).contains(&"0.top".to_owned()));
    for name in ["member", "local", "inObject", "java"] {
        assert!(on(db, "p.C", Some(name)).is_empty(), "{name}");
    }
    assert_eq!(on(db, "p.Alias", None), [""; 0]);
    // A module of its own changes nothing about what a file declares.
    let mut assigned = on(db, "p.C", None);
    let mut unassigned = unassigned;
    assigned.sort();
    unassigned.sort();
    assert_eq!(assigned, unassigned);
}

/// A source set that several targets compile declares its extension once.
#[test]
fn a_shared_source_set_declares_its_extension_once() {
    let mut fixture = TestDb::new();
    let (_, common) = fixture.add_kotlin("package p\nexpect class C\nfun C.shared() {}");
    let (_, jvm) = fixture.add_kotlin("package p\nactual class C\nfun C.own() {}");
    let (_, other) = fixture.add_kotlin("package p\nactual class C");
    fixture.seal_workspace();
    let files = [(common, "common"), (jvm, "jvm"), (other, "other")];
    compile(
        &mut fixture,
        &files,
        [
            ("common", refining(&[])),
            ("jvm", refining(&["common"])),
            ("other", refining(&["common"])),
        ],
    );
    for modules in [&["m", "m", "m"], &["common", "jvm", "other"]] {
        let of: Vec<(FileId, &str)> = [common, jvm, other]
            .into_iter()
            .zip(modules.iter().copied())
            .collect();
        assign(&mut fixture, &of);
        let db = fixture.db();
        assert_eq!(on(db, "p.C", Some("shared")), ["0.shared"], "{modules:?}");
        assert_eq!(on(db, "p.C", Some("own")), ["1.own"], "{modules:?}");
    }
}

/// A class has the key that the archives give its name: a nested one with
/// dots, a mapped JVM class the Kotlin name.
#[test]
fn a_class_is_keyed_by_its_source_name() {
    let mut fixture = TestDb::new();
    let (_, file) = fixture.add_kotlin("class K");
    fixture.seal_workspace();
    let db = fixture.db();
    for (package, path, name, key) in [
        ("p", &["C"][..], "p.C", "p.C"),
        (
            "p.q",
            &["C", "In", "Deep"],
            "p.q.C.In.Deep",
            "p.q.C.In.Deep",
        ),
        ("", &["C"], "C", "C"),
        ("", &["C", "In"], "C.In", "C.In"),
        ("p", &["Money$Bag"], "p.Money$Bag", "p.Money$Bag"),
        (
            "java.lang",
            &["String"],
            "java.lang.String",
            "kotlin.String",
        ),
        ("java.lang", &["Integer"], "java.lang.Integer", "kotlin.Int"),
        (
            "java.util",
            &["List"],
            "java.util.List",
            "kotlin.collections.List",
        ),
        (
            "java.util",
            &["Map", "Entry"],
            "java.util.Map.Entry",
            "kotlin.collections.Map.Entry",
        ),
        ("java.util", &["Date"], "java.util.Date", "java.util.Date"),
        ("kotlin", &["String"], "kotlin.String", "kotlin.String"),
        (
            "kotlin.jvm.functions",
            &["Function2"],
            "kotlin.jvm.functions.Function2",
            "kotlin.Function2",
        ),
    ] {
        for class in [
            library_class(db, package, path),
            source_class(db, file, package, path),
        ] {
            assert_eq!(class_source_name(db, class), name);
            assert_eq!(receiver_key(db, class), key);
        }
    }
}

/// A library class is a receiver like a source one, under the key of its
/// Kotlin name.
#[test]
fn a_library_receiver_is_found_by_its_kotlin_key() {
    let inner = [("java/util/Map$Entry", "java/util/Map", "Entry", 0x0609)];
    let [map, entry] = ["java/util/Map", "java/util/Map$Entry"].map(|name| ClassFile {
        inner: &inner,
        ..ClassFile::new(name)
    });
    let mut archives = Archives::new();
    archives.add("library.jar", &[map, entry, ClassFile::new("lib/Box")]);
    let mut fixture = TestDb::new();
    fixture.add_kotlin(
        "import lib.Box as Crate\nfun Crate.a() {}\nfun lib.Box.b() {}\nfun Box.c() {}\n\
         fun java.util.Map.Entry.d() {}",
    );
    fixture.seal_workspace();
    archives.install(&mut fixture);
    let db = fixture.db();
    assert_eq!(on(db, "lib.Box", None), ["0.a", "0.b"]);
    assert_eq!(on(db, "kotlin.collections.Map.Entry", None), ["0.d"]);
    assert!(on(db, "java.util.Map.Entry", None).is_empty());
}
