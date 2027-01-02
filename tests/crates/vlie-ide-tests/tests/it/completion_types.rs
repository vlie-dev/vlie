// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The types a list offers, by the names the file can write, and the types
//! and packages of an import directive (SPC-0300).

use smol_str::SmolStr;
use vlie_core::Language;
use vlie_salsa::{ClasspathInput, SourceFile, TestDb};

use super::completion_public::{end_of, labels};
use vlie_ide_completion::completion::*;
use vlie_ide_tests::test_jar::classpath_of;

/// The completions after `needle` in the last of `files`, with a classpath
/// of `entries`.
fn complete(files: &[(Language, &str)], entries: &[&str], needle: &str) -> Completions {
    complete_on_classpath(files, needle, |db| classpath_of(db, entries))
}

/// Completions with real class files, giving the binary name and, for
/// member classes, the explicit outer and simple names in InnerClasses.
fn complete_with_members(
    files: &[(Language, &str)],
    entries: &[(&str, Option<(&str, &str)>)],
    needle: &str,
) -> Completions {
    complete_on_classpath(files, needle, |db| {
        let dir = tempfile::tempdir().unwrap();
        let classes: Vec<_> = entries
            .iter()
            .map(|&(name, member)| {
                (
                    format!("{name}.class"),
                    vlie_test_support::class_file::class_file(name, "java/lang/Object", 52, member),
                )
            })
            .collect();
        let entries: Vec<_> = classes
            .iter()
            .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
            .collect();
        let entry = vlie_ide_tests::library_jar::jar_of(dir.path().join("members.jar"), &entries);
        let classpath = ClasspathInput::new(db.db(), vec![entry].into());
        db.db_mut().set_classpath(classpath);
        dir
    })
}

fn complete_on_classpath(
    files: &[(Language, &str)],
    needle: &str,
    install: impl FnOnce(&mut TestDb) -> tempfile::TempDir,
) -> Completions {
    let mut db = TestDb::new();
    let added: Vec<SourceFile> = files
        .iter()
        .map(|(language, text)| db.add_file_lang(text, *language).0)
        .collect();
    let _jar = install(&mut db);
    db.seal_workspace();
    let text = files[files.len() - 1].1;
    completion(db.db(), added[added.len() - 1], end_of(text, needle))
}

fn item<'a>(found: &'a Completions, label: &str) -> &'a CompletionItem {
    found
        .items
        .iter()
        .find(|item| item.label == label)
        .unwrap_or_else(|| panic!("no {label} in {:?}", labels(found)))
}

/// REQ-1353: the directive ends with its `;` or, in Kotlin, its line, so
/// what follows the last import completes as any other name.
#[test]
fn a_name_after_the_last_import_is_no_import() {
    use vlie_salsa::AvailabilityLevel::*;
    for (language, text, needle, expected) in [
        (Language::Kotlin, "import p.Box\n\nfu", "\nfu", "fun"),
        (Language::Kotlin, "import p.*\nfu", "\nfu", "fun"),
        (Language::Java, "import p.*;\nclass A {}\nA", ";\n", "A"),
        (Language::Java, "import p.Box;\nclass A {}\nA", ";\n", "A"),
    ] {
        for level in [OpenFilesParsed, FullSemantic] {
            let mut db = TestDb::at_availability(level);
            db.add_file_lang("package p;\npublic class Box {}", Language::Java);
            db.add_file_lang("package p.inner;\npublic class Deep {}", Language::Java);
            let file = db.add_file_lang(text, language).0;
            db.seal_workspace();
            let found = completion(db.db(), file, end_of(text, needle));
            let names = labels(&found);
            assert!(names.contains(&expected), "{level:?} {text:?}: {names:?}");
            assert!(!names.contains(&"inner"), "{level:?} {text:?}: {names:?}");
        }
    }
}

/// REQ-1353: only a segment after a `.` continues the path an import has.
#[test]
fn a_finished_import_path_offers_nothing_without_its_dot() {
    let outer = "package p;\npublic class Outer { public static class Inner {} }";
    for (text, needle, expected) in [
        ("import p.Outer.", "Outer.", &["Inner"][..]),
        ("import p.Outer ", "Outer ", &[]),
        ("import p.Outer as ", "as ", &[]),
    ] {
        let files = [(Language::Java, outer), (Language::Kotlin, text)];
        assert_eq!(labels(&complete(&files, &[], needle)), expected, "{text:?}");
    }
}

/// REQ-1353: an import offers a type of the unnamed package under its own
/// name in Kotlin, and in Java, which can't import one (JLS 7.5), not at all.
#[test]
fn an_import_offers_a_type_of_the_unnamed_package_to_kotlin_only() {
    let root = (Language::Java, "public class Root {}");
    let kotlin = complete(&[root, (Language::Kotlin, "import ")], &[], "import ");
    assert_eq!(labels(&kotlin), ["Root"]);
    let java = complete(&[root, (Language::Java, "import ")], &[], "import ");
    assert_eq!(labels(&java), [""; 0]);
}

/// REQ-1353: an import offers no type the file can't access.
#[test]
fn an_import_offers_only_accessible_workspace_types() {
    let types = (
        Language::Java,
        "package p;\npublic class Shown { static class Inner {} }\nclass Hidden {}",
    );
    for user in [
        (Language::Java, "import p."),
        (Language::Kotlin, "import p."),
    ] {
        let found = complete(&[types, user], &[], "import p.");
        assert_eq!(labels(&found), ["Shown"], "{:?}", user.0);
    }
}

/// REQ-1353: an import offers the member types of a library class, as it
/// does those of a workspace class.
#[test]
fn an_import_offers_the_member_types_of_a_library_class() {
    let user = [(Language::Java, "import x.Outer.")];
    let entries = [
        ("x/Outer", None),
        ("x/Outer$Inner", Some(("x/Outer", "Inner"))),
        ("x/Outer$Inner$Deep", Some(("x/Outer$Inner", "Deep"))),
        ("x/Outer$1", None),
        ("x/Outer$Literal", None),
    ];
    assert_eq!(
        labels(&complete_with_members(&user, &entries, "Outer.")),
        ["Inner"]
    );
    let user = [(Language::Java, "import x.Outer.Inner.")];
    assert_eq!(
        labels(&complete_with_members(&user, &entries, "Inner.")),
        ["Deep"]
    );
}

/// A segment in backticks names the package without them.
#[test]
fn a_quoted_package_segment_continues_its_package() {
    let types = (Language::Kotlin, "package p.`in`\nclass Box");
    let import = [types, (Language::Kotlin, "import p.`in`.")];
    assert_eq!(labels(&complete(&import, &[], "`in`.")), ["Box"]);
    let name = [types, (Language::Kotlin, "fun f() { val b = p.`in`.Bo }")];
    assert!(labels(&complete(&name, &[], "`in`.Bo")).contains(&"Box"));
}

/// A workspace type of another package is offered only where the file can
/// access it (JLS 6.6.1), as a library type is.
#[test]
fn a_type_of_another_package_must_be_accessible() {
    let java = (
        Language::Java,
        "package p;\npublic class HelperShown {}\nclass HelperHidden {}",
    );
    let kotlin = (
        Language::Kotlin,
        "package p\nclass HelperSeen\nprivate class HelperPrivate",
    );
    for user in [
        (Language::Java, "package q;\nclass A { Helper }"),
        (Language::Kotlin, "package q\nclass A { val a: Helper }"),
    ] {
        let found = complete(&[java, kotlin, user], &[], " Helper");
        assert_eq!(
            labels(&found),
            ["HelperSeen", "HelperShown"],
            "{:?}",
            user.0
        );
    }
    let same = (Language::Kotlin, "package p\nclass A { val a: HelperP }");
    let found = complete(&[java, kotlin, same], &[], ": HelperP");
    assert_eq!(labels(&found), [""; 0]);
}

/// REQ-8355: Java can't import a type of the unnamed package (JLS 7.5), and
/// Kotlin can, a top-level function too.
#[test]
fn a_declaration_of_the_unnamed_package_is_imported_in_kotlin_only() {
    let root = (
        Language::Kotlin,
        "class Rooted\nfun rooted() {}\nval rootedItem = 1\ntypealias RootedAs = Int",
    );
    let java = (Language::Java, "package q;\nclass A { Root }");
    let found = complete(&[root, java], &["Rootlib"], "{ Root");
    assert_eq!(labels(&found), [""; 0]);
    let kotlin = (Language::Kotlin, "package q\nfun f() { Root }");
    let found = complete(&[root, kotlin], &["Rootlib"], "{ Root");
    for (label, import) in [
        ("Rooted", "Rooted"),
        ("rooted", "rooted"),
        ("rootedItem", "rootedItem"),
        ("RootedAs", "RootedAs"),
        ("Rootlib", "Rootlib"),
    ] {
        assert_eq!(item(&found, label).import.as_deref(), Some(import));
    }
}

/// A type imported under an alias goes by the alias, which is then the name
/// another type of that simple name clashes with.
#[test]
fn an_aliased_type_goes_by_its_alias() {
    let types = (
        Language::Java,
        "package p;\npublic class Widget {}\npublic class Other {}",
    );
    let text = "import p.Widget as Shape\nimport x.Zed as Zebra\n\
                fun f() { val a: Sha; val b: Wid; val c: Zeb; val d: Oth }";
    let user = (Language::Kotlin, text);
    let entries = ["x/Zed", "y/Shape", "y/Widget"];
    let shape = complete(&[types, user], &entries, ": Sha");
    assert_eq!(labels(&shape), ["Shape", "Shape"]);
    assert_eq!(shape.items[0].detail.as_deref(), Some("p.Widget"));
    assert_eq!(
        (&shape.items[0].import, &shape.items[0].insert),
        (&None, &None)
    );
    assert_eq!(shape.items[1].insert.as_deref(), Some("y.Shape"));
    let widget = complete(&[types, user], &entries, ": Wid");
    assert_eq!(labels(&widget), ["Widget"]);
    assert_eq!(widget.items[0].import.as_deref(), Some("y.Widget"));
    let zebra = complete(&[types, user], &entries, ": Zeb");
    assert_eq!(labels(&zebra), ["Zebra"]);
    assert_eq!(zebra.items[0].detail.as_deref(), Some("x.Zed"));
    assert_eq!(
        (&zebra.items[0].import, &zebra.items[0].insert),
        (&None, &None)
    );
}

/// REQ-1349: the qualified name a clash inserts keeps a segment that is no
/// Kotlin identifier in backticks.
#[test]
fn a_clashing_type_inserts_a_name_kotlin_reads() {
    let types = (Language::Kotlin, "package p.`in`\nclass Box");
    let other = (Language::Kotlin, "package q\nclass Box");
    let user = (Language::Kotlin, "import q.Box\nfun f() { val a: Bo }");
    let found = complete(&[types, other, user], &["x/in/Box"], ": Bo");
    let inserted: Vec<_> = found.items.iter().map(|i| i.insert.as_deref()).collect();
    assert_eq!(inserted, [None, Some("p.`in`.Box"), Some("x.`in`.Box")]);
}

/// REQ-9322: a qualified parameter type offers the member types alone.
#[test]
fn a_qualified_parameter_type_offers_the_member_types_alone() {
    let java = "class Outer { static class Inner {} static int count; }\n\
                class A { void g(Outer. p) {} }";
    let found = complete(&[(Language::Java, java)], &[], "(Outer.");
    assert_eq!(labels(&found), ["Inner"]);
    let kotlin = "class Outer { class Inner }\nfun g(p: Outer.) {}";
    let found = complete(&[(Language::Kotlin, kotlin)], &[], ": Outer.");
    assert_eq!(labels(&found), ["Inner"]);
}

/// After a package only what the package has is offered: its types and its
/// subpackages, with no import, since the qualifier already names them.
#[test]
fn a_package_qualifier_offers_what_the_package_has() {
    let types = (
        Language::Java,
        "package p.q;\npublic class Widget {}\nclass Hidden {}",
    );
    let other = (Language::Java, "package r;\npublic class Window {}");
    for (language, text, needle) in [
        (Language::Java, "class A { void f() { p.q.x(); } }", "p.q."),
        (Language::Java, "class A { p.q.W x; }", "p.q."),
        (
            Language::Java,
            "class A { Object x = new p.q.W(); }",
            "p.q.",
        ),
        (Language::Kotlin, "fun f() { p.q.x() }", "p.q."),
        (Language::Kotlin, "val x: p.q.W? = null", "p.q."),
    ] {
        let entries = ["p/q/Wide", "p/q/r/Wire", "s/Wild"];
        let found = complete(&[types, other, (language, text)], &entries, needle);
        assert_eq!(labels(&found), ["Wide", "Widget", "r"], "{text}");
        assert!(
            found
                .items
                .iter()
                .all(|i| i.import.is_none() && i.insert.is_none()),
            "{text}"
        );
    }
}

/// A package qualifier reaches the Kotlin declarations of the package too,
/// and only its typealiases where a type goes.
#[test]
fn a_package_qualifier_offers_its_kotlin_declarations() {
    let library = (
        Language::Kotlin,
        "package p\ntypealias Alias = Int\nfun act(n: Int) {}\nfun Int.extend() {}",
    );
    let other = (Language::Kotlin, "package q\nfun apart() {}");
    let value = (Language::Kotlin, "fun f() { p.x() }");
    let found = complete(&[library, other, value], &[], "p.");
    assert_eq!(labels(&found), ["Alias", "act"]);
    let act = item(&found, "act");
    assert_eq!((&act.import, &act.insert), (&None, &None));
    assert_eq!(act.snippet.as_deref(), Some("act(${1:n})$0"));
    let ty = (Language::Kotlin, "val x: p.A? = null");
    let found = complete(&[library, other, ty], &[], "p.");
    assert_eq!(labels(&found), ["Alias"]);
}

/// REQ-8775: where a type goes, an alias of the package ranks by the same
/// points as a class, so the file's own class is ahead of it.
#[test]
fn an_alias_ranks_with_the_classes_of_a_type_position() {
    let alias = (Language::Kotlin, "package p\ntypealias Shaft = Int");
    let user = (Language::Kotlin, "package p\nclass Shape\nval x: Sha = 1");
    let found = complete(&[alias, user], &[], ": Sha");
    assert_eq!(labels(&found), ["Shape", "Shaft"]);
}

/// REQ-1349: a type of the unnamed package has no other name to insert where
/// an import holds its own.
#[test]
fn a_shadowed_type_of_the_unnamed_package_is_not_offered() {
    for (language, own, other, text, needle) in [
        (
            Language::Java,
            "class Box {}",
            "package q;\npublic class Box {}",
            "import q.Box;\nclass A { Box x = new Bo(); }",
            "new Bo",
        ),
        (
            Language::Kotlin,
            "class Box",
            "package q\nclass Box",
            "import q.Box\nval x: Bo = 1",
            ": Bo",
        ),
    ] {
        let files = [(language, own), (language, other), (language, text)];
        let found = complete(&files, &[], needle);
        let details: Vec<_> = found.items.iter().map(|i| i.detail.as_deref()).collect();
        assert_eq!(details, [Some("q.Box")], "{text}");
    }
}

/// REQ-1353: nor does a Java import name a library type of the unnamed
/// package, or a member type of one (JLS 7.5.1).
#[test]
fn a_java_import_offers_no_library_type_of_the_unnamed_package() {
    let entries = [
        ("Root", None),
        ("Root$Inner", Some(("Root", "Inner"))),
        ("root/Named", None),
    ];
    let imported = |language, text: &str, needle: &str| {
        let found = complete_with_members(&[(language, text)], &entries, needle);
        found.items.into_iter().map(|i| i.label).collect::<Vec<_>>()
    };
    assert_eq!(imported(Language::Java, "import ", "import "), ["root"]);
    assert_eq!(
        imported(Language::Java, "import Root.", "Root."),
        Vec::<SmolStr>::new()
    );
    assert_eq!(
        imported(Language::Kotlin, "import ", "import "),
        ["Root", "root"]
    );
    assert_eq!(
        imported(Language::Kotlin, "import Root.", "Root."),
        ["Inner"]
    );
}
