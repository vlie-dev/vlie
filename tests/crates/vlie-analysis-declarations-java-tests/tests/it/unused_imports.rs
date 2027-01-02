// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::support::{assert_kinds, run};
use vlie_analysis_declarations_java::unused_imports::UnusedImportCheck;
use vlie_diagnostics::DiagnosticKind as K;
use vlie_test_mocks::TestDb;

#[test]
fn unused_import_requires_a_resolved_single_binding_and_no_spelling_match() {
    for (source, unused) in [
        ("import p.Thing; class A {}", true),
        ("import p.Thing; class A { Thing value; }", false),
        ("import p.Thing; class A { int Thing; }", false),
        ("import p.Thing; class A { /* Thing */ }", false),
        ("import p.Thing; class A { /* ThingLike */ }", true),
        (
            "import p.Thing; class A { /** {@link Thing} */ void f() {} }",
            false,
        ),
        ("import p.Thing; class A { String s = \"Thing\"; }", true),
        ("import p.*; class A {}", false),
        ("import p.Unknown; class A {}", false),
    ] {
        let (mut db, file) = TestDb::single_java(source);
        db.add_java("package p; public class Thing {}");
        db.seal_workspace();
        let expected = if unused {
            &[K::UnusedImport][..]
        } else {
            &[][..]
        };
        let found = run(&db, file, UnusedImportCheck);
        assert_kinds(&found, expected, source);
        if unused {
            assert_eq!(found[0].args[0].as_str(), "p.Thing");
        }
    }
}

#[test]
fn static_named_import_uses_member_spelling_but_star_imports_are_exempt() {
    for (source, unused) in [
        ("import static p.Util.answer; class A {}", true),
        (
            "import static p.Util.answer; class A { int x = answer; }",
            false,
        ),
        ("import static p.Util.*; class A {}", false),
    ] {
        let (mut db, file) = TestDb::single_java(source);
        db.add_java("package p; public class Util { public static int answer; }");
        db.seal_workspace();
        let diagnostics = run(&db, file, UnusedImportCheck);
        let expected = if unused {
            &[K::UnusedImport][..]
        } else {
            &[][..]
        };
        assert_kinds(&diagnostics, expected, source);
    }
}

#[test]
fn package_annotation_uses_the_imported_simple_name() {
    let (mut db, file) = TestDb::single_java("@Mark package p; import q.Mark; import q.Thing;");
    db.add_java("package q; public @interface Mark {}");
    db.add_java("package q; public class Thing {}");
    db.seal_workspace();
    let found = run(&db, file, UnusedImportCheck);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].kind, K::UnusedImport);
    assert_eq!(found[0].args[0].as_str(), "q.Thing");
}

#[test]
fn each_unused_import_keeps_its_own_range_and_dotted_name() {
    let source = "package client;\nimport p.First;\nimport p.Second;\nimport p.Third;\nclass Use { First used; }";
    let (mut db, file) = TestDb::single_java(source);
    db.add_java("package p; public class First {}");
    db.add_java("package p; public class Second {}");
    db.add_java("package p; public class Third {}");
    db.seal_workspace();
    let found = run(&db, file, UnusedImportCheck);
    assert_kinds(&found, &[K::UnusedImport; 2], source);
    for (diagnostic, import) in found.iter().zip(["p.Second", "p.Third"]) {
        assert_eq!(diagnostic.args[0], import);
        assert_eq!(
            crate::support::diagnostic_text(source, diagnostic).trim(),
            format!("import {import};")
        );
    }
}

#[test]
fn edits_to_use_sites_and_import_bindings_revalidate_unused_imports() {
    let source = "import p.Target; class Use {}";
    let (mut db, file) = TestDb::single_java(source);
    let (dependency, _) = db.add_java("package p; public class Target {}");
    db.seal_workspace();
    let unused = run(&db, file, UnusedImportCheck);
    assert_kinds(&unused, &[K::UnusedImport], source);
    db.set_file_text(file, "import p.Target; class Use { Target field; }");
    assert!(run(&db, file, UnusedImportCheck).is_empty());
    db.set_file_text(file, source);
    assert_eq!(run(&db, file, UnusedImportCheck), unused);
    db.set_file_text(dependency, "package p; public class Renamed {}");
    assert!(run(&db, file, UnusedImportCheck).is_empty());
    db.set_file_text(dependency, "package p; public class Target {}");
    assert_eq!(run(&db, file, UnusedImportCheck), unused);
}

#[test]
fn package_and_other_import_spellings_do_not_count_but_comments_use_java_words() {
    for (source, unused) in [
        ("package Target; import p.Target; class Use {}", true),
        ("import p.Target; import q.Target.Other; class Use {}", true),
        ("import p.Target; class Use { /* Target$Suffix */ }", true),
        ("import p.Target; class Use { /* Target_suffix */ }", true),
        ("import p.Target; class Use { /* (Target), */ }", false),
        ("import p./* Target */ Target; class Use {}", false),
    ] {
        let (mut db, file) = TestDb::single_java(source);
        db.add_java("package p; public class Target {}");
        db.seal_workspace();
        let found = run(&db, file, UnusedImportCheck);
        assert_kinds(
            &found,
            if unused { &[K::UnusedImport] } else { &[] },
            source,
        );
    }
}

#[test]
fn unused_import_respects_explicit_diagnostic_disable_and_reenable() {
    let source = "import p.Target; class Use {}";
    let (mut db, file) = TestDb::single_java(source);
    db.add_java("package p; public class Target {}");
    db.seal_workspace();
    let original = run(&db, file, UnusedImportCheck);
    assert_kinds(&original, &[K::UnusedImport], source);
    let config = vlie_salsa::DiagnosticsConfig::new(
        db.db(),
        [K::UnusedImport.code().to_string()].into_iter().collect(),
        Default::default(),
        Default::default(),
        Default::default(),
        true,
        None,
        None,
    );
    db.db_mut().set_diagnostics_config(config);
    assert!(run(&db, file, UnusedImportCheck).is_empty());
    let config = vlie_salsa::DiagnosticsConfig::new(
        db.db(),
        Default::default(),
        Default::default(),
        Default::default(),
        Default::default(),
        true,
        None,
        None,
    );
    db.db_mut().set_diagnostics_config(config);
    assert_eq!(run(&db, file, UnusedImportCheck), original);
}

#[test]
fn unused_static_import_tracks_overload_sets_and_inherited_members() {
    let source = "import static p.Util.call; import static p.Util.field; import static p.Util.instance; class Use {}";
    let (mut db, file) = TestDb::single_java(source);
    let (base, _) = db
        .add_java("package p; public class Base { public static int field; public int instance; }");
    db.add_java("package p; public class Util extends Base { public static void call() {} public static void call(int n) {} }");
    db.seal_workspace();
    let found = run(&db, file, UnusedImportCheck);
    assert_kinds(&found, &[K::UnusedImport; 2], source);
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["p.Util.call", "p.Util.field"]
    );
    db.set_file_text(
        base,
        "package p; public class Base { public int field; public int instance; }",
    );
    assert_kinds(
        &run(&db, file, UnusedImportCheck),
        &[K::UnusedImport],
        source,
    );
}

#[test]
fn unused_single_import_revalidates_when_a_class_archive_is_replaced() {
    use vlie_test_mocks::{ClassFileSpec, class_file_bytes, install_class_archive};
    let source = "import p.Target; class Use {}";
    let (mut db, file) = TestDb::single_java(source);
    db.seal_workspace();
    let target = class_file_bytes(&ClassFileSpec {
        internal_name: "p/Target",
        ..Default::default()
    });
    let other = class_file_bytes(&ClassFileSpec {
        internal_name: "p/Other",
        ..Default::default()
    });
    install_class_archive(&mut db, "unused.jar", &[("p/Target.class", &target)]);
    let found = run(&db, file, UnusedImportCheck);
    assert_kinds(&found, &[K::UnusedImport], source);
    install_class_archive(&mut db, "unused.jar", &[("p/Other.class", &other)]);
    assert!(run(&db, file, UnusedImportCheck).is_empty());
    install_class_archive(&mut db, "unused.jar", &[("p/Target.class", &target)]);
    assert_eq!(run(&db, file, UnusedImportCheck), found);
}

#[test]
fn same_package_java_lang_line_comments_and_module_imports_follow_spelling_rules() {
    for (source, expected) in [
        ("class NoImports {}", &[][..]),
        (
            "import java.lang.String; class A {}",
            &[K::UnusedImport][..],
        ),
        ("import java.lang.String; class A { String s; }", &[][..]),
        (
            "package p; import p.Peer; class A {}",
            &[K::UnusedImport][..],
        ),
        ("package p; import p.Peer; class A { Peer x; }", &[][..]),
        ("package p; import p.Peer; // Peer\nclass A {}", &[][..]),
        (
            "import module java.base; import p.base; class A {}",
            &[K::UnusedImport][..],
        ),
    ] {
        let (mut db, file) = TestDb::single_java(source);
        db.add_java("package java.lang; public final class String {}");
        db.add_java("package p; public class Peer {}");
        db.add_java("package p; public class base {}");
        db.seal_workspace();
        assert_kinds(&run(&db, file, UnusedImportCheck), expected, source);
    }
}
