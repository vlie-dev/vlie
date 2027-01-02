// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which usage lists a change leaves fresh, between two sessions and within
//! one database (REQ-8305), and that every list equals the one a cold start
//! resolves.

use std::collections::BTreeMap;
use std::sync::Arc;

use parking_lot::Mutex;
use salsa::Setter;
use smol_str::SmolStr;
use vlie_core::{ContentHash, FileId};
use vlie_ide_symbol_queries::usages::{UsageIndex, file_usages};
use vlie_item_tree::persist::PerFileIndex;
use vlie_salsa::{
    AvailabilityLevel, Db, JarEntry, Language, ModuleAssignments, SourceFile, VlieDatabase,
    Workspace,
};

use vlie_ide_tests::library_jar::library_jar;
use vlie_test_mocks::database_with_logs;

/// A workspace's files, as paths and texts.
type Texts<'a> = &'a [(&'a str, &'a str)];

/// What a workspace is compiled with.
#[derive(Clone, Default)]
struct Project<'a> {
    jar: Option<JarEntry>,
    /// The module of each path.
    modules: &'a [(&'a str, &'a str)],
    /// The modules each module depends on.
    dependencies: &'a [(&'a str, &'a [&'a str])],
}

impl Project<'_> {
    fn module_of_files(
        &self,
        db: &VlieDatabase,
        files: &[SourceFile],
    ) -> BTreeMap<FileId, SmolStr> {
        files
            .iter()
            .filter_map(|file| {
                let (_, module) = self.modules.iter().find(|(p, _)| *p == file.path(db))?;
                Some((file.file_id(db), SmolStr::new(module)))
            })
            .collect()
    }
}

fn open_in(db: &mut VlieDatabase, texts: Texts<'_>, project: &Project<'_>) -> Vec<SourceFile> {
    if let Some(jar) = &project.jar {
        let classpath = vlie_salsa::ClasspathInput::new(db, vec![jar.clone()].into());
        db.set_classpath(classpath);
    }
    db.set_availability(AvailabilityLevel::FullSemantic);
    let mut files = Vec::new();
    for (id, (path, text)) in (0u32..).zip(texts) {
        let id = FileId::new(id);
        let language = if path.ends_with(".kt") {
            Language::Kotlin
        } else {
            Language::Java
        };
        let hash = ContentHash::of(text);
        let file = SourceFile::new(
            db,
            id,
            vlie_salsa::SourceText::from(*text),
            hash,
            language,
            (*path).into(),
        );
        db.insert_file(id, file);
        files.push(file);
    }
    let ids: Arc<[FileId]> = files.iter().map(|f| f.file_id(db)).collect();
    let workspace = Workspace::new(db, ids);
    db.set_workspace(workspace);
    if !project.modules.is_empty() {
        let dependencies = project
            .dependencies
            .iter()
            .map(|(module, on)| (SmolStr::new(module), on.iter().map(SmolStr::new).collect()))
            .collect();
        let by_file = project.module_of_files(db, &files);
        let modules = ModuleAssignments::new(db, by_file, dependencies);
        db.set_module_assignments(modules);
    }
    files
}

fn open(texts: Texts<'_>, project: &Project<'_>) -> (VlieDatabase, Vec<SourceFile>) {
    let mut db = VlieDatabase::new();
    let files = open_in(&mut db, texts, project);
    (db, files)
}

/// The files of `after` whose usages a restart resolves again when a
/// session over `before` stored every index. Each file's usages after the
/// restart must be the ones a cold start gives.
fn resolved_again(before: Texts<'_>, after: Texts<'_>) -> Vec<String> {
    let project = Project::default();
    resolved_again_in((before, &project), (after, &project))
}

/// [`resolved_again`] with what each session is compiled with.
fn resolved_again_in(
    before: (Texts<'_>, &Project<'_>),
    after: (Texts<'_>, &Project<'_>),
) -> Vec<String> {
    let dir = tempfile::tempdir().expect("a directory");
    let store = vlie_item_tree::persist::CheckoutStore::new(
        vlie_store::Store::shared(dir.path()).expect("a store"),
        dir.path(),
    );
    let indexes = vlie_ide_workspace_indexes::workspace_indexes();
    let (db, files) = open(before.0, before.1);
    vlie_item_tree::persist::persist(&db, &store, &files, &indexes).expect("store the indexes");

    let (mut warm, files) = open(after.0, after.1);
    vlie_item_tree::persist::load(&mut warm, &store, &files, &indexes);
    let own = store.checkout().id();
    let stale = files
        .iter()
        .filter(|&&file| !UsageIndex::is_current(&warm, file, &own))
        .map(|file| file.path(&warm).to_string())
        .collect();
    assert_answers_as_cold(&warm, &files, after.0, after.1);
    stale
}

/// Every file's usages in `db` are the ones a new database over `texts`
/// gives.
fn assert_answers_as_cold(
    db: &VlieDatabase,
    files: &[SourceFile],
    texts: Texts<'_>,
    project: &Project<'_>,
) {
    let (cold, cold_files) = open(texts, project);
    assert_eq!(files.len(), cold_files.len());
    for (&file, &cold_file) in files.iter().zip(&cold_files) {
        assert_eq!(
            file_usages(db, file),
            file_usages(&cold, cold_file),
            "{}",
            file.path(db)
        );
    }
}

/// The keys of the symbols the file at `path` uses.
fn used(texts: Texts<'_>, project: &Project<'_>, path: &str) -> Vec<String> {
    let (db, files) = open(texts, project);
    let file = files
        .iter()
        .find(|f| f.path(&db) == path)
        .expect("the file is open");
    let usages = file_usages(&db, *file);
    usages.usages.iter().map(|u| u.key.to_string()).collect()
}

/// `texts` with the text at `path` replaced, or the file deleted.
fn edited<'a>(
    texts: &[(&'a str, &'a str)],
    path: &str,
    text: Option<&'a str>,
) -> Vec<(&'a str, &'a str)> {
    assert!(texts.iter().any(|(p, _)| *p == path), "no file {path}");
    texts
        .iter()
        .filter_map(|&(p, old)| match (p == path, text) {
            (true, Some(new)) => Some((p, new)),
            (true, None) => None,
            (false, _) => Some((p, old)),
        })
        .collect()
}

fn after_edit(texts: Texts<'_>, path: &str, text: &str) -> Vec<String> {
    resolved_again(texts, &edited(texts, path, Some(text)))
}

fn after_delete(texts: Texts<'_>, path: &str) -> Vec<String> {
    resolved_again(texts, &edited(texts, path, None))
}

const HIERARCHY: Texts<'static> = &[
    (
        "p/Base.java",
        "package p; public class Base { public int size() { return 1; } }",
    ),
    ("p/Mid.java", "package p; public class Mid extends Base {}"),
    (
        "p/Leaf.java",
        "package p; public class Leaf extends Mid { int f() { return size(); } }",
    ),
    (
        "q/Other.java",
        "package q; public class Other { int n; int g() { return n; } }",
    ),
    (
        "q/Uses.java",
        "package q; class Uses { int h(Other o) { return o.g(); } }",
    ),
];

#[test]
fn a_body_edit_leaves_every_other_file_fresh() {
    let text = "package p; public class Base { public int size() { return 2 + 3; } }";
    assert_eq!(after_edit(HIERARCHY, "p/Base.java", text), ["p/Base.java"]);
}

/// A supertype's member change reaches a subtype two levels down, whose file
/// never names the supertype, and no file outside the closure.
#[test]
fn a_supertype_member_edit_reaches_a_two_level_subtype() {
    let text = "package p; public class Base { public int size(int n) { return n; } }";
    assert_eq!(
        after_edit(HIERARCHY, "p/Base.java", text),
        ["p/Base.java", "p/Mid.java", "p/Leaf.java"]
    );
    let text = "package q; public class Other { int n; long g() { return n; } }";
    assert_eq!(
        after_edit(HIERARCHY, "q/Other.java", text),
        ["q/Other.java", "q/Uses.java"]
    );
}

/// A cyclic hierarchy, which no compiler accepts and an editor holds
/// mid-edit, ends the walk and is stale as a whole.
#[test]
fn a_member_edit_reaches_every_type_of_a_cycle() {
    let texts: Texts<'_> = &[
        (
            "p/A.java",
            "package p; class A extends C { int a() { return 1; } }",
        ),
        ("p/B.java", "package p; class B extends A {}"),
        (
            "p/C.java",
            "package p; class C extends B { int c() { return a(); } }",
        ),
        ("p/D.java", "package p; class D { int d() { return d(); } }"),
    ];
    let text = "package p; class A extends C { int a(int n) { return 1; } }";
    assert_eq!(
        after_edit(texts, "p/A.java", text),
        ["p/A.java", "p/B.java", "p/C.java"]
    );
}

#[test]
fn a_member_edit_reaches_anonymous_classes() {
    let texts: Texts<'_> = &[
        HIERARCHY[0],
        HIERARCHY[1],
        (
            "p/Anon.java",
            "package p; class Anon { Object o() { return new Mid() { int f() { return size(); } }; } }",
        ),
        (
            "p/Obj.kt",
            "package p\nfun make() = object : Mid() { fun f() = size() }",
        ),
        HIERARCHY[3],
    ];
    let text = "package p; public class Base { public int size(int n) { return n; } }";
    assert_eq!(
        after_edit(texts, "p/Base.java", text),
        ["p/Base.java", "p/Mid.java", "p/Anon.java", "p/Obj.kt"]
    );
}

/// Reparenting a type makes stale what reached it through its old supertype
/// and through its new one.
#[test]
fn reparenting_reaches_the_old_and_the_new_closure() {
    let texts: Texts<'_> = &[
        (
            "p/Old.java",
            "package p; public class Old { int m() { return 1; } }",
        ),
        (
            "p/New.java",
            "package p; public class New { int m() { return 1; } }",
        ),
        ("p/Mid.java", "package p; public class Mid extends Old {}"),
        (
            "p/Leaf.java",
            "package p; class Leaf extends Mid { int f() { return m(); } }",
        ),
        (
            "p/UsesNew.java",
            "package p; class UsesNew { int f(New n) { return n.m(); } }",
        ),
    ];
    let reparented = edited(
        texts,
        "p/Mid.java",
        Some("package p; public class Mid extends New {}"),
    );
    assert_eq!(
        resolved_again(texts, &reparented),
        ["p/Mid.java", "p/Leaf.java"]
    );
    // After it, the new supertype's members reach the subtypes and the old
    // one's don't.
    let changed =
        |name: &str| format!("package p; public class {name} {{ int m(int n) {{ return n; }} }}");
    assert_eq!(
        after_edit(&reparented, "p/New.java", &changed("New")),
        ["p/New.java", "p/Mid.java", "p/Leaf.java", "p/UsesNew.java"]
    );
    assert_eq!(
        after_edit(&reparented, "p/Old.java", &changed("Old")),
        ["p/Old.java"]
    );
}

/// Deleting a type, and declaring one a file already spells, reach the files
/// that name it at any depth.
#[test]
fn deleting_and_declaring_a_type_reach_its_closure() {
    assert_eq!(
        after_delete(HIERARCHY, "p/Mid.java"),
        ["p/Leaf.java"],
        "the deleted type's subtype"
    );
    assert_eq!(
        after_delete(HIERARCHY, "p/Base.java"),
        ["p/Mid.java", "p/Leaf.java"]
    );
    let without = edited(HIERARCHY, "p/Base.java", None);
    assert_eq!(
        resolved_again(&without, HIERARCHY),
        ["p/Base.java", "p/Mid.java", "p/Leaf.java"]
    );
}

/// `a.b().c()` never spells the class that declares `c`.
#[test]
fn a_chained_call_depends_on_a_type_its_file_never_names() {
    let texts: Texts<'_> = &[
        (
            "p/A.java",
            "package p; public class A { public B b() { return null; } }",
        ),
        (
            "p/B.java",
            "package p; public class B { public int c() { return 1; } }",
        ),
        (
            "q/Use.java",
            "package q; class Use { int f(p.A a) { return a.b().c(); } }",
        ),
        (
            "q/Other.java",
            "package q; class Other { int f() { return f(); } }",
        ),
    ];
    let text = "package p; public class B { public int c(int n) { return n; } }";
    assert_eq!(
        after_edit(texts, "p/B.java", text),
        ["p/A.java", "p/B.java", "q/Use.java"]
    );
}

/// A static import of a workspace type's member keeps the whole-workspace
/// stamp, so any declaration change makes its file stale.
#[test]
fn a_static_import_keeps_the_workspace_stamp() {
    let texts: Texts<'_> = &[
        (
            "p/Lib.java",
            "package p; public class Lib { public static int twice(int v) { return v; } }",
        ),
        (
            "q/Named.java",
            "package q; import static p.Lib.twice; class Named { int f() { return twice(1); } }",
        ),
        (
            "q/Star.java",
            "package q; import static p.Lib.*; class Star { int f() { return twice(1); } }",
        ),
        (
            "q/Plain.java",
            "package q; class Plain { int f() { return p.Lib.twice(1); } }",
        ),
        ("r/Far.java", "package r; class Far { int a; }"),
    ];
    assert_eq!(
        after_edit(texts, "r/Far.java", "package r; class Far { long a; }"),
        ["q/Named.java", "q/Star.java", "r/Far.java"]
    );
}

/// Kotlin reaches a declaration by its name, by a type alias or an import
/// alias, from a string template, and with no name at all through an
/// operator, a delegate or a destructuring declaration.
#[test]
fn kotlin_constructs_depend_on_what_they_call() {
    let texts: Texts<'_> = &[
        ("p/Vec.kt", "package p\nclass Vec(val x: Int)"),
        (
            "p/plus.kt",
            "package p\noperator fun Vec.plus(o: Vec): Vec = o",
        ),
        ("p/named.kt", "package p\nfun Vec.length(): Int = 1"),
        ("p/origin.kt", "package p\nval origin: Int = 0"),
        ("p/alias.kt", "package p\ntypealias Point = Vec"),
        (
            "q/Sum.kt",
            "package q\nimport p.*\nfun sum(a: Vec, b: Vec) = a + b",
        ),
        (
            "q/Length.kt",
            "package q\nimport p.length as size\nfun len(a: p.Vec) = a.size()",
        ),
        (
            "q/Text.kt",
            "package q\nimport p.origin\nfun text() = \"$origin\"",
        ),
        (
            "q/Alias.kt",
            "package q\nimport p.Point\nfun x(a: Point) = a.x",
        ),
        (
            "q/Far.java",
            "package q; class Far { int f() { return f(); } }",
        ),
    ];
    let stale = after_edit(
        texts,
        "p/plus.kt",
        "package p\noperator fun Vec.plus(o: Vec): Int = 1",
    );
    assert!(stale.contains(&"q/Sum.kt".to_owned()), "{stale:?}");
    assert!(!stale.contains(&"q/Far.java".to_owned()), "{stale:?}");
    assert_eq!(
        after_edit(texts, "p/named.kt", "package p\nfun Vec.length(): Long = 1"),
        ["p/named.kt", "q/Length.kt"]
    );
    assert_eq!(
        after_edit(texts, "p/origin.kt", "package p\nval origin: Long = 0"),
        ["p/origin.kt", "q/Text.kt"]
    );
    let stale = after_edit(texts, "p/Vec.kt", "package p\nclass Vec(val x: Long)");
    assert!(stale.contains(&"q/Alias.kt".to_owned()), "{stale:?}");
    assert!(!stale.contains(&"q/Text.kt".to_owned()), "{stale:?}");
}

/// A Kotlin function's inferred type rests on what its expression calls, so
/// a change there reaches the function's callers.
#[test]
fn an_inferred_kotlin_type_passes_a_change_on() {
    let texts: Texts<'_> = &[
        (
            "p/A.kt",
            "package p\nclass A { fun a() = 1 }\nclass B { fun a() = 1 }",
        ),
        ("p/make.kt", "package p\nfun make() = A()"),
        ("p/outer.kt", "package p\nfun outer() = make()"),
        ("p/use.kt", "package p\nfun use() { outer().a() }"),
    ];
    assert_eq!(
        after_edit(texts, "p/make.kt", "package p\nfun make() = B()"),
        ["p/make.kt", "p/outer.kt", "p/use.kt"]
    );
}

/// A class file can name a workspace type its caller never spells, so every
/// file depends on it: changing the type, declaring it and deleting it all
/// reach the caller. A type no class file names stays out.
#[test]
fn a_type_a_library_names_reaches_every_caller() {
    let dir = tempfile::tempdir().unwrap();
    let project = Project {
        jar: Some(library_jar(
            dir.path(),
            "lib/Maker",
            &[("make", "()Lq/Made;")],
        )),
        ..Project::default()
    };
    let texts: Texts<'_> = &[
        (
            "q/Made.java",
            "package q; public class Made { public int n() { return 1; } }",
        ),
        (
            "u/Use.java",
            "package u; class Use { int f(lib.Maker m) { return m.make().n(); } }",
        ),
        ("u/Far.java", "package u; class Far { int n; }"),
    ];
    let uses = used(texts, &project, "u/Use.java");
    for key in ["lib/Maker", "q/Made#n"] {
        assert!(uses.iter().any(|u| u.starts_with(key)), "{key}: {uses:?}");
    }
    let made = "package q; public class Made { public int n(int i) { return i; } }";
    let changed = edited(texts, "q/Made.java", Some(made));
    let without = edited(texts, "q/Made.java", None);
    let again = |before: Texts<'_>, after: Texts<'_>| {
        resolved_again_in((before, &project), (after, &project))
    };
    assert!(again(texts, &changed).contains(&"u/Use.java".to_owned()));
    assert!(again(texts, &without).contains(&"u/Use.java".to_owned()));
    assert!(again(&without, texts).contains(&"u/Use.java".to_owned()));
    let far = edited(
        texts,
        "u/Far.java",
        Some("package u; class Far { long n; }"),
    );
    assert_eq!(again(texts, &far), ["u/Far.java"]);
}

/// `m.pick(null)` spells neither parameter type of the overloads a class
/// file declares, and no expression has one, but which overload is the more
/// specific follows from their hierarchy.
#[test]
fn an_overload_over_types_only_a_library_names_follows_them() {
    let dir = tempfile::tempdir().unwrap();
    let project = Project {
        jar: Some(library_jar(
            dir.path(),
            "lib/Maker",
            &[("pick", "(Lq/A;)I"), ("pick", "(Lq/B;)I")],
        )),
        ..Project::default()
    };
    let call = (
        "u/Use.java",
        "package u; class Use { int f(lib.Maker m) { return m.pick(null); } }",
    );
    let a_below: Texts<'_> = &[
        ("q/A.java", "package q; public class A extends B {}"),
        ("q/B.java", "package q; public class B {}"),
        call,
    ];
    let b_below: Texts<'_> = &[
        ("q/A.java", "package q; public class A {}"),
        ("q/B.java", "package q; public class B extends A {}"),
        call,
    ];
    let picked = |texts| {
        let uses = used(texts, &project, "u/Use.java");
        assert!(uses.iter().any(|u| u.starts_with("lib/Maker@")), "{uses:?}");
        uses.into_iter().find(|u| u.contains("pick"))
    };
    let (a, b) = (picked(a_below), picked(b_below));
    assert!(a.is_some() && b.is_some() && a != b, "{a:?} and {b:?}");

    let undeclared: Texts<'_> = &[call];
    for (before, after) in [
        (a_below, b_below),
        (b_below, a_below),
        (undeclared, a_below),
        (a_below, undeclared),
    ] {
        let stale = resolved_again_in((before, &project), (after, &project));
        assert!(stale.contains(&"u/Use.java".to_owned()), "{stale:?}");
    }
}

/// An overload of a workspace type that a new declaration makes applicable,
/// or a new hierarchy makes more specific, is the one a caller then uses.
#[test]
fn an_overload_becoming_applicable_reaches_its_caller() {
    let texts: Texts<'_> = &[
        (
            "p/Over.java",
            "package p; public class Over { public void g(Top o) {} public void g(Face f) {} }",
        ),
        ("p/Top.java", "package p; public interface Top {}"),
        (
            "p/Face.java",
            "package p; public interface Face extends Top {}",
        ),
        (
            "p/Arg.java",
            "package p; public class Arg implements Top {}",
        ),
        (
            "u/Use.java",
            "package u; class Use { void f(p.Over o, p.Arg a) { o.g(a); } }",
        ),
    ];
    let implementing = "package p; public class Arg implements Face {}";
    let after = edited(texts, "p/Arg.java", Some(implementing));
    let project = Project::default();
    assert_ne!(
        used(texts, &project, "u/Use.java"),
        used(&after, &project, "u/Use.java")
    );
    assert_eq!(resolved_again(texts, &after), ["p/Arg.java", "u/Use.java"]);
}

const MODULAR: Texts<'static> = &[
    (
        "api/Api.java",
        "package api; public class Api { public int size() { return 1; } }",
    ),
    (
        "app/Use.java",
        "package app; class Use { int f(api.Api a) { return a.size(); } }",
    ),
    ("app/Far.java", "package app; class Far { int n; }"),
];
const EDGES: &[(&str, &[&str])] = &[("app", &["seen"]), ("seen", &[]), ("hidden", &[])];
const VISIBLE: Project<'static> = Project {
    jar: None,
    modules: &[
        ("api/Api.java", "seen"),
        ("app/Use.java", "app"),
        ("app/Far.java", "app"),
    ],
    dependencies: EDGES,
};
const HIDDEN: Project<'static> = Project {
    jar: None,
    modules: &[
        ("api/Api.java", "hidden"),
        ("app/Use.java", "app"),
        ("app/Far.java", "app"),
    ],
    dependencies: EDGES,
};

/// Moving an unchanged file to a module its user can't see changes what the
/// user resolves to, with no text and no module edge edited.
#[test]
fn moving_a_file_to_another_module_reaches_its_users() {
    let size = |project| {
        used(MODULAR, project, "app/Use.java")
            .iter()
            .any(|u| u.contains("size"))
    };
    assert!(size(&VISIBLE) && !size(&HIDDEN));
    for (before, after) in [(&VISIBLE, &HIDDEN), (&HIDDEN, &VISIBLE)] {
        assert_eq!(
            resolved_again_in((MODULAR, before), (MODULAR, after)),
            ["api/Api.java", "app/Use.java"]
        );
        // The same move in one database.
        let (mut db, files) = open(MODULAR, before);
        assert_answers_as_cold(&db, &files, MODULAR, before);
        let by_file = after.module_of_files(&db, &files);
        let modules = db.module_assignments().unwrap();
        modules.set_by_file(&mut db).to(by_file);
        assert_answers_as_cold(&db, &files, MODULAR, after);
    }
}

/// Edits in one database, each followed by the queries of every file, which
/// must answer as a new database does. A list is computed again only in the
/// files `reaches` names.
fn assert_live_edits(texts: Texts<'_>, edits: &[(&str, &str, &[&str])]) {
    let project = Project::default();
    let logs = Arc::new(Mutex::new(None));
    let mut db = database_with_logs(logs.clone());
    let files = open_in(&mut db, texts, &project);
    assert_answers_as_cold(&db, &files, texts, &project);
    let mut now = texts.to_vec();
    for &(path, text, reaches) in edits {
        now = edited(&now, path, Some(text));
        let file = *files
            .iter()
            .find(|f| f.path(&db) == path)
            .expect("the file is open");
        file.set_text(&mut db)
            .to(vlie_salsa::SourceText::from(text));
        file.set_content_hash(&mut db).to(ContentHash::of(text));
        *logs.lock() = Some(Vec::new());
        let before: Vec<_> = files.iter().map(|&f| file_usages(&db, f)).collect();
        let ran = logs.lock().take().unwrap_or_default();
        let ran = ran.iter().filter(|e| e.contains("file_usages(")).count();
        assert_eq!(ran, reaches.len(), "{path}: {text}");
        assert_answers_as_cold(&db, &files, &now, &project);
        for ((file, usages), (p, _)) in files.iter().zip(&before).zip(&now) {
            // A list no edit reached is the very value the last query gave.
            if !reaches.contains(p) {
                assert!(Arc::ptr_eq(usages, &file_usages(&db, *file)), "{p}");
            }
        }
    }
}

#[test]
fn an_edit_in_one_database_answers_as_a_cold_start() {
    let body = "package p; public class Base { public int size() { return 2 + 3; } }";
    let member = "package p; public class Base { public int size(int n) { return n; } }";
    assert_live_edits(
        HIERARCHY,
        &[
            ("p/Base.java", body, &["p/Base.java"]),
            (
                "p/Base.java",
                member,
                &["p/Base.java", "p/Mid.java", "p/Leaf.java"],
            ),
            (
                "p/Mid.java",
                "package p; public class Mid {}",
                &["p/Mid.java", "p/Leaf.java"],
            ),
        ],
    );
    let kotlin: Texts<'_> = &[
        (
            "p/Base.kt",
            "package p\nopen class Base { fun size(): Int { return 1 } }",
        ),
        ("p/Mid.kt", "package p\nopen class Mid : Base()"),
        (
            "p/Leaf.kt",
            "package p\nclass Leaf : Mid() { fun f() { size() } }",
        ),
        ("p/make.kt", "package p\nfun make() = Leaf()"),
        ("p/use.kt", "package p\nfun use() { make().f() }"),
        ("q/Far.kt", "package q\nclass Far { fun g() { g() } }"),
    ];
    let hierarchy = [
        "p/Base.kt",
        "p/Mid.kt",
        "p/Leaf.kt",
        "p/make.kt",
        "p/use.kt",
    ];
    assert_live_edits(
        kotlin,
        &[
            (
                "p/Base.kt",
                "package p\nopen class Base { fun size(): Int { return 2 + 3 } }",
                &["p/Base.kt"],
            ),
            (
                "p/Base.kt",
                "package p\nopen class Base { fun size(n: Int): Int { return n } }",
                &hierarchy,
            ),
            (
                "p/make.kt",
                "package p\nfun make() = Mid()",
                &["p/make.kt", "p/use.kt"],
            ),
        ],
    );
}

/// Java and Kotlin declarations that reach each other in every way the
/// tests above do not combine. After each single change, a restart must
/// answer as a cold start does, which [`resolved_again`] checks.
#[test]
fn every_change_answers_as_a_cold_start() {
    let texts: Texts<'_> = &[
        (
            "a/Shape.java",
            "package a; public interface Shape { double area(); default Shape twin() { return this; } }",
        ),
        (
            "a/Outer.java",
            "package a; public class Outer { public static class Inner { public int in() { return 1; } } \
             public enum Kind { ONE { int k() { return 2; } }; int k() { return 1; } } }",
        ),
        (
            "a/Sub.java",
            "package a; public class Sub extends Outer implements Shape { public double area() { return 1; } \
             int f() { return new Inner().in() + Kind.ONE.k(); } }",
        ),
        (
            "b/Calls.java",
            "package b; import a.*; class Calls { void f(Sub s, Shape t) { s.area(); t.twin().area(); g(s); } \
             void g(Shape s) {} void g(Object o) {} }",
        ),
        (
            "b/Circle.kt",
            "package b\nimport a.Shape\nclass Circle(val r: Double) : Shape { override fun area() = r }\n\
             fun Circle.grow(by: Double) = Circle(r)\nval unit = Circle(1.0)",
        ),
        (
            "b/Kt.kt",
            "package b\nfun run(c: Circle) { c.grow(2.0).area(); unit.twin().area(); val k = a.Outer.Kind.ONE }",
        ),
        (
            "b/Facade.java",
            "package b; class Facade { double f() { return CircleKt.getUnit().getR(); } }",
        ),
    ];
    let changes = [
        (
            "a/Shape.java",
            Some("package a; public interface Shape { long area(); }"),
        ),
        (
            "a/Outer.java",
            Some(
                "package a; public class Outer { public static class Inner {} public enum Kind { TWO } }",
            ),
        ),
        (
            "a/Sub.java",
            Some("package a; public class Sub { public int area() { return 1; } }"),
        ),
        (
            "b/Circle.kt",
            Some("package b\nclass Circle(val r: Int)\nval unit = Circle(1)"),
        ),
        ("a/Shape.java", None),
        ("a/Outer.java", None),
        ("a/Sub.java", None),
        ("b/Circle.kt", None),
    ];
    for (path, text) in changes {
        let changed = edited(texts, path, text);
        resolved_again(texts, &changed);
        resolved_again(&changed, texts);
    }
}

/// A typealias's target resolves in the alias's declaring scope, not the
/// using file's imports, so an edit to the true expanded class invalidates
/// persisted usages even when the using file shadows that simple name or
/// omits its import.
#[test]
fn type_alias_dependency_resolves_in_declaring_scope_not_using_scope() {
    let texts: Texts<'_> = &[
        ("RootTarget.kt", "class RootTarget { fun ping(): Int = 1 }"),
        ("a/Alias.kt", "package a\ntypealias Aliased = RootTarget"),
        (
            "b/RootTarget.kt",
            "package b\nclass RootTarget { fun ping(): Int = 2 }",
        ),
        (
            "b/Use.kt",
            "package b\nimport a.Aliased\nfun call(x: Aliased) = x.ping()",
        ),
        ("c/Far.kt", "package c\nclass Far { fun noop() = 0 }"),
    ];
    let stale = after_edit(
        texts,
        "RootTarget.kt",
        "class RootTarget { fun ping(): Long = 1L }",
    );
    assert!(stale.contains(&"b/Use.kt".to_owned()), "{stale:?}");
    assert!(!stale.contains(&"c/Far.kt".to_owned()), "{stale:?}");
}
