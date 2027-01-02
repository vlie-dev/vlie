// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What an edit makes the declaration queries of a file run again.

use std::collections::BTreeMap;
use std::sync::Arc;

use vlie_core::{JavaVersion, Language, MemoBudget, TargetVersions};
use vlie_item_tree::queries::{
    file_header, file_package, import_spans, item_tree, set_memo_capacity, unversioned_item_tree,
};
use vlie_item_tree::{ClassItem, Item, MemberItem, TypeRef};
use vlie_salsa::{Db, LanguageVersions, SourceFile, TestDb};

use super::Log;

/// Stands for every query that resolves against a file's declarations.
#[salsa::tracked(returns(copy))]
fn reads_tree(db: &dyn Db, file: SourceFile) -> usize {
    item_tree(db, file).items.len()
}

#[salsa::tracked(returns(copy))]
fn reads_header(db: &dyn Db, file: SourceFile) -> usize {
    file_header(db, file).imports.len()
}

#[salsa::tracked(returns(clone))]
fn reads_package(db: &dyn Db, file: SourceFile) -> String {
    let package = file_package(db, file).as_ref();
    package.map_or_else(String::new, |package| format!("{package:?}"))
}

/// Which of the readers of the tree, the header and the package ran.
fn reruns(db: &TestDb, file: SourceFile, log: &Log) -> [bool; 3] {
    log.names();
    reads_tree(db.db(), file);
    reads_header(db.db(), file);
    reads_package(db.db(), file);
    let ran = log.names();
    ["reads_tree", "reads_header", "reads_package"].map(|name| ran.iter().any(|ran| ran == name))
}

/// Make each edit in turn and compare which readers run again.
fn check_edits(language: Language, before: &str, edits: &[(&str, &str, [bool; 3])]) {
    for (case, after, expected) in edits {
        let log = Log::default();
        let mut db = log.database();
        let (file, _) = db.add_file_at("p/Sample", before, language);
        db.seal_workspace();
        assert_eq!(reruns(&db, file, &log), [true; 3], "{case}: cold");
        assert_eq!(reruns(&db, file, &log), [false; 3], "{case}: warm");
        db.set_file_text(file, after);
        assert_eq!(reruns(&db, file, &log), *expected, "{case}");
    }
}

const NOTHING: [bool; 3] = [false, false, false];
const TREE: [bool; 3] = [true, false, false];
const HEADER: [bool; 3] = [true, true, false];
const ALL: [bool; 3] = [true, true, true];

#[test]
fn a_java_edit_reruns_only_what_reads_the_changed_part() {
    check_edits(
        Language::Java,
        "package p; import a.B; class C { int a = 1; int f(int x) { return 1; } }",
        &[
            (
                "a method's body",
                "package p; import a.B; class C { int a = 1; int f(int x) { class L {} return 2; } }",
                NOTHING,
            ),
            (
                "the space around an import",
                "package p;\n\n  import   a.B;\n class C { int a = 1; int f(int x) { return 1; } }",
                NOTHING,
            ),
            (
                "a method's parameter type",
                "package p; import a.B; class C { int a = 1; int f(long x) { return 1; } }",
                TREE,
            ),
            (
                "an import",
                "package p; import a.D; class C { int a = 1; int f(int x) { return 1; } }",
                HEADER,
            ),
            (
                "the package",
                "package q; import a.B; class C { int a = 1; int f(int x) { return 1; } }",
                ALL,
            ),
            (
                "no package",
                "import a.B; class C { int a = 1; int f(int x) { return 1; } }",
                ALL,
            ),
        ],
    );
}

/// A script's statements run in order with its declarations between them, and
/// none of them is a declaration's signature.
#[test]
fn a_script_edit_reruns_only_what_reads_the_changed_part() {
    let before = "import a.b\nprintln(1)\nval total = 1 + 1\nif (total > 1) { val hidden = 1 }\n\
        fun twice(x: Int): Int { return x * 2 }\nclass C { fun m() { one() } }\ntwice(2)\n";
    let edit = |from: &str, to: &str| {
        assert!(before.contains(from), "{from}");
        before.replacen(from, to, 1)
    };
    let edits = [
        (
            "a statement",
            edit("println(1)", "println(\"two\")"),
            NOTHING,
        ),
        ("a statement less", edit("twice(2)\n", ""), NOTHING),
        (
            "a statement more",
            edit("fun twice", "listOf(1).forEach { println(it) }\nfun twice"),
            NOTHING,
        ),
        (
            "a declaration in a statement",
            edit("val hidden = 1", "val hidden = 1; fun inner() {}"),
            NOTHING,
        ),
        ("an initializer", edit("1 + 1", "40 + 2"), NOTHING),
        ("a function's body", edit("x * 2", "x + x"), NOTHING),
        ("a member's body", edit("one()", "two(); three()"), NOTHING),
        ("a function's type", edit("(x: Int)", "(x: Long)"), TREE),
        (
            "a declaration between statements",
            edit("if (total", "val more = 1\nif (total"),
            TREE,
        ),
        (
            "a declaration that becomes a statement",
            edit("val total = ", "val total: Int; total = "),
            TREE,
        ),
        ("an import", edit("import a.b", "import a.c"), HEADER),
    ];
    let edits: Vec<_> = edits
        .iter()
        .map(|(case, after, expected)| (*case, after.as_str(), *expected))
        .collect();
    check_edits(Language::KotlinScript, before, &edits);
}

/// A property and a function with an expression body keep their signature
/// where a type is written, and the body is no part of it where none is.
#[test]
fn a_kotlin_body_edit_reruns_nothing_beside_a_signature_edit() {
    let before = "package p\nval a: Int get() = 1\nvar b = 1\n    set(value) { field = value }\n\
        fun f() = 1\nclass C(x: Int = 1) { init { f() } val y by lazy { 1 } }\n";
    let edit = |from: &str, to: &str| {
        assert!(before.contains(from), "{from}");
        before.replacen(from, to, 1)
    };
    let edits = [
        ("a getter's body", edit("get() = 1", "get() = 2"), NOTHING),
        (
            "a setter's body",
            edit("field = value", "field = value + 1"),
            NOTHING,
        ),
        ("an expression body", edit("f() = 1", "f() = \"\""), NOTHING),
        ("a default value", edit("x: Int = 1", "x: Int = 2"), NOTHING),
        (
            "an initializer block",
            edit("{ f() }", "{ f(); f() }"),
            NOTHING,
        ),
        ("a delegate", edit("lazy { 1 }", "lazy { 2 }"), NOTHING),
        ("a default less", edit("x: Int = 1", "x: Int"), TREE),
        (
            "a delegate that becomes a value",
            edit("by lazy { 1 }", "= 1"),
            TREE,
        ),
        ("a getter less", edit(" get() = 1", " = 1"), TREE),
    ];
    let edits: Vec<_> = edits
        .iter()
        .map(|(case, after, expected)| (*case, after.as_str(), *expected))
        .collect();
    check_edits(Language::Kotlin, before, &edits);
}

/// The header is the tree's own package and imports.
#[test]
fn a_header_holds_the_trees_package_and_imports() {
    for (text, language) in [
        (
            "package p.q; import a.B; import a.*; class C {}",
            Language::Java,
        ),
        ("package p.q\nimport a.B as D\nclass C", Language::Kotlin),
        ("class C", Language::Kotlin),
    ] {
        let mut db = TestDb::new();
        db.add_java("");
        let (file, id) = db.add_file_at("p/C", text, language);
        db.seal_workspace();
        let header = file_header(db.db(), file);
        let tree = item_tree(db.db(), file);
        assert_eq!(header.file, id, "{text}");
        assert_eq!(header.package, tree.package, "{text}");
        assert_eq!(header.imports, tree.imports, "{text}");
        assert_eq!(file_package(db.db(), file), &tree.package, "{text}");
    }
}

/// The spans of more files than the capacity are found again after a sweep,
/// and only those beyond it. Work is what the capacity changes, never a
/// result.
#[test]
fn import_spans_past_the_capacity_are_found_again() {
    let log = Log::default();
    let mut db = log.database();
    let files: Vec<SourceFile> = (0..4)
        .map(|index| {
            let text = format!("{}import a.B; class C {{}}", " ".repeat(index));
            db.add_java(&text).0
        })
        .collect();
    db.seal_workspace();
    let ends = |db: &TestDb| -> Vec<u32> {
        let spans = files.iter().map(|&file| import_spans(db.db(), file));
        spans.map(|spans| spans[0].span.end().into()).collect()
    };
    assert_eq!(ends(&db), [11, 12, 13, 14]);
    assert_eq!(log.take("import_spans"), 4);

    let small = |threads, scale| MemoBudget::Pool { threads, scale };
    for (case, budget, rerun) in [
        ("four files are within the default", None, 0),
        ("a small pool keeps the default", Some(small(1, 1)), 0),
        ("a flush keeps one file", Some(MemoBudget::Flush), 3),
        // A pool whose size gives the default changes nothing, so the
        // flushed capacity stays until it is restored.
        ("a small pool restores nothing", Some(small(1, 1)), 3),
        (
            "the default is restored",
            Some(MemoBudget::Restore {
                threads: 1,
                scale: 1,
            }),
            0,
        ),
    ] {
        if let Some(budget) = budget {
            set_memo_capacity(db.db_mut(), budget);
        }
        // What the earlier capacity dropped is found again before the sweep.
        ends(&db);
        db.db_mut().gc_sweep();
        log.names();
        assert_eq!(ends(&db), [11, 12, 13, 14], "{case}");
        assert_eq!(log.take("import_spans"), rerun, "{case}");
    }
}

/// An evicted file's spans follow an edit made while they were gone.
#[test]
fn evicted_import_spans_follow_an_edit() {
    let log = Log::default();
    let mut db = log.database();
    let (edited, _) = db.add_kotlin("import a.b\nfun f() {}");
    let (kept, _) = db.add_kotlin("import a.b\nfun f() {}");
    db.seal_workspace();
    set_memo_capacity(db.db_mut(), MemoBudget::Flush);
    let before = import_spans(db.db(), edited);
    import_spans(db.db(), kept);
    db.set_file_text(edited, "import a.b\nfun f() { g() }");
    db.db_mut().gc_sweep();
    log.names();
    assert_eq!(
        import_spans(db.db(), edited),
        before,
        "a body edit moves no import"
    );
    assert_eq!(log.take("import_spans"), 1);
    db.set_file_text(edited, "\nimport a.b\nfun f() { g() }");
    let moved = import_spans(db.db(), edited);
    assert_eq!(moved.len(), 1);
    assert_eq!(u32::from(moved[0].span.end()), 11);
    assert_eq!(u32::from(before[0].span.end()), 10);
}

fn release(db: &mut TestDb, java: JavaVersion) {
    let versions = LanguageVersions::new(
        db.db(),
        BTreeMap::new(),
        TargetVersions {
            java,
            java_compiler: JavaVersion::V25,
            ..TargetVersions::default()
        },
    );
    db.db_mut().set_language_versions(versions);
}

fn class<'a>(classes: &'a [Item], name: &str) -> &'a ClassItem {
    let mut pending: Vec<&ClassItem> = classes
        .iter()
        .filter_map(|item| match item {
            Item::Class(class) => Some(&**class),
            _ => None,
        })
        .collect();
    while let Some(class) = pending.pop() {
        if class.name.as_ref().is_some_and(|own| own.as_str() == name) {
            return class;
        }
        pending.extend(class.members.iter().filter_map(|member| match member {
            MemberItem::Nested(class) => Some(&**class),
            _ => None,
        }));
    }
    panic!("no class {name}");
}

fn permits(db: &TestDb, file: SourceFile, name: &str) -> Vec<String> {
    let permits = class(&item_tree(db.db(), file).items, name).permits.iter();
    permits
        .map(|ty| match ty {
            TypeRef::Named { name, .. } => name.to_string(),
            other => panic!("{other:?}"),
        })
        .collect()
}

/// JLS 8.1.6 (release 17) reads a `permits` clause. Below it the clause isn't
/// one, at any depth, and the release never changes the tree the store
/// shares.
#[test]
fn a_nested_permits_clause_is_read_from_release_17_on() {
    let text = "class Out { class Mid { sealed class S permits A {} \
        final class A extends S {} final class B extends S {} } }";
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("Out.java", text, Language::Java);
    db.seal_workspace();
    release(&mut db, JavaVersion::V16);
    assert_eq!(permits(&db, file, "S"), ["A", "B"]);
    let shared = Arc::clone(unversioned_item_tree(db.db(), file));
    assert_eq!(class(&shared.items, "S").permits.len(), 1);
    assert!(!Arc::ptr_eq(&shared, item_tree(db.db(), file)));

    release(&mut db, JavaVersion::V17);
    assert_eq!(permits(&db, file, "S"), ["A"]);
    assert!(Arc::ptr_eq(
        unversioned_item_tree(db.db(), file),
        item_tree(db.db(), file)
    ));
    assert!(Arc::ptr_eq(&shared, item_tree(db.db(), file)));
}

/// Without a `permits` clause in reach, no release makes a copy of the tree.
#[test]
fn a_tree_without_a_clause_is_one_tree_at_every_release() {
    for (path, text, language) in [
        ("A.java", "class A { class B {} int x; }", Language::Java),
        ("module-info.java", "module m { }", Language::Java),
        ("A.kt", "sealed class A { class B : A() }", Language::Kotlin),
    ] {
        let mut db = TestDb::new();
        let (file, _) = db.add_file_at(path, text, language);
        db.seal_workspace();
        release(&mut db, JavaVersion::V16);
        assert!(
            Arc::ptr_eq(
                unversioned_item_tree(db.db(), file),
                item_tree(db.db(), file)
            ),
            "{text}"
        );
    }
}
