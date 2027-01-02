// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The scopes of a Kotlin file outside its classes: its package, the default
//! named imports, its star imports and the default ones, in that order
//! (Kotlin specification, "Linked scopes").

use crate::member_support::{Sources, compilation_id, java, kotlin, library_fixture};
use std::sync::Arc;

use vlie_declaration_index::KotlinApiUseSite;
use vlie_declaration_resolution::resolve::kotlin_scopes::{
    KotlinScopes, own_file_top_level_names, source_facade_member_as_name,
};
use vlie_declaration_resolution::{
    Namespace, ResolvedName, file_import_map, package_callable_class, package_class,
};
use vlie_salsa::{Compilation, KotlincOptions, Language};

/// What a lookup in the scopes of a file asks for.
#[derive(Clone, Copy)]
struct Ask {
    ns: Namespace,
    enforce_visibility: bool,
    default_imports: bool,
}

const VALUE: Ask = Ask {
    ns: Namespace::Value,
    enforce_visibility: true,
    default_imports: true,
};
const TYPE: Ask = Ask {
    ns: Namespace::Type,
    ..VALUE
};
const BOTH: Ask = Ask {
    ns: Namespace::Both,
    ..VALUE
};

/// What source `file` of `package` finds under `name`.
fn resolve(sources: &Sources, file: usize, package: &str, name: &str, ask: Ask) -> Vec<String> {
    let map = file_import_map(sources.db(), sources.files[file]);
    let scopes = KotlinScopes {
        db: sources.db(),
        map: &map,
        from_file: sources.file(file),
        from_package: package,
        ns: ask.ns,
        enforce_visibility: ask.enforce_visibility,
        default_imports: ask.default_imports,
        use_site: KotlinApiUseSite::Read,
    };
    sources.show_sorted(scopes.resolve(name, &|names| names))
}

#[test]
fn a_nearer_scope_hides_the_ones_after_it() {
    let sources = Sources::new(&[
        kotlin("package p\nimport q.*\nfun own() {}\nclass Mine"),
        kotlin("package p\nfun own(a: Int) {}\nfun near() {}\nclass List"),
        kotlin(
            "package q\nfun own(b: Long) {}\nfun near(b: Long) {}\nfun far() {}\nclass Mine\nclass Away\nclass String",
        ),
        kotlin(
            "package kotlin\nclass Away\nclass Last\nclass String\nfun far(c: Int) {}\nfun last() {}",
        ),
    ]);
    for (name, ask, expected) in [
        ("own", VALUE, &["fun own#0()", "fun own#1(Int)"][..]),
        ("near", VALUE, &["fun near#1()"]),
        ("far", VALUE, &["fun far#2()"]),
        ("last", VALUE, &["fun last#3()"]),
        ("none", VALUE, &[]),
        ("Mine", TYPE, &["class p/Mine"]),
        ("Away", TYPE, &["class q/Away"]),
        ("Last", TYPE, &["class kotlin/Last"]),
        // A default named import comes before a star import.
        ("String", TYPE, &["class kotlin/String"]),
        ("List", TYPE, &["class p/List"]),
    ] {
        assert_eq!(resolve(&sources, 0, "p", name, ask), expected, "{name}");
    }
}

#[test]
fn the_default_imports_are_scopes_on_request() {
    let sources = Sources::new(&[
        kotlin("package p\nclass A"),
        kotlin("package kotlin\nclass Last\nclass String"),
    ]);
    let without = Ask {
        default_imports: false,
        ..TYPE
    };
    for name in ["Last", "String", "Int"] {
        let expected = [format!("class kotlin/{name}")];
        assert_eq!(resolve(&sources, 0, "p", name, TYPE), expected, "{name}");
        assert!(
            resolve(&sources, 0, "p", name, without).is_empty(),
            "{name}"
        );
    }
    assert_eq!(resolve(&sources, 0, "p", "A", without), ["class p/A"]);
}

#[test]
fn a_scope_that_offers_nothing_the_use_keeps_is_passed_over() {
    let sources = Sources::new(&[
        kotlin("package p\nimport q.*\nfun f() {}"),
        kotlin("package q\nfun f(a: Int) {}"),
    ]);
    let map = file_import_map(sources.db(), sources.files[0]);
    let scopes = KotlinScopes {
        db: sources.db(),
        map: &map,
        from_file: sources.file(0),
        from_package: "p",
        ns: Namespace::Value,
        enforce_visibility: true,
        default_imports: true,
        use_site: KotlinApiUseSite::Read,
    };
    let own = sources.file(0);
    let found = scopes.resolve("f", &|mut names| {
        names.retain(|name| !matches!(name, ResolvedName::TopLevelFn { file, .. } if *file == own));
        names
    });
    assert_eq!(sources.show(found), ["fun f#1(Int)"]);
}

#[test]
fn a_property_hides_the_class_of_its_name_and_a_function_does_not() {
    let sources = Sources::new(&[kotlin(
        "package p\nclass A\nval A = 1\nclass B\nfun B(a: Int) {}\nclass C",
    )]);
    for (name, ask, expected) in [
        ("A", BOTH, &["p/File0Kt.A"][..]),
        ("A", TYPE, &["class p/A"]),
        ("A", VALUE, &["p/File0Kt.A"]),
        ("B", BOTH, &["class p/B", "fun B#0(Int)"]),
        ("B", VALUE, &["fun B#0(Int)"]),
        ("C", BOTH, &["class p/C"]),
        ("C", VALUE, &[]),
    ] {
        assert_eq!(resolve(&sources, 0, "p", name, ask), expected, "{name}");
    }
}

#[test]
fn a_scope_leaves_out_what_the_file_cannot_access() {
    let mut sources = Sources::new(&[
        kotlin("package p\nimport q.*\nprivate fun f() {}"),
        kotlin(
            "package p\nprivate fun f(a: Int) {}\nprivate fun g() {}\nprivate class H\nprivate val v = 1",
        ),
        kotlin("package q\ninternal fun g(a: Long) {}\ninternal class H\ninternal val v = 1"),
        kotlin("package q\nfun g(a: Int) {}\nclass H"),
    ]);
    sources.compile(
        &["main", "main", "other", "main"],
        &[
            (
                "main",
                Compilation {
                    depends_on: vec![compilation_id("other")],
                    ..Compilation::default()
                },
            ),
            ("other", Compilation::default()),
        ],
    );
    let any = |ask| Ask {
        enforce_visibility: false,
        ..ask
    };
    for (name, ask, expected) in [
        ("f", VALUE, &["fun f#0()"][..]),
        ("f", any(VALUE), &["fun f#0()", "fun f#1(Int)"]),
        ("g", VALUE, &["fun g#3(Int)"]),
        ("g", any(VALUE), &["fun g#1()"]),
        ("H", TYPE, &["class q/H"]),
        ("H", any(TYPE), &["class p/H"]),
        ("v", VALUE, &[]),
        ("v", any(VALUE), &["p/File1Kt.v"]),
    ] {
        assert_eq!(
            resolve(&sources, 0, "p", name, ask),
            expected,
            "{name}, access {}",
            ask.enforce_visibility
        );
    }
}

#[test]
fn a_class_star_import_brings_in_what_takes_no_instance() {
    let sources = Sources::new(&[
        kotlin("package p\nimport q.J.*\nimport q.E.*\nimport q.O.*"),
        java(
            "package q; public class J extends Up { public static int s; public int i; \
             public static void m() {} public void n() {} static int near; \
             public static class N {} static class Hidden {} }",
        ),
        java("package q; public class Up { public static int up; }"),
        kotlin("package q\nenum class E { A; fun n() {} }"),
        kotlin("package q\nclass O { class N2; private class P; companion object { val c = 1 } }"),
    ]);
    for (name, ask, expected) in [
        ("s", VALUE, &["q/J.s"][..]),
        ("up", VALUE, &["q/Up.up"]),
        ("m", VALUE, &["q/J.m()"]),
        ("i", VALUE, &[]),
        ("n", VALUE, &[]),
        ("near", VALUE, &[]),
        ("A", VALUE, &["q/E.A"]),
        ("c", VALUE, &[]),
        ("N", TYPE, &["class q/J.N"]),
        ("N", VALUE, &[]),
        ("N2", TYPE, &["class q/O.N2"]),
        ("Hidden", TYPE, &[]),
        ("P", TYPE, &[]),
    ] {
        assert_eq!(resolve(&sources, 0, "p", name, ask), expected, "{name}");
    }
}

#[test]
fn a_class_two_written_star_imports_give_is_ambiguous() {
    let sources = Sources::new(&[
        kotlin("package p\nimport a.*\nimport b.*"),
        kotlin("package a\nclass T\nclass One\nfun f() {}\nclass S"),
        kotlin("package b\nclass T\nfun f(x: Int) {}\ntypealias S = a.S"),
    ]);
    for (name, ask, expected) in [
        ("T", TYPE, &[][..]),
        ("One", TYPE, &["class a/One"]),
        ("f", VALUE, &["fun f#1()", "fun f#2(Int)"]),
    ] {
        assert_eq!(resolve(&sources, 0, "p", name, ask), expected, "{name}");
    }
}

#[test]
fn a_typealias_is_the_class_it_stands_for_once_its_version_is_reached() {
    let files = [
        kotlin("package p\nimport q.*\nimport r.Owner.*"),
        kotlin(
            "package q\nclass A\ntypealias Plain = A\n@SinceKotlin(\"2.1\") typealias Later = A\n\
             typealias Fn = () -> Unit",
        ),
        java("package p; class J {}"),
    ];
    for (version, later) in [("2.0", false), ("2.1", true)] {
        let mut sources = Sources::new(&files);
        sources.at_api_version(version);
        let class: &[String] = &["class q/A".to_owned()];
        for (name, ask, expected) in [
            ("Plain", TYPE, true),
            ("Plain", BOTH, true),
            // A type position has the alias at every version, a call not.
            ("Later", TYPE, true),
            ("Later", BOTH, later),
            ("Fn", TYPE, false),
        ] {
            assert_eq!(
                resolve(&sources, 0, "p", name, ask),
                if expected { class } else { &[] },
                "{name} at {version}"
            );
        }
        let (db, kotlin_file, java_file) = (sources.db(), sources.file(0), sources.file(2));
        let alias = sources.class("q/A");
        for (name, class, callable) in [
            ("A", Some(alias), Some(alias)),
            ("Plain", Some(alias), Some(alias)),
            ("Later", Some(alias), later.then_some(alias)),
            ("Fn", None, None),
            ("None", None, None),
        ] {
            assert_eq!(package_class(db, kotlin_file, "q", name), class, "{name}");
            assert_eq!(
                package_callable_class(db, kotlin_file, "q", name),
                callable,
                "{name} called at {version}"
            );
            let java_class = (name == "A").then_some(alias);
            for found in [package_class, package_callable_class] {
                assert_eq!(found(db, java_file, "q", name), java_class, "Java, {name}");
            }
        }
    }
}

#[test]
fn a_library_package_gives_its_public_declarations() {
    let jar = library_fixture("kotlin-callables.jar");
    for friend in [false, true] {
        let mut sources = Sources::over_archives(
            std::slice::from_ref(&jar),
            &[kotlin("package p\nimport lib.calls.*")],
        );
        let options = if friend {
            vec![format!("-Xfriend-paths={}", jar.display())]
        } else {
            Vec::new()
        };
        sources.compile(
            &["main"],
            &[(
                "main",
                Compilation {
                    kotlinc: Some(Arc::new(KotlincOptions::parse(&options))),
                    ..Compilation::default()
                },
            )],
        );
        for (name, ask, expected) in [
            ("launch", VALUE, &["lib.calls/CallablesKt.launch(int)"][..]),
            ("version", VALUE, &["lib.calls/CallablesKt.version"]),
            ("privateLaunch", VALUE, &[]),
            ("Box", TYPE, &["class lib.calls/Box"]),
            ("partOne", VALUE, &["lib.calls/Parts__PartsKt.partOne()"]),
        ] {
            assert_eq!(
                resolve(&sources, 0, "p", name, ask),
                expected,
                "{name}, friend {friend}"
            );
        }
        let internal = resolve(&sources, 0, "p", "internalLaunch", VALUE);
        assert_eq!(internal.len(), usize::from(friend), "{internal:?}");
    }
}

#[test]
fn a_callable_a_later_version_has_is_not_in_scope() {
    let files = [
        kotlin("package p\nimport q.*\n@SinceKotlin(\"2.1\") fun own() {}"),
        kotlin("package q\nfun own(a: Int) {}\n@SinceKotlin(\"2.1\") val later = 1"),
    ];
    for (version, own, later) in [
        ("2.0", "fun own#1(Int)", &[][..]),
        ("2.1", "fun own#0()", &["q/File1Kt.later"]),
    ] {
        let mut sources = Sources::new(&files);
        sources.at_api_version(version);
        assert_eq!(resolve(&sources, 0, "p", "own", VALUE), [own], "{version}");
        assert_eq!(
            resolve(&sources, 0, "p", "later", VALUE),
            later,
            "{version}"
        );
    }
}

#[test]
fn a_default_named_class_is_modeled_where_nothing_declares_it() {
    let sources = Sources::new(&[kotlin("package p\nclass A")]);
    let map = file_import_map(sources.db(), sources.files[0]);
    let scopes = KotlinScopes {
        db: sources.db(),
        map: &map,
        from_file: sources.file(0),
        from_package: "p",
        ns: Namespace::Type,
        enforce_visibility: true,
        default_imports: true,
        use_site: KotlinApiUseSite::Read,
    };
    for (name, expected) in [
        ("Int", Some("kotlin/Int")),
        ("List", Some("kotlin.collections/List")),
        ("A", None),
        ("Nothing1", None),
    ] {
        let class = scopes
            .default_named_class(name)
            .map(|class| crate::member_support::class_name(sources.db(), class));
        assert_eq!(class.as_deref(), expected, "{name}");
    }
}

#[test]
fn a_file_lists_its_top_level_callables() {
    let text = "fun f() {}\nval p = 1\nclass C\nfun g(a: Int) {}\ntypealias T = C";
    let sources = Sources::new(&[
        kotlin(text),
        (Language::KotlinScript, text),
        java("class J { int x; }"),
    ]);
    let listed = |file| {
        let mut names = Vec::new();
        own_file_top_level_names(sources.db(), file, |name, target| {
            names.push((name.to_owned(), target));
        });
        names
            .into_iter()
            .flat_map(|(name, target)| {
                let shown = sources.show([target]);
                [name].into_iter().chain(shown)
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        listed(sources.file(0)),
        ["f", "fun f#0()", "p", "File0Kt.p", "g", "fun g#0(Int)"]
    );
    assert_eq!(
        listed(sources.file(1)),
        [
            "f",
            "fun f#1()",
            "p",
            "script property 1",
            "g",
            "fun g#1(Int)"
        ]
    );
    assert!(listed(sources.file(2)).is_empty(), "Java");
    assert!(listed(vlie_core::FileId::new(77)).is_empty(), "no file");
}

#[test]
fn a_facade_function_reads_as_a_top_level_function() {
    let sources = Sources::new(&[
        kotlin("package p\nfun f() {}\nval v = 1\nclass C { fun m() {} }"),
        java("package p; class J { void m() {} }"),
    ]);
    let db = sources.db();
    let facade = vlie_declaration_index::source_facade(db, sources.files[0]).expect("a facade");
    for (owner, member_index, expected) in [
        (facade, 0, "fun f#0()"),
        (facade, 1, "p/File0Kt.v"),
        (sources.class("p/C"), 0, "p/C.m()"),
        (sources.class("p/J"), 0, "p/J.m()"),
    ] {
        let name = ResolvedName::Member {
            owner,
            member_index,
        };
        let read = source_facade_member_as_name(db, name);
        assert_eq!(sources.show([read]), [expected]);
    }
    let class = ResolvedName::Type(facade);
    assert_eq!(source_facade_member_as_name(db, class.clone()), class);
}
