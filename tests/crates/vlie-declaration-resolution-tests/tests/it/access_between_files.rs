// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Who can name a declaration, by its visibility and by the file, package,
//! module and language of the two sides (JLS 6.6.1; Kotlin specification,
//! "Declaration visibility").

use crate::member_support::{
    ACC_PRIVATE, ACC_PROTECTED, ACC_PUBLIC, ACC_STATIC, ClassFile, Sources, java, kotlin,
    library_fixture,
};
use std::sync::Arc;

use vlie_declaration_resolution::resolve::visibility::{
    is_resolved_name_visible, java_import_reaches, type_is_visible,
};
use vlie_declaration_resolution::{ResolvedName, is_visible, visible_by_origin};
use vlie_item_tree::{Name, PackageName, Visibility};
use vlie_salsa::{Compilation, KotlincOptions, TypeId};

const ALL: [Visibility; 5] = [
    Visibility::Public,
    Visibility::Protected,
    Visibility::Internal,
    Visibility::PackagePrivate,
    Visibility::Private,
];

/// The member `name` of `owner`.
fn member<'a>(sources: &'a Sources, owner: TypeId<'a>, name: &str) -> ResolvedName<'a> {
    let decl = vlie_declaration_index::type_decl(sources.db(), owner);
    let members = decl.members(sources.db());
    let member = members
        .iter()
        .find(|member| member.name.as_str() == name)
        .unwrap_or_else(|| panic!("no member {name}"));
    ResolvedName::Member {
        owner,
        member_index: member.member_index,
    }
}

#[test]
fn each_visibility_reaches_its_files_and_packages() {
    let sources = Sources::new(&[
        java("package p; class A {}"),
        java("package p; class B {}"),
        kotlin("package q\nclass C"),
    ]);
    // The reader, its package, and whether each visibility of `ALL` reaches it
    // from source 0 in `p`.
    for (what, from, package, expected) in [
        ("the file itself", 0, "p", [true, true, true, true, true]),
        ("the package", 1, "p", [true, true, true, true, false]),
        ("another package", 2, "q", [true, true, true, false, false]),
    ] {
        for (visibility, expected) in ALL.into_iter().zip(expected) {
            let (db, decl, from) = (sources.db(), sources.file(0), sources.file(from));
            assert_eq!(
                is_visible(db, visibility, decl, "p", from, package),
                expected,
                "{visibility:?} from {what}"
            );
            let class = sources.class("p/A");
            assert_eq!(
                visible_by_origin(db, class, visibility, from, package),
                expected,
                "{visibility:?} by origin from {what}"
            );
        }
    }
}

#[test]
fn an_internal_declaration_reaches_its_module_and_the_friends_of_it() {
    let mut sources = Sources::new(&[
        kotlin("package p\ninternal class A"),
        kotlin("package p\nclass SameModule"),
        kotlin("package p\nclass Friend"),
        kotlin("package p\nclass Other"),
    ]);
    sources.compile(
        &["main", "main", "test", "other"],
        &[
            ("main", Compilation::default()),
            (
                "test",
                Compilation {
                    friend_compilations: vec![crate::member_support::compilation_id("main")],
                    ..Compilation::default()
                },
            ),
            ("other", Compilation::default()),
        ],
    );
    for (reader, expected) in [(0, true), (1, true), (2, true), (3, false)] {
        let (db, from) = (sources.db(), sources.file(reader));
        let class = sources.class("p/A");
        assert_eq!(type_is_visible(db, class, from, "p"), expected, "{reader}");
        assert_eq!(
            is_visible(db, Visibility::Internal, sources.file(0), "p", from, "p"),
            expected,
            "{reader}"
        );
        assert!(
            is_visible(db, Visibility::Public, sources.file(0), "p", from, "p"),
            "public from {reader}"
        );
    }
}

#[test]
fn a_class_file_declaration_reaches_no_source_file_as_its_own() {
    let classes = [ClassFile {
        name: "p/A",
        access: ACC_PUBLIC,
        ..ClassFile::default()
    }];
    let sources = Sources::over_classes(
        &classes,
        &[
            java("package p; class B {}"),
            java("package q; class C {}"),
            kotlin("package p\nclass D"),
        ],
    );
    let class = sources.class("p/A");
    for (from, package, expected) in [
        (0, "p", [true, true, true, true, false]),
        (1, "q", [true, true, true, false, false]),
        (2, "p", [true, true, false, true, false]),
    ] {
        for (visibility, expected) in ALL.into_iter().zip(expected) {
            let (db, from) = (sources.db(), sources.file(from));
            assert_eq!(
                visible_by_origin(db, class, visibility, from, package),
                expected,
                "{visibility:?} from {package}"
            );
        }
    }
}

#[test]
fn a_library_internal_declaration_reaches_a_friend_of_the_archive() {
    let jar = library_fixture("kotlin-callables.jar");
    for friend in [false, true] {
        let mut sources =
            Sources::over_archives(std::slice::from_ref(&jar), &[kotlin("package q\nclass C")]);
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
        let class = sources.class("lib.calls/Box");
        let (db, from) = (sources.db(), sources.file(0));
        assert_eq!(
            visible_by_origin(db, class, Visibility::Internal, from, "q"),
            friend,
            "friend: {friend}"
        );
        assert!(!visible_by_origin(
            db,
            class,
            Visibility::Private,
            from,
            "q"
        ));
    }
}

#[test]
fn a_member_follows_its_own_visibility_and_a_class_its_own() {
    let sources = Sources::new(&[
        java(
            "package p; class A { public int open; protected int guarded; int near; \
             private int closed; enum E { C } }",
        ),
        java("package p; class B {}"),
        java("package q; class C {}"),
    ]);
    let db = sources.db();
    let class = sources.class("p/A");
    for (name, in_package, outside) in [
        ("open", true, true),
        ("guarded", true, true),
        ("near", true, false),
        ("closed", false, false),
    ] {
        let found = member(&sources, class, name);
        let ResolvedName::Member {
            owner,
            member_index,
        } = found
        else {
            panic!("a member");
        };
        let extension = ResolvedName::Extension {
            receiver: owner,
            member_index,
        };
        for (reader, package, expected) in [(0, "p", true), (1, "p", in_package), (2, "q", outside)]
        {
            let from = sources.file(reader);
            for candidate in [&found, &extension] {
                assert_eq!(
                    is_resolved_name_visible(db, candidate, from, package, true),
                    expected,
                    "{name} from {reader}"
                );
                assert!(
                    is_resolved_name_visible(db, candidate, from, package, false),
                    "{name} unchecked from {reader}"
                );
            }
        }
    }
    let class_name = ResolvedName::Type(class);
    assert!(is_resolved_name_visible(
        db,
        &class_name,
        sources.file(1),
        "p",
        true
    ));
    assert!(!is_resolved_name_visible(
        db,
        &class_name,
        sources.file(2),
        "q",
        true
    ));
    let missing = ResolvedName::Member {
        owner: class,
        member_index: 99,
    };
    assert!(is_resolved_name_visible(
        db,
        &missing,
        sources.file(2),
        "q",
        true
    ));
    let package = PackageName(Box::new([Name::new("p")]));
    for always in [ResolvedName::Error, ResolvedName::Package(package)] {
        assert!(is_resolved_name_visible(
            db,
            &always,
            sources.file(2),
            "q",
            true
        ));
    }
}

#[test]
fn a_member_of_a_local_class_has_no_access_to_check() {
    let sources = Sources::new(&[
        java("package p; class A { void m() { class L { private int x; } } }"),
        java("package q; class C {}"),
    ]);
    let local = sources.local(sources.body(0, 0, 0), 0);
    let (db, from) = (sources.db(), sources.file(1));
    let name = ResolvedName::Member {
        owner: local,
        member_index: 0,
    };
    assert!(is_resolved_name_visible(db, &name, from, "q", true));
    assert!(visible_by_origin(db, local, Visibility::Private, from, "q"));
}

#[test]
fn a_top_level_function_follows_its_visibility_and_no_package() {
    let mut sources = Sources::new(&[
        kotlin(
            "package p\nfun open() {}\ninternal fun near() {}\nprivate fun closed() {}\nval v = 1",
        ),
        kotlin("package p\nclass SameModule"),
        kotlin("package p\nclass Other"),
        kotlin("package q\nclass OtherPackage"),
    ]);
    sources.compile(
        &["main", "main", "other", "main"],
        &[
            ("main", Compilation::default()),
            ("other", Compilation::default()),
        ],
    );
    let (db, file) = (sources.db(), sources.file(0));
    for (item_index, expected) in [
        (0, [true, true, true, true]),
        (1, [true, true, false, true]),
        (2, [true, false, false, false]),
        // No function is there, so nothing restricts the use.
        (3, [true, true, true, true]),
        (9, [true, true, true, true]),
    ] {
        let name = ResolvedName::TopLevelFn { file, item_index };
        for (reader, expected) in expected.into_iter().enumerate() {
            let from = sources.file(reader);
            assert_eq!(
                is_resolved_name_visible(db, &name, from, "p", true),
                expected,
                "item {item_index} from {reader}"
            );
        }
    }
}

#[test]
fn a_script_property_belongs_to_its_script() {
    let sources = Sources::new(&[
        (vlie_salsa::Language::KotlinScript, "val x = 1"),
        kotlin("val y = 2"),
    ]);
    let name = ResolvedName::ScriptProperty {
        file: sources.file(0),
        item_index: 0,
    };
    for (reader, expected) in [(0, true), (1, false)] {
        let from = sources.file(reader);
        assert_eq!(
            is_resolved_name_visible(sources.db(), &name, from, "", true),
            expected,
            "{reader}"
        );
    }
}

#[test]
fn a_java_import_reaches_what_a_whole_package_can_use() {
    // JLS 7.5.3: unlike an access, an import from another package reaches no
    // protected member, and none reaches a private one of its own file.
    let sources = Sources::new(&[java("package p; public class A {}")]);
    let class = sources.class("p/A");
    for (visibility, inside, outside) in [
        (Visibility::Public, true, true),
        (Visibility::Internal, true, true),
        (Visibility::Protected, true, false),
        (Visibility::PackagePrivate, true, false),
        (Visibility::Private, false, false),
    ] {
        for (package, expected) in [("p", inside), ("q", outside), ("p.q", outside)] {
            assert_eq!(
                java_import_reaches(sources.db(), class, visibility, package),
                expected,
                "{visibility:?} from {package}"
            );
        }
    }
}

#[test]
fn a_closure_between_languages_follows_the_access_of_each() {
    use vlie_declaration_resolution::{members_over_type_closure, members_over_type_closure_any};
    let mut sources = Sources::new(&[
        java("package p; public class J { public int a; protected int b; int c; private int d; }"),
        kotlin(
            "package p\nopen class K { @JvmField val a = 1; @JvmField protected val b = 1\n\
             @JvmField internal val c = 1; private val d = 1 }",
        ),
        java("package p; class JavaReader {}"),
        kotlin("package p\nclass KotlinReader"),
        kotlin("package q\nclass OtherPackage"),
        kotlin("package p\nclass OtherModule"),
    ]);
    sources.compile(
        &["main", "main", "main", "main", "main", "other"],
        &[
            ("main", Compilation::default()),
            ("other", Compilation::default()),
        ],
    );
    for (class, reader, visible) in [
        ("p/J", 2, "abc"),
        ("p/J", 3, "abc"),
        ("p/J", 4, "ab"),
        ("p/K", 2, "abc"),
        ("p/K", 3, "abc"),
        ("p/K", 4, "abc"),
        ("p/K", 5, "ab"),
    ] {
        for name in ["a", "b", "c", "d"] {
            let (db, owner, from) = (sources.db(), sources.class(class), sources.file(reader));
            let expected: &[String] = &[format!("{class}.{name}")];
            assert_eq!(
                sources.show(members_over_type_closure(db, owner, name, from)),
                if visible.contains(name) {
                    expected
                } else {
                    &[]
                },
                "{class}.{name} from {reader}"
            );
            assert_eq!(
                sources.show(members_over_type_closure_any(db, owner, name, from)),
                expected,
                "{class}.{name} unchecked from {reader}"
            );
        }
    }
}

#[test]
fn a_static_import_takes_static_members_alone() {
    use vlie_declaration_resolution::resolve::visibility::is_static_imported_member;
    let classes = [ClassFile {
        name: "lib/L",
        access: ACC_PUBLIC,
        fields: &[
            (ACC_PUBLIC | ACC_STATIC, "s", "I"),
            (ACC_PROTECTED, "i", "I"),
        ],
        methods: &[
            (ACC_PRIVATE | ACC_STATIC, "sm", "()V", None),
            (ACC_PUBLIC, "im", "()V", None),
        ],
        ..ClassFile::default()
    }];
    let sources = Sources::over_classes(
        &classes,
        &[java(
            "class C { static int s; int i; static void sm() {} void im() {} \
             static class SC {} class IC {} interface N {} enum E { A } @interface An {} record R() {} } \
             interface I { int f = 1; void im(); static void sm() {} class MC {} } \
             @interface A { int f = 1; }",
        )],
    );
    let db = sources.db();
    let from = sources.file(0);
    for (class, name, expected) in [
        ("C", "s", true),
        ("C", "i", false),
        ("C", "sm", true),
        ("C", "im", false),
        ("C.E", "A", true),
        ("I", "f", true),
        ("I", "im", false),
        ("I", "sm", true),
        ("A", "f", true),
        ("lib/L", "s", true),
        ("lib/L", "i", false),
        ("lib/L", "sm", true),
        ("lib/L", "im", false),
    ] {
        let found = member(&sources, sources.class(class), name);
        assert_eq!(
            is_static_imported_member(db, from, &found),
            expected,
            "{class}.{name}"
        );
    }
    for (class, expected) in [
        ("C.SC", true),
        ("C.IC", false),
        ("C.N", true),
        ("C.E", true),
        ("C.An", true),
        ("C.R", true),
        // JLS 9.5: a member class of an interface is static.
        ("I.MC", true),
    ] {
        let found = ResolvedName::Type(sources.class(class));
        assert_eq!(
            is_static_imported_member(db, from, &found),
            expected,
            "{class}"
        );
    }
    assert!(is_static_imported_member(db, from, &ResolvedName::Error));
}

#[test]
fn a_java_static_import_binds_what_its_package_can_use() {
    // Through `import static`, which asks for a static member in reach.
    let declared = "package p; public class C { public static int open; protected static int guarded; \
                    static int near; private static int closed; public int instance; \
                    public static void open() {} } ";
    for (package, name, expected) in [
        ("p", "open", &["p/C.open", "p/C.open()"][..]),
        ("p", "guarded", &["p/C.guarded"]),
        ("p", "near", &["p/C.near"]),
        ("p", "closed", &[]),
        ("p", "instance", &[]),
        ("q", "open", &["p/C.open", "p/C.open()"]),
        ("q", "guarded", &[]),
        ("q", "near", &[]),
    ] {
        let user = format!("package {package}; import static p.C.{name}; class U {{}}");
        let sources = Sources::new(&[java(declared), java(&user)]);
        let map = vlie_declaration_resolution::file_import_map(sources.db(), sources.files[1]);
        let bound = map
            .explicit
            .get(name)
            .into_iter()
            .flatten()
            .filter_map(|target| {
                vlie_declaration_resolution::resolve::visibility::import_target_to_resolved(
                    sources.db(),
                    sources.file(1),
                    target,
                )
            });
        assert_eq!(sources.show_sorted(bound), expected, "{name} in {package}");
    }
}

#[test]
fn an_imported_typealias_stands_for_its_class() {
    use vlie_declaration_resolution::resolve::visibility::import_target_to_resolved;
    let sources = Sources::new(&[
        kotlin("package p\nclass A\ntypealias B = A\ntypealias F = () -> Unit"),
        kotlin("package q\nimport p.A\nimport p.B\nimport p.F\nimport p.Missing\nclass U"),
    ]);
    let map = vlie_declaration_resolution::file_import_map(sources.db(), sources.files[1]);
    for (name, expected) in [
        ("A", &["class p/A"][..]),
        ("B", &["class p/A"]),
        ("F", &[]),
        ("Missing", &[]),
    ] {
        let bound = map.explicit.get(name).into_iter().flatten();
        let bound = bound
            .filter_map(|target| import_target_to_resolved(sources.db(), sources.file(1), target));
        assert_eq!(sources.show(bound), expected, "{name}");
    }
}

#[test]
fn a_java_file_reads_internal_members_of_another_module_as_public() {
    // kotlinc writes an internal declaration as public, and javac reads that.
    use vlie_declaration_resolution::members_over_type_closure;
    let kotlin_class = "package p\nopen class K { @JvmField internal val c = 1\n\
                        @JvmField protected val b = 1\n@JvmField val a = 1; private val d = 1 }";
    let mut sources = Sources::over_archives(
        &[library_fixture("kotlin-callables.jar")],
        &[
            kotlin(kotlin_class),
            java("package p; class Reader {}"),
            kotlin("package p\nclass KotlinReader"),
        ],
    );
    sources.compile(
        &["main", "other", "other"],
        &[
            ("main", Compilation::default()),
            ("other", Compilation::default()),
        ],
    );
    for (class, name, to_java, to_kotlin) in [
        ("p/K", "a", true, true),
        ("p/K", "b", true, true),
        ("p/K", "c", true, false),
        ("p/K", "d", false, false),
        ("lib.calls/CallablesKt", "internalLaunch", true, false),
        ("lib.calls/CallablesKt", "privateLaunch", false, false),
    ] {
        for (reader, expected) in [(1, to_java), (2, to_kotlin)] {
            let found = members_over_type_closure(
                sources.db(),
                sources.class(class),
                name,
                sources.file(reader),
            );
            assert_eq!(!found.is_empty(), expected, "{class}.{name} from {reader}");
        }
    }
}
