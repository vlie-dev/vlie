// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Members a file reaches through a value whose class its module can't see:
//! in a module that is not read, in a package that is not exported, or
//! nowhere the unnamed module looks (JLS 7.7.1, 7.7.5).

use vlie_diagnostics::DiagnosticKind::{
    MemberOfUnreadModule, PackageNotExportedToUnnamed, PackageNotVisible, SignatureClassNotFound,
    TypeNotVisibleAcrossModule,
};

use crate::archives::{Archives, ClassFile, ModuleInfo, PUBLIC, STATIC};
use crate::project::{DiagnosticProject as _, Expected, Project};

const UNNAMED: &str = "the unnamed module";

/// `body` in a method of class `m.p.C` of the module `m`, which requires
/// `api`. The type `x.T` of `api`'s signatures is in the module `hid`, which
/// `api` requires as `passed` says and `hid` exports as `exports` says.
fn reader_of_sources(passed: &str, exports: &str, body: &str) -> Project {
    Project::new(&[
        ("m/module-info.java", "module m { requires api; }"),
        (
            "m/p/C.java",
            &format!("package p; class C extends api.Base {{ C self; void f() {{ {body} }} }}"),
        ),
        (
            "api/module-info.java",
            &format!("module api {{ exports api; {passed} }}"),
        ),
        (
            "api/api/Api.java",
            "package api; public class Api { public static x.T t() { return null; } \
             public x.T field; public static Api it() { return null; } }",
        ),
        (
            "api/api/Base.java",
            "package api; public class Base extends x.T { protected x.T inherited; }",
        ),
        (
            "hid/module-info.java",
            &format!("module hid {{ {exports} }}"),
        ),
        (
            "hid/x/T.java",
            "package x; public class T { public int n; public void go() { } \
             public T next() { return null; } public static void stop() { } \
             public class N { public void go() { } } public N inner; }",
        ),
    ])
}

const UNREAD: &[&str] = &["T", "x", "module 'hid'", "module 'm'"];

#[test]
fn a_member_of_a_class_in_a_module_that_is_not_read_is_reported_where_it_is_selected() {
    let cases: &[(&str, &[Expected<'_>])] = &[
        (
            "api.Api.t().go();",
            &[(MemberOfUnreadModule, "⟦.go⟧", UNREAD)],
        ),
        (
            "int i = api.Api.t().n;",
            &[(MemberOfUnreadModule, "⟦.n⟧", UNREAD)],
        ),
        (
            "int i = api.Api.it().field.n;",
            &[(MemberOfUnreadModule, "⟦.n⟧", UNREAD)],
        ),
        // The value a local holds, and the one a parameter would.
        (
            "var t = api.Api.t(); t.go();",
            &[(MemberOfUnreadModule, "t⟦.go⟧", UNREAD)],
        ),
        (
            "inherited.go();",
            &[(MemberOfUnreadModule, "⟦.go⟧", UNREAD)],
        ),
        // Each selection is its own.
        (
            "api.Api.t().next().go();",
            &[
                (MemberOfUnreadModule, "⟦.next⟧", UNREAD),
                (MemberOfUnreadModule, "⟦.go⟧", UNREAD),
            ],
        ),
        // A nested class is named with those around it.
        (
            "api.Api.t().inner.go();",
            &[
                (MemberOfUnreadModule, "⟦.inner⟧", UNREAD),
                (
                    MemberOfUnreadModule,
                    "⟦.go⟧",
                    &["T.N", "x", "module 'hid'", "module 'm'"],
                ),
            ],
        ),
        // The value is not looked into.
        ("api.Api.t(); Object o = api.Api.it().field;", &[]),
        ("api.Api.it().field = null; api.Api.it();", &[]),
        // Members the class itself has are no selection through a value.
        ("this.go(); super.go(); go(); self.f();", &[]),
        ("api.Api.t().gone();", &[]),
    ];
    for (body, expected) in cases {
        reader_of_sources("requires hid;", "exports x;", body).expect(body, "m/p/C.java", expected);
    }
}

#[test]
fn a_member_is_reached_where_its_module_is_read_and_exports_it() {
    let hidden: &[Expected<'_>] = &[(TypeNotVisibleAcrossModule, "⟦.go⟧", &["T", "hid", "x", "m"])];
    for (passed, exports, expected) in [
        ("requires transitive hid;", "exports x;", &[] as &[_]),
        ("requires transitive hid;", "exports x to api, m;", &[]),
        ("requires transitive hid;", "exports x to api;", hidden),
        ("requires transitive hid;", "", hidden),
        // Not read comes before not exported.
        (
            "requires hid;",
            "",
            &[(MemberOfUnreadModule, "⟦.go⟧", UNREAD)],
        ),
    ] {
        reader_of_sources(passed, exports, "api.Api.t().go();").expect(
            &format!("{passed} {exports}"),
            "m/p/C.java",
            expected,
        );
    }
}

#[test]
fn an_option_adds_the_read_or_the_export_a_member_lacks() {
    let add = |args: &[&str], passed: &str, exports: &str, expected: &[Expected<'_>]| {
        reader_of_sources(passed, exports, "api.Api.t().go();")
            .javac(args)
            .expect(&format!("{args:?}"), "m/p/C.java", expected);
    };
    add(
        &["--add-reads", "m=hid"],
        "requires hid;",
        "exports x;",
        &[],
    );
    add(
        &["--add-reads", "api=m"],
        "requires hid;",
        "exports x;",
        &[(MemberOfUnreadModule, "⟦.go⟧", UNREAD)],
    );
    add(
        &["--add-exports", "hid/x=m"],
        "requires transitive hid;",
        "",
        &[],
    );
}

/// The reads of the whole file are checked: a field's initializer and an
/// annotation beside a method.
#[test]
fn a_member_in_a_field_initializer_is_checked() {
    let text = "package p; class D { int n = api.Api.t().n; { api.Api.t().go(); } }";
    Project::new(&[
        ("m/module-info.java", "module m { requires api; }"),
        ("m/p/D.java", text),
        (
            "api/module-info.java",
            "module api { exports api; requires hid; }",
        ),
        (
            "api/api/Api.java",
            "package api; public class Api { public static x.T t() { return null; } }",
        ),
        ("hid/module-info.java", "module hid { exports x; }"),
        (
            "hid/x/T.java",
            "package x; public class T { public int n; public void go() { } }",
        ),
    ])
    .expect(
        text,
        "m/p/D.java",
        &[
            (MemberOfUnreadModule, "⟦.n⟧", UNREAD),
            (MemberOfUnreadModule, "⟦.go⟧", UNREAD),
        ],
    );
}

/// An import of the class is the one error, and the value declared with it
/// has an erroneous type.
#[test]
fn a_type_reported_where_it_is_named_silences_the_members_of_its_values() {
    let named = "⟦x.T⟧";
    for body in [
        "x.T t = null; t.go();",
        "x.T.stop();",
        "x.T t = null; t.next(); int i = t.n;",
    ] {
        let case = Project::new(&[
            ("m/module-info.java", "module m { }"),
            (
                "m/p/C.java",
                &format!("package p; class C {{ void f() {{ {body} }} }}"),
            ),
            ("hid/module-info.java", "module hid { exports x; }"),
            (
                "hid/x/T.java",
                "package x; public class T { public int n; public void go() { } \
                 public T next() { return null; } public static void stop() { } }",
            ),
        ]);
        case.expect(
            body,
            "m/p/C.java",
            &[(
                vlie_diagnostics::DiagnosticKind::PackageNotVisible,
                named,
                &["x", "m", "hid"],
            )],
        );
    }
}

/// Asserts that the members `body` selects in a method of `m.p.C` say
/// nothing beside `named`, the places of the file that name `x.T`. The
/// module `m` doesn't read the module of `x.T`, and its class `p.D` names it
/// too.
fn expect_erroneous(body: &str, members: &str, named: &[&str]) {
    let text = format!("package p; class C extends D {{ {members} void f(D d) {{ {body} }} }}");
    let expected: Vec<Expected<'_>> = named
        .iter()
        .map(|place| {
            let unread: &[&str] = &["x", "m", "hid"];
            (PackageNotVisible, *place, unread)
        })
        .collect();
    Project::new(&[
        ("m/module-info.java", "module m { }"),
        ("m/p/C.java", &text),
        (
            "m/p/D.java",
            "package p; class D { x.T t; x.T m() { return null; } x.T[] array; \
             Box<x.T> box; Box<? extends x.T> any() { return null; } \
             static x.T shared; D self; }",
        ),
        (
            "m/p/Box.java",
            "package p; class Box<E> { E held; E get() { return held; } }",
        ),
        ("hid/module-info.java", "module hid { exports x; }"),
        (
            "hid/x/T.java",
            "package x; public class T { public int n; public void go() { } \
             public T next() { return null; } }",
        ),
    ])
    .expect(&text, "m/p/C.java", &expected);
}

/// javac gives a declaration that names an invisible class an erroneous
/// type, in whichever file of the module it stands.
#[test]
fn a_value_declared_in_the_module_with_an_invisible_class_has_no_members_to_miss() {
    for body in [
        "d.t.go();",
        "int i = d.t.n;",
        "d.m().go();",
        "d.t.next().go();",
        "d.self.t.go();",
        "D.shared.go();",
        "t.go(); m().go(); this.t.go(); super.t.go();",
        "d.array[0].go();",
        "d.box.get().go();",
        "d.box.held.go();",
        "d.any().get().go();",
        "var v = d.t; v.go();",
        "var v = d.box; var w = v.get(); w.go();",
        "for (var v : d.array) v.go();",
    ] {
        expect_erroneous(body, "", &[]);
    }
}

#[test]
fn a_value_declared_in_the_file_with_an_invisible_class_has_no_members_to_miss() {
    for (body, members, named) in [
        ("this.own.go(); own.go();", "x.T own;", "⟦x.T⟧ own"),
        ("make().go();", "x.T make() { return null; }", "⟦x.T⟧ make"),
        ("own[0].go();", "x.T[] own;", "⟦x.T⟧[]"),
        ("((x.T) d).go();", "", "⟦x.T⟧)"),
        ("new x.T().go();", "", "⟦x.T⟧()"),
        ("x.T v = d.t; v.go();", "", "⟦x.T⟧ v"),
        ("x.T[] v = null; v[0].go();", "", "⟦x.T⟧[]"),
        ("for (x.T v : d.array) v.go();", "", "⟦x.T⟧ v"),
        (
            "x.T v = null; new Object() { void g() { v.go(); } };",
            "",
            "⟦x.T⟧ v",
        ),
        ("", "void g(x.T v) { v.go(); }", "⟦x.T⟧ v"),
        ("", "void g(Box<x.T> v) { v.get().go(); }", "⟦x.T⟧>"),
    ] {
        expect_erroneous(body, members, &[named]);
    }
}

/// The signature of another module keeps its class, whatever else the
/// file's module names it in.
#[test]
fn a_value_of_another_module_has_its_class_beside_a_declaration_that_has_none() {
    for (body, sites) in [
        ("a.t().go();", 1),
        ("a.field.go();", 1),
        ("a.array()[0].go();", 1),
        ("var v = a.t(); v.go();", 1),
        ("id(a.t()).go();", 1),
        ("var v = api.Api.it().t(); v.go(); v.go();", 2),
        ("a.t(); bad.go();", 0),
    ] {
        let text = format!(
            "package p; class C {{ x.T bad; static <E> E id(E e) {{ return e; }} \
             void f(api.Api a) {{ {body} }} }}"
        );
        let project = Project::new(&[
            ("m/module-info.java", "module m { requires api; }"),
            ("m/p/C.java", &text),
            (
                "api/module-info.java",
                "module api { exports api; requires hid; }",
            ),
            (
                "api/api/Api.java",
                "package api; public class Api { public static Api it() { return null; } \
                 public x.T t() { return null; } public x.T field; \
                 public x.T[] array() { return null; } }",
            ),
            ("hid/module-info.java", "module hid { exports x; }"),
            (
                "hid/x/T.java",
                "package x; public class T { public void go() { } }",
            ),
        ]);
        let found = project.module_diagnostics("m/p/C.java");
        let members: Vec<&str> = found
            .iter()
            .filter(|d| d.kind == MemberOfUnreadModule)
            .map(|d| &text[d.range])
            .collect();
        assert_eq!(members, vec![".go"; sites], "{body}: {found:?}");
        assert_eq!(found.len(), sites + 1, "{body}: {found:?}");
    }
}

/// A module of the sources that no root resolves may be on the class path.
#[test]
fn the_unnamed_module_judges_a_source_module_only_once_it_is_resolved() {
    for (args, member, signature) in [
        (&[] as &[&str], false, false),
        (&["--add-modules", "api"], false, false),
        (&["--add-modules", "api,hid"], true, true),
    ] {
        let user = (
            "use/C.java",
            "class C { void f() { api.Api.t().go(); lib.Src.t(); } }",
        );
        let source = (
            "lib/Src.java",
            "package lib; public class Src { public static x.T t() { return null; } }",
        );
        let expected: Vec<Expected<'_>> = [
            (
                member,
                (
                    TypeNotVisibleAcrossModule,
                    "⟦.go⟧",
                    &["T", "hid", "x", UNNAMED] as &[&str],
                ),
            ),
            (
                signature,
                (
                    SignatureClassNotFound,
                    "Src.t⟦(⟧",
                    &["x.T", "x", "hid"] as &[&str],
                ),
            ),
        ]
        .into_iter()
        .filter_map(|(reported, expected)| reported.then_some(expected))
        .collect();
        Project::new(&[
            user,
            source,
            ("api/module-info.java", "module api { exports api; }"),
            (
                "api/api/Api.java",
                "package api; public class Api { public static x.T t() { return null; } }",
            ),
            ("hid/module-info.java", "module hid { }"),
            (
                "hid/x/T.java",
                "package x; public class T { public void go() { } }",
            ),
        ])
        .with_archives(archives())
        .compiled(&[(user.0, "use"), (source.0, "lib")], None)
        .javac(args)
        .expect(&format!("{args:?}"), user.0, &expected);
    }
}

/// A JDK whose module `java.base` exports `open` and keeps `shut`, whose
/// signatures also name `lost.Lost` of a module no root resolves, with the
/// class path archive `lib.jar` whose signatures name the same classes.
fn archives() -> Archives {
    let base = ModuleInfo {
        name: "java.base",
        exports: &[("java.lang", &[]), ("open", &[]), ("shut", &["jdk.lost"])],
        ..ModuleInfo::default()
    };
    let lost = ModuleInfo {
        name: "jdk.lost",
        exports: &[("lost", &["java.base"])],
        ..ModuleInfo::default()
    };
    let signatures: &[(&str, &str, u16)] = &[
        ("open", "()Lopen/Open;", PUBLIC | STATIC),
        ("shut", "()Lshut/Shut;", PUBLIC | STATIC),
        ("lost", "()Llost/Lost;", PUBLIC | STATIC),
        ("shutToo", "()Lshut/Shut;", PUBLIC | STATIC),
    ];
    let fields: &[(&str, &str, u16)] = &[("SHUT", "Lshut/Shut;", PUBLIC | STATIC)];
    let go: &[(&str, &str, u16)] = &[("go", "()V", PUBLIC), ("next", "()Lshut/Shut;", PUBLIC)];
    Archives::new()
        .jdk(&[
            (
                base,
                &[
                    ClassFile::class("java/lang/Object"),
                    ClassFile::class("java/lang/String"),
                    ClassFile::class("open/Api")
                        .methods(signatures)
                        .fields(fields),
                    ClassFile::class("open/Open").methods(go),
                    ClassFile::class("shut/Shut")
                        .methods(go)
                        .fields(&[("n", "I", PUBLIC)]),
                ],
            ),
            (lost, &[ClassFile::class("lost/Lost").methods(go)]),
        ])
        .jar(
            "lib.jar",
            None,
            &[ClassFile::class("lib/Lib")
                .methods(signatures)
                .fields(fields)],
        )
}

/// Asserts what `body` reports in a method of a class of the unnamed module.
fn expect_unnamed(args: &[&str], body: &str, expected: &[Expected<'_>]) {
    let text = format!("class C {{ void f() {{ {body} }} void g(Object o) {{ }} }}");
    Project::new(&[("C.java", &text)])
        .with_archives(archives())
        .javac(args)
        .expect(body, "C.java", expected);
}

const SHUT: &[&str] = &["Shut", "java.base", "shut", UNNAMED];
const LOST: &[&str] = &["Lost", "lost", "module 'jdk.lost'", UNNAMED];
const SHUT_CLASS: &[&str] = &["shut.Shut", "shut", "java.base"];

#[test]
fn the_unnamed_module_reaches_a_member_through_the_signature_of_a_named_module() {
    let cases: &[(&str, &[Expected<'_>])] = &[
        ("open.Api.open().go();", &[]),
        (
            "open.Api.shut().go();",
            &[(TypeNotVisibleAcrossModule, "⟦.go⟧", SHUT)],
        ),
        (
            "int i = open.Api.SHUT.n;",
            &[(TypeNotVisibleAcrossModule, "⟦.n⟧", SHUT)],
        ),
        (
            "open.Api.lost().go();",
            &[(MemberOfUnreadModule, "⟦.go⟧", LOST)],
        ),
        ("open.Api.shut(); Object o = open.Api.SHUT;", &[]),
    ];
    for (body, expected) in cases {
        expect_unnamed(&[], body, expected);
    }
    expect_unnamed(
        &["--add-exports", "java.base/shut=ALL-UNNAMED"],
        "open.Api.shut().go();",
        &[],
    );
    expect_unnamed(
        &["--add-modules", "jdk.lost"],
        "open.Api.lost().go();",
        &[(
            TypeNotVisibleAcrossModule,
            "⟦.go⟧",
            &["Lost", "jdk.lost", "lost", UNNAMED],
        )],
    );
}

/// javac reports the class at the `(` of the call, or at the `.` that first
/// needs the class of a field.
#[test]
fn a_class_path_signature_names_a_class_the_unnamed_module_finds() {
    let cases: &[(&str, &[Expected<'_>])] = &[
        ("lib.Lib.open().go();", &[]),
        (
            "lib.Lib.shut();",
            &[(SignatureClassNotFound, "shut⟦(⟧)", SHUT_CLASS)],
        ),
        // The call has an erroneous type, and its members say nothing more.
        (
            "lib.Lib.shut().go();",
            &[(SignatureClassNotFound, "shut⟦(⟧)", SHUT_CLASS)],
        ),
        (
            "lib.Lib.SHUT.next();",
            &[(SignatureClassNotFound, "SHUT⟦.⟧next", SHUT_CLASS)],
        ),
        (
            "int i = lib.Lib.SHUT.n;",
            &[(SignatureClassNotFound, "SHUT⟦.⟧n", SHUT_CLASS)],
        ),
        (
            "Object o = lib.Lib.SHUT;",
            &[(SignatureClassNotFound, "Lib⟦.⟧SHUT", SHUT_CLASS)],
        ),
        (
            "lib.Lib.lost();",
            &[(
                SignatureClassNotFound,
                "lost⟦(⟧)",
                &["lost.Lost", "lost", "jdk.lost"],
            )],
        ),
        // javac looks a class up once.
        (
            "lib.Lib.shut(); lib.Lib.shutToo(); g(lib.Lib.SHUT);",
            &[(SignatureClassNotFound, "shut⟦(⟧)", SHUT_CLASS)],
        ),
    ];
    for (body, expected) in cases {
        expect_unnamed(&[], body, expected);
    }
    expect_unnamed(
        &["--add-exports", "java.base/shut=ALL-UNNAMED"],
        "lib.Lib.shut().go();",
        &[],
    );
}

/// A class the file's own import reports is not looked up again.
#[test]
fn a_class_named_in_the_file_is_not_missed_in_a_signature() {
    let text = "class C { void f() { lib.Lib.shut(); } shut.Shut s; }";
    Project::new(&[("C.java", text)])
        .with_archives(archives())
        .expect(
            text,
            "C.java",
            &[(
                PackageNotExportedToUnnamed,
                "⟦shut.Shut⟧",
                &["shut", "java.base"],
            )],
        );
}

/// A value's class was found or missed by the signature that produced it,
/// which its locals pass on.
#[test]
fn a_local_passes_on_the_signature_its_value_came_from() {
    let chain = |first: &str, length: usize| {
        let mut body = format!("var a0 = {first}; ");
        for index in 1..length {
            body.push_str(&format!("var a{index} = a{}; ", index - 1));
        }
        body.push_str(&format!("a{}.go();", length - 1));
        body
    };
    for length in [1, 2, 300] {
        expect_unnamed(
            &[],
            &chain("open.Api.shut()", length),
            &[(TypeNotVisibleAcrossModule, "⟦.go⟧", SHUT)],
        );
        expect_unnamed(
            &[],
            &chain("lib.Lib.shut()", length),
            &[(SignatureClassNotFound, "shut⟦(⟧)", SHUT_CLASS)],
        );
    }
    // A later assignment gives the local no other class.
    expect_unnamed(
        &[],
        "var a = open.Api.shut(); a = lib.Lib.shut(); a.go();",
        &[
            (SignatureClassNotFound, "Lib.shut⟦(⟧)", SHUT_CLASS),
            (TypeNotVisibleAcrossModule, "⟦.go⟧", SHUT),
        ],
    );
}

/// Every selection asks for the producer of one local.
#[test]
fn many_members_of_one_local_are_each_reported() {
    let uses: String = (0..200)
        .map(|index| format!("/*{index}*/a.go(); "))
        .collect();
    let patterns: Vec<String> = (0..200).map(|index| format!("/*{index}*/a⟦.go⟧")).collect();
    let expected: Vec<Expected<'_>> = patterns
        .iter()
        .map(|pattern| (TypeNotVisibleAcrossModule, pattern.as_str(), SHUT))
        .collect();
    expect_unnamed(&[], &format!("var a = open.Api.shut(); {uses}"), &expected);
}

/// JLS 6.3: a local is in scope in its own initializer.
#[test]
fn a_local_initialized_from_itself_has_no_producer() {
    for body in ["C a = a; a.g(a);", "C a = (a); a.f();", "C a; a.f();"] {
        expect_unnamed(&[], body, &[]);
    }
}

/// A source of another compilation stands on the class path as its class
/// file; one of the same compilation reports its signature itself.
#[test]
fn the_sources_of_another_compilation_are_read_as_class_files() {
    let user = ("use/C.java", "class C { void f() { lib.Src.shut(); } }");
    let source = (
        "lib/Src.java",
        "package lib; public class Src { public static shut.Shut shut() { return null; } }",
    );
    for (case, compilation, expected) in [
        (
            "another",
            "lib",
            &[(SignatureClassNotFound, "shut⟦(⟧)", SHUT_CLASS)] as &[Expected<'_>],
        ),
        ("the same", "use", &[]),
    ] {
        Project::new(&[user, source])
            .with_archives(archives())
            .compiled(&[(user.0, "use"), (source.0, compilation)], None)
            .expect(case, user.0, expected);
    }
}

/// Beside a module path the class path is the unnamed module, which a named
/// module reads only when an option says so.
#[test]
fn a_named_module_reads_no_class_of_the_class_path() {
    let named = ModuleInfo {
        name: "named",
        exports: &[("named", &[])],
        ..ModuleInfo::default()
    };
    let plain: &[(&str, &str, u16)] = &[("go", "()V", PUBLIC)];
    let make: &[(&str, &str, u16)] = &[("plain", "()Lplain/Plain;", PUBLIC | STATIC)];
    let path: &[&str] = &["--module-path", "{lib}/named.jar"];
    for (args, expected) in [
        (
            path.to_vec(),
            &[(
                MemberOfUnreadModule,
                "⟦.go⟧",
                &["Plain", "plain", UNNAMED, "module 'm'"] as &[&str],
            )] as &[Expected<'_>],
        ),
        ([path, &["--add-reads", "m=ALL-UNNAMED"]].concat(), &[]),
        (
            [path, &["--add-reads", "m=named"]].concat(),
            &[(
                MemberOfUnreadModule,
                "⟦.go⟧",
                &["Plain", "plain", UNNAMED, "module 'm'"],
            )],
        ),
        // With no module path the jars are modules the build places.
        (Vec::new(), &[]),
    ] {
        let archives = Archives::new()
            .standard_jdk()
            .jar(
                "named.jar",
                Some(named),
                &[ClassFile::class("named/Named").methods(make)],
            )
            .jar(
                "plain.jar",
                None,
                &[ClassFile::class("plain/Plain").methods(plain)],
            );
        Project::new(&[
            ("m/module-info.java", "module m { requires named; }"),
            (
                "m/p/C.java",
                "package p; class C { void f() { named.Named.plain().go(); } }",
            ),
        ])
        .with_archives(archives)
        .javac(&args)
        .expect(&format!("{args:?}"), "m/p/C.java", expected);
    }
}

/// A compiled generic constructor and a callable reference may accept a
/// class from a package the reader cannot itself name. Their types still
/// describe the actual signature of that class.
#[test]
fn compiled_creation_and_reference_keep_hidden_formals() {
    use crate::archives::ABSTRACT;
    use vlie_core::type_record::{SemanticShape, TypeCoordinates, TypeRole};

    let archive = Archives::new().standard_jdk().jar(
        "api.jar",
        Some(ModuleInfo {
            name: "api",
            exports: &[("api", &[])],
            ..ModuleInfo::default()
        }),
        &[
            ClassFile::class("api/Api").methods(&[
                ("make", "()Lapi/hidden/Hidden;", PUBLIC | STATIC),
                (
                    "accept",
                    "(Lapi/hidden/Hidden;)Lapi/hidden/Hidden;",
                    PUBLIC | STATIC,
                ),
            ]),
            ClassFile {
                class_signature: Some("<T:Ljava/lang/Object;>Ljava/lang/Object;"),
                ..ClassFile::class("api/Box").methods(&[(
                    "<init>",
                    "(Lapi/hidden/Hidden;)V",
                    PUBLIC,
                )])
            },
            ClassFile {
                signatures: &[("create", "(Lapi/Visible;)Lapi/Box<Ljava/lang/String;>;")],
                ..ClassFile::interface("api/Maker").methods(&[(
                    "create",
                    "(Lapi/Visible;)Lapi/Box;",
                    PUBLIC | ABSTRACT,
                )])
            },
            ClassFile::interface("api/Action").methods(&[(
                "apply",
                "(Lapi/Visible;)Ljava/lang/Object;",
                PUBLIC | ABSTRACT,
            )]),
            ClassFile {
                superclass: Some("api/hidden/Hidden"),
                ..ClassFile::class("api/Visible")
            },
            ClassFile::class("api/hidden/Hidden"),
        ],
    );
    let path = "client/client/Use.java";
    let text = "package client; import api.*; class Use { void use() { \
        Box<String> box = new Box<>(Api.make()); Maker maker = Box<String>::new; \
        Action action = Api::accept; } }";
    let project = Project::new(&[
        ("client/module-info.java", "module client { requires api; }"),
        (path, text),
    ])
    .with_archives(archive)
    .javac(&["--module-path", "{lib}/api.jar"]);
    let assert_signatures = |project: &Project| {
        project.expect("compiled signatures", path, &[]);
        let records = vlie_inference_bodies::type_records::collect_file(
            project.db.db(),
            project.file(path),
            path.to_string(),
            text,
        );
        let coordinates = TypeCoordinates::new(text);
        for expression in ["new Box<>(Api.make())", "Box<String>::new", "Api::accept"] {
            let start = text.find(expression).unwrap();
            let end = start + expression.len();
            let (start, end) = (
                coordinates.byte_position(start).unwrap(),
                coordinates.byte_position(end).unwrap(),
            );
            assert!(
                records.iter().any(|record| {
                    record.role == TypeRole::Signature
                        && record.range.start == start
                        && record.range.end == end
                        && matches!(&record.ty.shape, SemanticShape::Function { parameters, .. }
                        if parameters.len() == 1 && matches!(&parameters[0].shape,
                            SemanticShape::Nominal { name, .. } if name == "api.hidden.Hidden"))
                }),
                "signature of {expression}: {records:#?}"
            );
        }
    };
    assert_signatures(&project);
    let project = project.javac(&[
        "--module-path",
        "{lib}/api.jar",
        "--add-exports",
        "api/api.hidden=client",
    ]);
    assert_signatures(&project);
}

/// A generic constructor reference resolves its written formals where the
/// constructor is declared and substitutes the enclosing instance's type.
/// The same scope is needed when the inner class comes from a class file.
#[test]
fn reference_signatures_use_member_and_enclosing_type_scope() {
    use vlie_core::type_record::{SemanticShape, TypeCoordinates, TypeRole};

    let path = "Client.java";
    let source = "class Outer<T> {\n\
        static class Part {}\n\
        Part pick(Part part) { return part; }\n\
        class Inner<U> { Inner(T first, U second) {} }\n\
    }\n\
    interface Maker<A, B, R> { R make(A a, B b); }\n\
    interface One<A, R> { R make(A a); }\n\
    class Client extends Outer<String> {\n\
        void use() {\n\
            Maker<String, String, Outer<String>.Inner<String>> inner = Inner<String>::new;\n\
            One<Outer.Part, Outer.Part> ref = this::pick;\n\
            class Marker {}\n\
            class Local<U> { Local(Marker marker, U value) {} }\n\
            Maker<Marker, String, Local<String>> local = Local<String>::new;\n\
        }\n\
    }";
    let project = Project::new(&[(path, source)]).with_archives(Archives::new().standard_jdk());
    let assert_signatures = |project: &Project, text: &str, expressions: &[(&str, &[&str])]| {
        let records = vlie_inference_bodies::type_records::collect_file(
            project.db.db(),
            project.file(path),
            path.to_string(),
            text,
        );
        let coordinates = TypeCoordinates::new(text);
        for &(expression, names) in expressions {
            let start = text.find(expression).unwrap();
            let end = start + expression.len();
            let (start, end) = (
                coordinates.byte_position(start).unwrap(),
                coordinates.byte_position(end).unwrap(),
            );
            assert!(records.iter().any(|record| {
                record.role == TypeRole::Signature
                    && record.range.start == start && record.range.end == end
                    && matches!(&record.ty.shape, SemanticShape::Function { parameters, .. }
                        if parameters.len() == names.len() && parameters.iter().zip(names).all(|(param, &expected)| matches!(&param.shape,
                            SemanticShape::Nominal { name, .. } if name == expected)))
            }), "signature of {expression}: {records:#?}");
        }
    };
    assert_signatures(
        &project,
        source,
        &[
            (
                "Inner<String>::new",
                &["java.lang.String", "java.lang.String"],
            ),
            ("this::pick", &["Outer.Part"]),
            ("Local<String>::new", &["Marker", "java.lang.String"]),
        ],
    );

    let archive = Archives::new().standard_jdk().jar(
        "outer.jar",
        None,
        &[
            ClassFile {
                class_signature: Some("<T:Ljava/lang/Object;>Ljava/lang/Object;"),
                ..ClassFile::class("api/Outer")
            },
            ClassFile {
                class_signature: Some("<U:Ljava/lang/Object;>Ljava/lang/Object;"),
                nested: &[PUBLIC],
                signatures: &[("<init>", "(TT;TU;)V")],
                ..ClassFile::class("api/Outer$Inner").methods(&[(
                    "<init>",
                    "(Lapi/Outer;Ljava/lang/Object;Ljava/lang/Object;)V",
                    PUBLIC,
                )])
            },
        ],
    );
    let source = "import api.Outer;\n\
        interface Maker<A, B, R> { R make(A a, B b); }\n\
        class Client extends Outer<String> {\n\
            void use() {\n\
                Maker<String, String, Outer<String>.Inner<String>> inner = Outer<String>.Inner<String>::new;\n\
            }\n\
        }";
    let project = Project::new(&[(path, source)]).with_archives(archive);
    assert_signatures(
        &project,
        source,
        &[(
            "Outer<String>.Inner<String>::new",
            &["java.lang.String", "java.lang.String"],
        )],
    );
}
