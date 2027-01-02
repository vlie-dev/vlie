// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin's imports: what each binds, what it brings in on demand and what
//! kotlinc 2.5.0 reports for the same line beside the same declarations.

use crate::import_support::{kinds, member, reports, singles, stars};
use std::collections::BTreeMap;
use vlie_core::TargetPlatform;
use vlie_declaration_index::KotlinApiUseSite;
use vlie_declaration_resolution::resolve::{ImportLookup, resolve_name_via_import_map};
use vlie_declaration_resolution::{Namespace, ResolvedName, file_import_map};
use vlie_salsa::{Compilation, CompilationId, FileCompilations, SourceFile, TestDb};

const KOTLIN: &[&str] = &[
    "package a\n\
     class X { class N; class More { class Deep }; fun inst() = 1; val p = 1\n\
         companion object { fun comp() = 1; private fun hidComp() = 1 } }\n\
     object O : Base() { private fun hid() = 1; private val hidVal = 1; fun pub() = 1\n\
         fun over(a: Int) = 1; private fun over(a: String) = 1; class N; private class HidN }\n\
     open class Base { fun inherited() = 1; private fun hidInherited() = 1; class BaseN }\n\
     class Sub : Base()\n\
     enum class E { ONE; companion object Q { fun q() = 1 } }\n\
     private class Priv { class N { companion object { const val K = 1 } }\n\
         companion object { fun c() = 1 } }\n\
     private object PrivO { fun f() = 1 }\n\
     fun both(a: Int) = 1\n\
     class both\n\
     private fun hidFun() = 1\n\
     private val hidVal = 1\n\
     private fun mixed() = 1\n\
     fun mixed(a: Int) = 1\n\
     typealias OA = O\n\
     typealias XA = X\n\
     typealias EA = E\n\
     typealias Fn = () -> Unit\n\
     private typealias PA = O",
    "package b\nclass X\ntypealias XA = a.X\nfun top() = 1\nval prop = 1",
    "class InRoot { class N }\nfun rootFun() = 1",
];

const JAVA: &str = "package j; public class J { \
     private static int PRIV; static int PKG; protected static int PROT; public static int PUB; \
     public int inst; public static void over(int a) {} private static void over() {} \
     private static class NP { static int q; } static class PK { public static int q; } \
     public static class PUBC {} private static int Two; public static class Two {} \
     public interface I { int C = 1; class T { public static int z; } static void sm() {} } \
     public static class Child extends J {} }";

fn kotlin(user: &str) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    for source in KOTLIN {
        db.add_kotlin(source);
    }
    db.add_java(JAVA);
    let (file, _) = db.add_kotlin(user);
    db.seal_workspace();
    (db, file)
}

/// Check what each line of imports, in a file of its own in package `u`,
/// binds and reports.
fn check(cases: &[(&str, &[&str], &[&str])]) {
    let mut wrong = Vec::new();
    for &(imports, bound, reported) in cases {
        let user = format!("package u; {imports}");
        let (db, file) = kotlin(&user);
        let map = file_import_map(db.db(), file);
        let found = (singles(db.db(), &map), reports(&user, &map.diagnostics));
        if found.0 != bound || found.1 != reported {
            wrong.push(format!(
                "{imports}\n  expected {bound:?} {reported:?}\n  found    {:?} {:?}",
                found.0, found.1
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Check what each on-demand import, in a file of its own, brings in and
/// reports.
fn check_stars(cases: &[(&str, &[&str], &[&str])]) {
    let mut wrong = Vec::new();
    for &(imports, imported, reported) in cases {
        let user = format!("package u; {imports}");
        let (db, file) = kotlin(&user);
        let map = file_import_map(db.db(), file);
        let found = (
            stars(db.db(), &map.on_demand[..map.first_implicit]),
            reports(&user, &map.diagnostics),
        );
        if found.0 != imported || found.1 != reported {
            wrong.push(format!(
                "{imports}\n  expected {imported:?} {reported:?}\n  found    {:?} {:?}",
                found.0, found.1
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn an_import_binds_every_top_level_declaration_of_the_name() {
    check(&[
        ("import a.X", &["X -> a.X"], &[]),
        ("import a.X as Y", &["Y -> a.X"], &[]),
        (
            "import b.top; import b.prop",
            &["prop -> b.#prop", "top -> b.#top(0)"],
            &[],
        ),
        ("import b.top as t", &["t -> b.#top(0)"], &[]),
        ("import a.both", &["both -> a.both, a.#both(1)"], &[]),
        (
            "import a.OA; import a.Fn",
            &["Fn -> alias", "OA -> alias"],
            &[],
        ),
        (
            "import InRoot; import rootFun",
            &["InRoot -> InRoot", "rootFun -> #rootFun(0)"],
            &[],
        ),
        ("import InRoot.N", &["N -> InRoot.N"], &[]),
    ]);
}

#[test]
fn an_import_of_nothing_known_binds_nothing() {
    check(&[
        ("import a.Gone", &[], &["K03001@12 a.Gone"]),
        ("import gone.X", &[], &["K03001@12 gone.X"]),
        ("import a.X.gone", &[], &["K03001@12 a.X.gone"]),
        ("import a.X.N.gone as g", &[], &["K03001@12 a.X.N.gone"]),
        ("import a.O.gone", &[], &["K03001@12 a.O.gone"]),
        ("import gone", &[], &["K03001@12 gone"]),
        // A companion's members take the companion's name.
        ("import a.X.comp", &[], &["K03001@12 a.X.comp"]),
        // A class doesn't give the nested classes it inherits.
        ("import a.Sub.BaseN", &[], &["K03001@12 a.Sub.BaseN"]),
        ("import a.O.BaseN", &[], &["K03001@12 a.O.BaseN"]),
        ("import j.J.Child.PUBC", &[], &["K03001@12 j.J.Child.PUBC"]),
        ("import a", &[], &["K03002@12"]),
        ("import b", &[], &["K03002@12"]),
    ]);
}

#[test]
fn a_class_gives_its_nested_classes_and_an_object_its_members_too() {
    check(&[
        (
            "import a.X.N; import a.X.More.Deep",
            &["Deep -> a.X.More.Deep", "N -> a.X.N"],
            &[],
        ),
        ("import a.X.Companion", &["Companion -> a.X.Companion"], &[]),
        (
            "import a.X.Companion.comp",
            &["comp -> a.X.Companion#comp(0)"],
            &[],
        ),
        (
            "import a.O.pub; import a.O.N",
            &["N -> a.O.N", "pub -> a.O#pub(0)"],
            &[],
        ),
        (
            "import a.O.inherited",
            &["inherited -> a.Base#inherited(0)"],
            &[],
        ),
        (
            "import a.E.ONE; import a.E.Q.q",
            &["ONE -> a.E#ONE", "q -> a.E.Q#q(0)"],
            &[],
        ),
        // A private nested class is asked for its access only at a use.
        ("import a.O.HidN", &["HidN -> a.O.HidN"], &[]),
        ("import j.J.NP", &["NP -> j.J.NP"], &[]),
    ]);
}

#[test]
fn a_member_that_takes_an_instance_cannot_be_imported() {
    check(&[
        ("import a.X.inst", &[], &["K03003@12 inst"]),
        ("import a.X.p", &[], &["K03003@12 p"]),
        ("import a.X.inst as i", &[], &["K03003@12 inst"]),
        ("import a.Sub.inherited", &[], &["K03003@12 inherited"]),
        ("import a.XA.inst", &[], &["K03003@12 inst"]),
        ("import j.J.inst", &[], &["K03003@12 inst"]),
    ]);
}

#[test]
fn a_java_class_gives_its_static_members() {
    check(&[
        (
            "import j.J.PUB; import j.J.PROT",
            &["PROT -> j.J#PROT", "PUB -> j.J#PUB"],
            &[],
        ),
        (
            "import j.J.over",
            &["over -> j.J#over(1), j.J#over(0)"],
            &[],
        ),
        ("import j.J.Child.PUB", &["PUB -> j.J#PUB"], &[]),
        // Members of an interface are public.
        (
            "import j.J.I.C; import j.J.I.T; import j.J.I.T.z; import j.J.I.sm",
            &[
                "C -> j.J.I#C",
                "T -> j.J.I.T",
                "sm -> j.J.I#sm(0)",
                "z -> j.J.I.T#z",
            ],
            &[],
        ),
    ]);
}

#[test]
fn a_top_level_declaration_of_another_file_is_bound_and_reported_when_private() {
    check(&[
        (
            "import a.Priv",
            &["Priv -> a.Priv"],
            &["K04002@12 Priv private File0.kt"],
        ),
        (
            "import a.hidFun",
            &["hidFun -> a.#hidFun(0)"],
            &["K04002@12 hidFun private File0.kt"],
        ),
        (
            "import a.hidVal",
            &["hidVal -> a.#hidVal"],
            &["K04002@12 hidVal private File0.kt"],
        ),
        // One overload the file can use is enough.
        (
            "import a.mixed",
            &["mixed -> a.#mixed(0), a.#mixed(1)"],
            &[],
        ),
        // kotlinc asks for the access of the class a typealias stands for.
        ("import a.PA", &["PA -> alias"], &[]),
    ]);
}

#[test]
fn a_member_the_file_cannot_use_is_bound_and_reported() {
    check(&[
        (
            "import a.O.hid",
            &["hid -> a.O#hid(0)"],
            &["K04002@12 hid private O"],
        ),
        (
            "import a.O.hidVal",
            &["hidVal -> a.O#hidVal"],
            &["K04002@12 hidVal private O"],
        ),
        (
            "import a.O.over",
            &["over -> a.O#over(1), a.O#over(1)"],
            &[],
        ),
        (
            "import a.X.Companion.hidComp",
            &["hidComp -> a.X.Companion#hidComp(0)"],
            &["K04002@12 hidComp private Companion"],
        ),
        (
            "import a.O.hidInherited",
            &["hidInherited -> a.Base#hidInherited(0)"],
            &["K04002@12 hidInherited private Base"],
        ),
        (
            "import j.J.PRIV",
            &["PRIV -> j.J#PRIV"],
            &["K04002@12 PRIV private J"],
        ),
        (
            "import j.J.PKG",
            &["PKG -> j.J#PKG"],
            &["K04002@12 PKG package-private J"],
        ),
        // The nested class of the name doesn't answer for the field.
        (
            "import j.J.Two",
            &["Two -> j.J.Two, j.J#Two"],
            &["K04002@12 Two private J"],
        ),
    ]);
}

#[test]
fn each_class_an_import_goes_through_has_to_be_one_the_file_can_use() {
    check(&[
        (
            "import a.Priv.N",
            &["N -> a.Priv.N"],
            &["K04002@12 Priv private File0.kt"],
        ),
        (
            "import a.Priv.N.Companion.K",
            &["K -> a.Priv.N.Companion#K"],
            &["K04002@12 Priv private File0.kt"],
        ),
        (
            "import a.PrivO.f",
            &["f -> a.PrivO#f(0)"],
            &["K04002@12 PrivO private File0.kt"],
        ),
        (
            "import j.J.PK.q",
            &["q -> j.J.PK#q"],
            &["K04002@12 PK package-private J"],
        ),
        (
            "import j.J.NP.q",
            &["q -> j.J.NP#q"],
            &["K04002@12 NP private J", "K04002@12 q package-private NP"],
        ),
    ]);
}

/// A typealias gives the members its object or enum has under its own name,
/// and no nested class, which only a use finds missing.
#[test]
fn a_typealias_stands_for_its_class_in_an_import_of_a_member() {
    check(&[
        ("import a.OA.pub", &["pub -> a.O#pub(0)"], &[]),
        ("import a.EA.ONE", &["ONE -> a.E#ONE"], &[]),
        ("import a.OA.N", &[], &[]),
        ("import a.OA.gone", &[], &["K03001@12 a.OA.gone"]),
        (
            "import a.OA.hid",
            &["hid -> a.O#hid(0)"],
            &["K04002@12 hid private O"],
        ),
        (
            "import a.PA.pub",
            &["pub -> a.O#pub(0)"],
            &["K04002@12 PA private File0.kt"],
        ),
        (
            "import a.XA.Companion.comp",
            &[],
            &["K03001@12 a.XA.Companion.comp"],
        ),
        ("import a.Fn.invoke", &[], &["K03001@12 a.Fn.invoke"]),
    ]);
}

#[test]
fn two_classifiers_of_one_name_conflict_at_the_later_import() {
    check(&[
        (
            "import a.X; import b.X",
            &["X -> a.X, b.X"],
            &["K03005@24 X"],
        ),
        (
            "import a.X; import b.X as Y",
            &["X -> a.X", "Y -> b.X"],
            &[],
        ),
        (
            "import a.X as Z; import a.O as Z",
            &["Z -> a.X, a.O"],
            &["K03005@29 Z"],
        ),
        ("import a.X; import a.X", &["X -> a.X, a.X"], &[]),
        (
            "import a.XA; import b.XA",
            &["XA -> alias, alias"],
            &["K03005@25 XA"],
        ),
        (
            "import a.X.N; import a.O.N",
            &["N -> a.X.N, a.O.N"],
            &["K03005@26 N"],
        ),
        // Functions and properties of one name overload each other.
        (
            "import b.top; import a.hidFun as top",
            &["top -> b.#top(0), a.#hidFun(0)"],
            &["K04002@26 hidFun private File0.kt"],
        ),
        (
            "import a.X as top; import b.top",
            &["top -> a.X, b.#top(0)"],
            &[],
        ),
    ]);
}

#[test]
fn a_star_import_names_a_package_or_a_class() {
    check_stars(&[
        ("import a.*", &["package a"], &[]),
        ("import a.X.*", &["type a.X"], &[]),
        ("import a.X.More.*", &["type a.X.More"], &[]),
        ("import a.E.*", &["type a.E"], &[]),
        ("import j.J.*", &["type j.J"], &[]),
        ("import a.EA.*", &["alias a.E"], &[]),
        ("import b.XA.*", &["alias a.X"], &[]),
        // Nothing known is a package without declarations.
        ("import gone.*", &["package gone"], &[]),
        ("import a.X.gone.*", &["package a.X.gone"], &[]),
        ("import a.Fn.*", &["package a.Fn"], &[]),
    ]);
}

#[test]
fn a_star_import_of_a_singleton_brings_in_nothing() {
    check_stars(&[
        ("import a.O.*", &[], &["K03004@12 O"]),
        ("import a.OA.*", &[], &["K03004@12 O"]),
        ("import a.X.Companion.*", &[], &["K03004@12 Companion"]),
        ("import a.E.Q.*", &[], &["K03004@12 Q"]),
        ("import a.E.ONE.*", &[], &["K03004@12 ONE"]),
        // Another member of a class is no singleton.
        ("import a.X.inst.*", &["package a.X.inst"], &[]),
        (
            "import a.PA.*",
            &[],
            &["K03004@12 O", "K04002@12 PA private File0.kt"],
        ),
        (
            "import a.PrivO.*",
            &[],
            &["K03004@12 PrivO", "K04002@12 PrivO private File0.kt"],
        ),
    ]);
}

/// Unlike a named import, a star import isn't asked about the classes around
/// the one it names.
#[test]
fn a_star_import_of_a_class_the_file_cannot_use_is_reported() {
    check_stars(&[
        (
            "import a.Priv.*",
            &["type a.Priv"],
            &["K04002@12 Priv private File0.kt"],
        ),
        ("import a.Priv.N.*", &["type a.Priv.N"], &[]),
        (
            "import j.J.NP.*",
            &["type j.J.NP"],
            &["K04002@12 NP private J"],
        ),
        (
            "import j.J.PK.*",
            &["type j.J.PK"],
            &["K04002@12 PK package-private J"],
        ),
        ("import j.J.I.T.*", &["type j.J.I.T"], &[]),
    ]);
}

#[test]
fn a_file_imports_its_own_private_declarations_without_a_report() {
    let user = "package u; import u.Mine; import u.Mine.N; import u.mine; import u.Obj.hid; \
                import u.Mine.*; private class Mine { class N }; private fun mine() = 1; \
                private object Obj { private fun hid() = 1 }";
    let (db, file) = kotlin(user);
    let map = file_import_map(db.db(), file);
    assert_eq!(
        singles(db.db(), &map),
        [
            "Mine -> u.Mine",
            "N -> u.Mine.N",
            "hid -> u.Obj#hid(0)",
            "mine -> u.#mine(0)",
        ]
    );
    assert_eq!(reports(user, &map.diagnostics), Vec::<String>::new());
}

#[test]
fn an_operator_imported_under_another_operators_name_is_reported() {
    let declared = "package ops; class X; \
         object Ops { operator fun get(x: Int) = 1; operator fun Int.plus(x: String) = 1; \
             fun minus() = 1; operator fun component1() = 1 }; \
         object Sub : Base(); open class Base { operator fun get(x: Int) = 1 }; \
         class Y { operator fun plus(x: Int) = 1; \
             companion object { operator fun get(x: Int) = 1 } }; \
         operator fun Int.times(o: X) = 1; fun Int.div(o: X) = 1; val minus = 1; \
         fun plus(a: Int) = 1; operator fun X.plus(o: X) = 1";
    let rows = [
        // The imported function, its alias and whether kotlinc warns.
        ("Ops.get", "set", true),
        ("Ops.get", "component12", true),
        ("Ops.get", "of", true),
        ("Ops.get", "rem", true),
        ("Ops.get", "remAssign", true),
        ("Ops.get", "inc", true),
        ("Ops.get", "rangeUntil", true),
        ("Ops.get", "provideDelegate", true),
        ("Ops.get", "equals", true),
        ("Ops.plus", "set", true),
        ("Ops.component1", "component2", true),
        ("Y.Companion.get", "set", true),
        ("times", "div", true),
        // One overload that is an operator is enough.
        ("plus", "minus", true),
        // An alias no operator calls.
        ("Ops.get", "component", false),
        ("Ops.get", "component0", false),
        ("Ops.get", "mod", false),
        ("Ops.get", "modAssign", false),
        ("Ops.get", "toString", false),
        // The operator's own name.
        ("Ops.get", "get", false),
        // A function that is no operator, and a property.
        ("Ops.minus", "get", false),
        ("div", "times", false),
        ("minus", "plus", false),
        // An operator the object only inherits.
        ("Sub.get", "set", false),
        ("X", "plus", false),
    ];
    for (name, alias, warned) in rows {
        let mut db = TestDb::new();
        db.add_kotlin(declared);
        let (file, _) = db.add_kotlin(&format!("package u; import ops.{name} as {alias}"));
        db.seal_workspace();
        assert_eq!(
            kinds(&file_import_map(db.db(), file).diagnostics),
            if warned { "K03006" } else { "" },
            "{name} as {alias}"
        );
    }
}

#[test]
fn a_kotlin_file_has_its_platforms_default_imports() {
    let (db, file) = kotlin("package u; import a.*");
    let map = file_import_map(db.db(), file);
    assert_eq!(map.first_implicit, 1);
    let mut implicit = stars(db.db(), &map.on_demand[1..]);
    let rank = |package: &str| implicit.iter().position(|star| star == package);
    // A type of `kotlin` hides the one of its name in `java.lang`.
    assert!(
        rank("package kotlin") < rank("package java.lang"),
        "{implicit:?}"
    );
    implicit.sort();
    assert_eq!(
        implicit,
        [
            "package java.lang",
            "package kotlin",
            "package kotlin.annotation",
            "package kotlin.collections",
            "package kotlin.comparisons",
            "package kotlin.io",
            "package kotlin.jvm",
            "package kotlin.ranges",
            "package kotlin.sequences",
            "package kotlin.text",
        ]
    );
}

/// What a name means through `a.Alias.*`: the enum entries and the static
/// members of Java that the class's own star import gives, and no class.
#[test]
fn a_star_import_through_a_typealias_gives_the_callables_of_its_class() {
    for (imports, name, found) in [
        ("import a.E.*", "ONE", "a.E#ONE"),
        ("import a.EA.*", "ONE", "a.E#ONE"),
        ("import a.X.*", "N", "a.X.N"),
        ("import a.XA.*", "N", ""),
        ("import j.J.*", "PUB", "j.J#PUB"),
        ("import c.JA.*", "PUB", "j.J#PUB"),
        ("import j.J.*", "PUBC", "j.J.PUBC"),
        ("import c.JA.*", "PUBC", ""),
        ("import j.J.*", "Two", "j.J.Two"),
        ("import c.JA.*", "Two", ""),
    ] {
        let mut db = TestDb::new();
        for source in KOTLIN {
            db.add_kotlin(source);
        }
        db.add_java(JAVA);
        db.add_kotlin("package c\ntypealias JA = j.J");
        let (file, _) = db.add_kotlin(&format!("package u; {imports}"));
        db.seal_workspace();
        let from = file.file_id(db.db());
        let asks = ImportLookup {
            ns: Namespace::Both,
            enforce_visibility: true,
            default_imports: true,
            use_site: KotlinApiUseSite::Read,
        };
        let map = file_import_map(db.db(), file);
        let shown: Vec<String> =
            resolve_name_via_import_map(db.db(), &map, from, name, asks, &|found| found)
                .iter()
                .map(|found| match *found {
                    ResolvedName::Type(class) => class.fqn(db.db()).display(),
                    ResolvedName::Member {
                        owner,
                        member_index,
                    } => member(db.db(), from, owner, member_index),
                    ref other => format!("{other:?}"),
                })
                .collect();
        assert_eq!(shown.join(", "), found, "{imports}: {name}");
    }
}

/// Every platform has the packages of `kotlin`, and only one that compiles to
/// class files has `java.lang` and `kotlin.jvm`.
#[test]
fn only_a_jvm_platform_imports_the_jvms_packages_by_default() {
    for (platform, jvm) in [
        (TargetPlatform::Jvm, true),
        (TargetPlatform::Android, true),
        (TargetPlatform::Common, false),
        (TargetPlatform::Js, false),
        (TargetPlatform::Native, false),
        (TargetPlatform::Wasm, false),
    ] {
        let (mut db, file) = kotlin("package u");
        let id = CompilationId {
            module: "m".into(),
            name: "main".into(),
        };
        let compilation = Compilation {
            target_platform: platform,
            ..Compilation::default()
        };
        let table = FileCompilations::new(
            db.db(),
            BTreeMap::from([(file.file_id(db.db()), id.clone())]),
            BTreeMap::from([(id, compilation)]),
        );
        db.db_mut().set_file_compilations(table);
        let implicit = stars(db.db(), &file_import_map(db.db(), file).on_demand);
        let has = |package: &str| implicit.iter().any(|star| star == package);
        for package in [
            "package kotlin",
            "package kotlin.annotation",
            "package kotlin.collections",
            "package kotlin.comparisons",
            "package kotlin.io",
            "package kotlin.ranges",
            "package kotlin.sequences",
            "package kotlin.text",
        ] {
            assert!(has(package), "{platform:?}: {package} in {implicit:?}");
        }
        for package in ["package java.lang", "package kotlin.jvm"] {
            assert_eq!(has(package), jvm, "{platform:?}: {package} in {implicit:?}");
        }
    }
}
