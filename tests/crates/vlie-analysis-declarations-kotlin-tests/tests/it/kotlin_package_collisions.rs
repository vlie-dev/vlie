// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The top-level declarations of one Kotlin package that share a name: which
//! of them collide, and what an edit makes the package's queries compute.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::sync::Arc;

use parking_lot::Mutex;
use rustc_hash::FxHashMap;
use vlie_analysis_declarations_kotlin::semantic::redeclaration::package::{
    PackageRedeclarations, TopLevelCollision, package_scope_of, package_top_level_redeclarations,
};
use vlie_analysis_declarations_kotlin::semantic::redeclaration::{
    KotlinClassifierRedeclarationCheck, KotlinRedeclarationCheck,
};
use vlie_core::{FileId, Language};
use vlie_diagnostics::DiagnosticKind;
use vlie_item_tree::{FileAstId, Item};
use vlie_salsa::{
    CallCancellation, Compilation, CompilationId, Db as _, FileCompilations, SourceFile,
    SourcePaths, TestDb, Workspace,
};

use crate::marked::reports_of;

fn redeclarations(db: &TestDb, file: SourceFile) -> Arc<PackageRedeclarations> {
    let scope = package_scope_of(db.db(), file).expect("a compiled .kt file has a package");
    package_top_level_redeclarations(db.db(), scope)
}

/// The colliding names of each of `files`, in the order the query has them.
fn names(
    found: &FxHashMap<FileId, Arc<[TopLevelCollision]>>,
    files: &[SourceFile],
    db: &TestDb,
) -> Vec<Vec<String>> {
    files
        .iter()
        .map(|file| {
            let collisions = found.get(&file.file_id(db.db())).map_or(&[][..], |c| c);
            collisions.iter().map(|c| c.name.to_string()).collect()
        })
        .collect()
}

/// A database of `.kt` files, which it holds in the order given.
fn files_of(mut db: TestDb, texts: &[&str]) -> (TestDb, Vec<SourceFile>) {
    let files = texts
        .iter()
        .enumerate()
        .map(|(i, text)| {
            let path = format!("F{i}.kt");
            db.add_file_at(&path, text, Language::Kotlin).0
        })
        .collect();
    db.seal_workspace();
    (db, files)
}

// The collision rule

/// A declaration of a generated package.
#[derive(Clone, Copy)]
struct Kind {
    file: usize,
    private: bool,
    expect: bool,
    actual: bool,
}

impl Kind {
    fn of(bits: usize) -> Self {
        Self {
            file: bits & 1,
            expect: bits & 2 != 0,
            actual: bits & 4 != 0,
            private: bits & 8 != 0,
        }
    }

    /// Whether `other` makes this declaration a redeclaration: it can be seen
    /// from here, and the two aren't an `expect` and the `actual` of it.
    fn collides_with(self, other: Self) -> bool {
        let seen = other.file == self.file || !other.private;
        let pair = self.expect && other.actual || self.actual && other.expect;
        seen && !pair
    }

    fn modifiers(self) -> String {
        [
            (self.private, "private "),
            (self.expect, "expect "),
            (self.actual, "actual "),
        ]
        .into_iter()
        .filter_map(|(has, word)| has.then_some(word))
        .collect()
    }
}

/// Every three of the first `kinds` kinds, repetitions included, each under a
/// name of its own: the text of each file, and the collisions of each as the
/// positions of its declarations.
fn every_triple(
    kinds: usize,
    declaration: impl Fn(Kind, usize) -> String,
) -> ([String; 2], [Vec<usize>; 2]) {
    let mut texts = ["package p\n".to_string(), "package p\n".to_string()];
    let mut declared = [0; 2];
    let mut expected = [Vec::new(), Vec::new()];
    let mut name = 0;
    for a in 0..kinds {
        for b in a..kinds {
            for c in b..kinds {
                let triple = [a, b, c].map(Kind::of);
                for (i, kind) in triple.into_iter().enumerate() {
                    writeln!(texts[kind.file], "{}", declaration(kind, name)).unwrap();
                    let collides = (0..3).any(|j| j != i && kind.collides_with(triple[j]));
                    if collides {
                        expected[kind.file].push(declared[kind.file]);
                    }
                    declared[kind.file] += 1;
                }
                name += 1;
            }
        }
    }
    (texts, expected)
}

/// The positions in `file` of the declarations `found` records for it.
fn positions(
    db: &TestDb,
    file: SourceFile,
    found: &FxHashMap<FileId, Arc<[TopLevelCollision]>>,
) -> Vec<usize> {
    let tree = vlie_item_tree::queries::item_tree(db.db(), file);
    let ids: FxHashMap<FileAstId, usize> = tree
        .items
        .iter()
        .enumerate()
        .filter_map(|(i, item)| match item {
            Item::Class(class) => Some((class.ast_id, i)),
            Item::Property(property) => Some((property.ast_id, i)),
            _ => None,
        })
        .collect();
    found[&file.file_id(db.db())]
        .iter()
        .map(|collision| ids[&collision.ast_id])
        .collect()
}

/// Every mix of `private`, `expect`, `actual` and file that three properties
/// of one name can have, the two modifiers on one of them among them.
#[test]
fn a_property_collides_with_each_one_it_sees_but_its_expect_or_actual() {
    let (texts, expected) = every_triple(16, |kind, name| {
        format!("{}val p{name}: Int", kind.modifiers())
    });
    let (db, files) = files_of(TestDb::new(), &[&texts[0], &texts[1]]);
    let found = redeclarations(&db, files[0]);
    assert!(found.classifiers.is_empty());
    for (file, expected) in files.iter().zip(expected) {
        assert_eq!(positions(&db, *file, &found.properties), expected);
    }
}

/// A `private` class of one file still takes the name from another file's,
/// so its visibility plays no part.
#[test]
fn a_classifier_collides_with_each_one_but_its_expect_or_actual() {
    for private in [false, true] {
        let (texts, expected) = every_triple(8, |kind, name| {
            format!("{}class C{name}", Kind { private, ..kind }.modifiers())
        });
        let (db, files) = files_of(TestDb::new(), &[&texts[0], &texts[1]]);
        let found = redeclarations(&db, files[0]);
        assert!(found.properties.is_empty());
        for (file, expected) in files.iter().zip(expected) {
            assert_eq!(positions(&db, *file, &found.classifiers), expected);
        }
    }
}

/// Every mix of a property and a classifier of one name. A `private` property
/// sees the classifier of another file, which doesn't see it, and a classifier
/// is seen whatever its visibility is.
#[test]
fn a_property_and_a_classifier_collide_where_each_sees_the_other() {
    let mut texts = ["package p\n".to_string(), "package p\n".to_string()];
    let mut declared = [0; 2];
    let mut expected = [Vec::new(), Vec::new()];
    for (name, (property, bits)) in (0..16)
        .flat_map(|property| (0..16).map(move |class| (property, class)))
        .enumerate()
    {
        let property = Kind::of(property);
        let class = Kind::of(bits);
        let seen = Kind {
            private: false,
            ..class
        };
        for (kind, word, rest, collides) in [
            (property, "val", ": Int", property.collides_with(seen)),
            (class, "class", "", class.collides_with(property)),
        ] {
            writeln!(texts[kind.file], "{}{word} n{name}{rest}", kind.modifiers()).unwrap();
            if collides {
                expected[kind.file].push(declared[kind.file]);
            }
            declared[kind.file] += 1;
        }
    }
    let (db, files) = files_of(TestDb::new(), &[&texts[0], &texts[1]]);
    let found = redeclarations(&db, files[0]);
    assert!(found.classifiers.is_empty());
    for (file, expected) in files.iter().zip(expected) {
        assert_eq!(positions(&db, *file, &found.properties), expected);
    }
}

/// kotlinc 2.5.0 compares the receivers of two callables alone: a property
/// with a context and a hidden one both take a classifier's name, and an
/// extension doesn't.
#[test]
fn only_an_extension_property_shares_its_name_with_a_classifier() {
    let (db, files) = files_of(
        TestDb::new(),
        &[
            "val Int.A get() = 1\nclass A",
            "context(x: Int) val B get() = 1\nobject B",
            "@Deprecated(\"\", level = DeprecationLevel.HIDDEN) val C = 1\ntypealias C = Int",
            "fun D() {}\ninterface D",
            "val e = 1\nclass E",
        ],
    );
    let found = redeclarations(&db, files[0]);
    assert_eq!(
        names(&found.properties, &files, &db),
        [vec![], vec!["B", "B"], vec!["C", "C"], vec![], vec![]]
    );
    assert!(found.classifiers.is_empty());
}

/// Two classifiers of one name are another report, which a property beside
/// them doesn't repeat.
#[test]
fn a_classifier_is_recorded_for_another_classifier_or_for_a_property() {
    let (db, files) = files_of(
        TestDb::new(),
        &["class N\nval N = 1\nval N = 2", "object N", "val N = 3"],
    );
    let found = redeclarations(&db, files[0]);
    assert_eq!(
        names(&found.properties, &files, &db),
        [vec!["N", "N"], vec![], vec!["N"]]
    );
    assert_eq!(
        names(&found.classifiers, &files, &db),
        [vec!["N"], vec!["N"], vec![]]
    );
}

/// kotlinc 2.5.0 takes classes, interfaces, objects and typealiases for one
/// kind of name.
#[test]
fn every_kind_of_classifier_shares_one_name() {
    let (db, files) = files_of(
        TestDb::new(),
        &[
            "class N\ninterface N",
            "object N\ntypealias N = Int",
            "class M",
            "enum class `N`",
        ],
    );
    let found = redeclarations(&db, files[0]);
    assert_eq!(
        names(&found.classifiers, &files, &db),
        [vec!["N", "N"], vec!["N", "N"], vec![], vec!["N"]]
    );
    assert!(found.properties.is_empty());
}

/// An extension is known by its receiver too, and by the class an alias of
/// the receiver stands for.
#[test]
fn properties_with_different_receivers_or_contexts_do_not_collide() {
    let (db, files) = files_of(
        TestDb::new(),
        &[
            "typealias Text = String
val p = 1
val String.p get() = 1
val Int.p get() = 1
val String?.p get() = 1
context(a: Int) val p get() = 1",
            "val Text.p get() = 1
context(b: Int) val p get() = 1
context(a: Int) val Int.p get() = 1",
        ],
    );
    // `String.p` and `Text.p`, and the two with an `Int` context.
    let found = redeclarations(&db, files[0]).properties.clone();
    assert_eq!(positions(&db, files[0], &found), [2, 5]);
    assert_eq!(positions(&db, files[1], &found), [0, 1]);
}

/// A receiver that doesn't resolve, or that is a type parameter, can't be
/// compared, and a comparison that can't be made reports nothing.
#[test]
fn a_receiver_or_a_context_that_cannot_be_compared_collides_with_none() {
    let (db, files) = files_of(
        TestDb::new(),
        &[
            "val Missing.a get() = 1\nval Missing.a get() = 1",
            "val <T> T.b get() = 1\nval <T> T.b get() = 1",
            "context(x: Missing) val c get() = 1\ncontext(x: Missing) val c get() = 1",
            "class String\nval <String> String.d get() = 1\nval String.d get() = 1",
        ],
    );
    let found = redeclarations(&db, files[0]);
    assert!(found.properties.is_empty(), "{found:?}");
}

/// A property at the hidden level leaves its name to another, as the import
/// its annotation goes through says. A class keeps it.
#[test]
fn a_hidden_property_gives_its_name_up() {
    let hidden = "level = DeprecationLevel.HIDDEN)";
    let plain = format!(
        "annotation class Other
@Deprecated(\"\", {hidden} val a = 1
val a = 2
@[Other Deprecated(\"\", {hidden}] val c = 1
val c = 2
@Deprecated(\"\", level = DeprecationLevel.ERROR) val d = 1
val d = 2
@Deprecated(\"\", {hidden} class E
class E
@Deprecated(\"\", level = (DeprecationLevel.HIDDEN)) val f = 1
val f = 2
@Deprecated(\"\", level = ((DeprecationLevel.ERROR))) val g = 1
val g = 2"
    );
    let aliased = format!(
        "import kotlin.Deprecated as Gone
import kotlin.DeprecationLevel.HIDDEN as Level
@Gone(\"\", {hidden} val b = 1
val b = 2
@Gone(\"\", level = Level) val h = 1
val h = 2"
    );
    let (db, files) = files_of(TestDb::new(), &[&plain, &aliased]);
    let found = redeclarations(&db, files[0]);
    assert_eq!(
        names(&found.properties, &files, &db),
        [vec!["d", "d", "g", "g"], vec![]]
    );
    assert_eq!(
        names(&found.classifiers, &files, &db),
        [vec!["E", "E"], vec![]]
    );
}

/// The names of several buckets come in source order, in which a hash map
/// wouldn't give them, and a new name changes the order of none.
#[test]
fn collisions_come_in_source_order_whatever_else_the_package_declares() {
    let text: String = (0..40)
        .map(|i| format!("val z{0} = 1\nclass Z{0}\n", (i * 7) % 20))
        .collect();
    let order: Vec<_> = (0..40).map(|i| format!("z{}", (i * 7) % 20)).collect();
    let (mut db, files) = files_of(TestDb::new(), &[&text, "val other = 1"]);
    let first = redeclarations(&db, files[0]);
    assert_eq!(names(&first.properties, &files[..1], &db), [order]);
    let more: String = (0..50).map(|i| format!("val other{i} = 1\n")).collect();
    db.set_file_text(files[1], &more);
    assert_eq!(redeclarations(&db, files[0]), first);
}

#[test]
fn a_declaration_without_a_name_collides_with_none() {
    let (db, files) = files_of(TestDb::new(), &["class\nclass\ninterface {}\nobject {}"]);
    assert_eq!(
        *redeclarations(&db, files[0]),
        PackageRedeclarations::default()
    );
}

// The files of a package

#[test]
fn a_package_is_known_by_its_dotted_name_and_has_no_part_in_one_beneath_it() {
    let (db, files) = files_of(
        TestDb::new(),
        &[
            "package a.b\nclass C",
            "package a.`b`\nclass C",
            "package a\nclass C",
            "package a.b.c\nclass C",
            "class C",
        ],
    );
    let found = redeclarations(&db, files[0]);
    assert_eq!(
        names(&found.classifiers, &files, &db),
        [vec!["C"], vec!["C"], vec![], vec![], vec![]]
    );
    for alone in &files[2..] {
        assert!(redeclarations(&db, *alone).classifiers.is_empty());
    }
}

/// A script is compiled by itself, and no Java class is in its package.
#[test]
fn a_script_and_a_java_file_are_no_part_of_the_package() {
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("A.kt", "class C", Language::Kotlin);
    let (script, _) = db.add_file_at("b.kts", "class C", Language::KotlinScript);
    let (java, _) = db.add_file_at("C.java", "class C {}", Language::Java);
    db.seal_workspace();
    assert!(redeclarations(&db, file).classifiers.is_empty());
    assert!(package_scope_of(db.db(), script).is_none());
    assert!(package_scope_of(db.db(), java).is_none());
}

/// kotlinc reads a source path file for its names and doesn't compile it.
#[test]
fn a_file_on_the_source_path_is_in_no_compiled_package() {
    let (mut db, files) = files_of(TestDb::new(), &["class C", "class C"]);
    assert_eq!(redeclarations(&db, files[0]).classifiers.len(), 2);
    let on_path = BTreeSet::from([files[1].file_id(db.db())]);
    let paths = SourcePaths::new(db.db(), BTreeMap::new(), Some(vec!["lib".into()]), on_path);
    db.db_mut().set_source_paths(paths);
    assert!(redeclarations(&db, files[0]).classifiers.is_empty());
    assert!(package_scope_of(db.db(), files[1]).is_none());
}

/// The list of a workspace and the files of its database change one after
/// the other, and a check can run between.
#[test]
fn a_file_the_workspace_lists_before_it_is_read_is_passed_over() {
    let (mut db, files) = files_of(TestDb::new(), &["class C", "class C"]);
    let listed: Arc<[FileId]> = (0..5).map(FileId::new).collect();
    let workspace = Workspace::new(db.db(), listed);
    db.db_mut().set_workspace(workspace);
    assert_eq!(redeclarations(&db, files[0]).classifiers.len(), 2);
}

#[test]
fn a_database_without_a_workspace_has_an_empty_package() {
    let mut db = TestDb::new();
    let (file, _) = db.add_kotlin("class C\nclass C");
    assert_eq!(*redeclarations(&db, file), PackageRedeclarations::default());
}

// What an edit computes

/// The queries of this module, as Salsa's events name them.
const PARTITION: &str = "kotlin_package_partition(";
const FILES: &str = "kotlin_package_files(";
const SUMMARY: &str = "file_top_level_summary(";
const REDECLARATIONS: &str = "package_top_level_redeclarations(";

/// A project that counts the queries each step runs.
struct Project {
    db: TestDb,
    files: Vec<SourceFile>,
    logs: Arc<Mutex<Option<Vec<String>>>>,
}

impl Project {
    fn new(texts: &[&str]) -> Self {
        let logs = Arc::new(Mutex::new(None));
        let (db, files) = files_of(TestDb::with_logs(Arc::clone(&logs)), texts);
        Self { db, files, logs }
    }

    /// The colliding properties and classifiers of each file, each package
    /// asked for, and how often each of `queries` ran for them.
    fn ask<const N: usize>(&self, queries: [&str; N]) -> (Vec<Vec<String>>, [usize; N]) {
        *self.logs.lock() = Some(Vec::new());
        let found = self
            .files
            .iter()
            .map(|file| {
                let found = redeclarations(&self.db, *file);
                let of = |map| names(map, std::slice::from_ref(file), &self.db).concat();
                [of(&found.properties), of(&found.classifiers)].concat()
            })
            .collect();
        let logs = self.logs.lock().take().unwrap();
        let runs = queries.map(|query| logs.iter().filter(|line| line.contains(query)).count());
        (found, runs)
    }

    fn edit(&mut self, file: usize, text: &str) {
        self.db.set_file_text(self.files[file], text);
    }
}

const NONE: Vec<&str> = Vec::new();

#[test]
fn an_edit_inside_a_body_runs_none_of_the_queries() {
    let mut project = Project::new(&[
        "package p\nclass C { fun f() = 1 }\nval v = 1",
        "package p\nclass C",
    ]);
    let all = [PARTITION, FILES, SUMMARY, REDECLARATIONS];
    let (found, runs) = project.ask(all);
    assert_eq!((found, runs), (vec![vec!["C".into()]; 2], [1, 1, 2, 1]));
    project.edit(0, "package p\nclass C { fun f() = 42 }\nval v = 2 + 3");
    let (found, runs) = project.ask(all);
    assert_eq!(found, [["C"], ["C"]]);
    assert_eq!(runs[0], 0, "the package of each file is as it was");
    assert_eq!(runs[1], 0, "and so are the files of the package");
    assert_eq!(runs[2], 0, "no item tree changed");
    assert_eq!(runs[3], 0, "and no declaration changed");
}

/// `private`, `expect` and `actual` in one file decide what the other files
/// of its package report.
#[test]
fn a_modifier_edited_in_one_file_changes_the_reports_of_its_siblings() {
    let sibling = "package p\nexpect class C\nexpect val v: Int\nval w = 1";
    let mut project = Project::new(&[
        sibling,
        "package p\nactual class C\nactual val v: Int = 1\nprivate val w = 1",
    ]);
    let counted = [PARTITION, SUMMARY, REDECLARATIONS];
    // The private property sees the public one, and isn't seen by it.
    assert_eq!(project.ask(counted).0, [NONE, vec!["w"]]);

    // The `actual` class becomes a second one.
    project.edit(
        1,
        "package p\nclass C\nactual val v: Int = 1\nprivate val w = 1",
    );
    let (found, runs) = project.ask(counted);
    assert_eq!(found, [vec!["C"], vec!["w", "C"]]);
    assert_eq!(runs, [0, 1, 1]);

    // So does the property, and the class is a second `expect` one.
    project.edit(
        1,
        "package p\nexpect class C\nval v: Int = 1\nprivate val w = 1",
    );
    let (found, runs) = project.ask(counted);
    assert_eq!(found, [vec!["v", "C"], vec!["v", "w", "C"]]);
    assert_eq!(runs, [0, 1, 1]);

    // A public one is seen by both.
    project.edit(
        1,
        "package p\nactual class C\nactual val v: Int = 1\nval w = 1",
    );
    let (found, runs) = project.ask(counted);
    assert_eq!(found, [["w"], ["w"]]);
    assert_eq!(runs, [0, 1, 1]);

    project.edit(
        1,
        "package p\nactual class C\nactual val v: Int = 1\nprivate val w = 1",
    );
    assert_eq!(project.ask(counted).0, [NONE, vec!["w"]]);
}

/// The two files that change place are in the partition of the workspace,
/// and the package neither is in has the files it had.
#[test]
fn a_file_that_changes_its_package_leaves_the_others_as_they_are() {
    let mut project = Project::new(&[
        "package p\nclass C",
        "package p\nclass C",
        "package q\nclass C",
        "package r\nclass C",
    ]);
    let all = [PARTITION, FILES, SUMMARY, REDECLARATIONS];
    let (found, runs) = project.ask(all);
    assert_eq!(found, [vec!["C"], vec!["C"], vec![], vec![]]);
    assert_eq!(runs, [1, 3, 4, 3]);

    project.edit(1, "package q\nclass C");
    let (found, runs) = project.ask(all);
    assert_eq!(found, [vec![], vec!["C"], vec!["C"], vec![]]);
    assert_eq!(runs[0], 1);
    assert_eq!(runs[1], 3, "each package looks itself up again");
    assert_eq!(runs[3], 2, "and `r` finds what it had");
}

/// A property of one file and a class of another: each file reports its half,
/// and an edit that hides the property from the class takes one away.
#[test]
fn a_property_edited_in_one_file_changes_the_report_of_a_class_in_another() {
    let mut project = Project::new(&["package p\nclass N", "package p\nval N = 1"]);
    let counted = [SUMMARY, REDECLARATIONS];
    assert_eq!(project.ask(counted), (vec![vec!["N".into()]; 2], [2, 1]));
    project.edit(1, "package p\nprivate val N = 1");
    assert_eq!(
        project.ask(counted),
        (vec![vec![], vec!["N".into()]], [1, 1])
    );
    project.edit(1, "package p\nval Int.N get() = 1");
    assert_eq!(project.ask(counted), (vec![Vec::new(); 2], [1, 1]));
}

#[test]
fn a_file_moved_to_another_compilation_leaves_the_package() {
    let mut project = Project::new(&["package p\nclass C", "package p\nclass C"]);
    let all = [PARTITION, REDECLARATIONS];
    assert_eq!(project.ask(all), (vec![vec!["C".into()]; 2], [1, 1]));
    let id = |name: &str| CompilationId {
        module: "m".into(),
        name: name.into(),
    };
    let ids = project
        .files
        .iter()
        .map(|file| file.file_id(project.db.db()));
    let by_file: BTreeMap<_, _> = ids.zip([id("main"), id("test")]).collect();
    let compilations = ["main", "test"].map(|name| (id(name), Compilation::default()));
    let compilations =
        FileCompilations::new(project.db.db(), by_file, BTreeMap::from(compilations));
    project.db.db_mut().set_file_compilations(compilations);
    assert_eq!(project.ask(all), (vec![Vec::new(); 2], [1, 2]));
}

#[test]
fn a_file_added_to_the_workspace_joins_its_package() {
    let mut project = Project::new(&["package p\nclass C", "package q\nclass C"]);
    let all = [PARTITION, SUMMARY, REDECLARATIONS];
    assert_eq!(project.ask(all), (vec![Vec::new(); 2], [1, 2, 2]));
    let (added, _) = project
        .db
        .add_file_at("New.kt", "package p\nclass C", Language::Kotlin);
    project.db.seal_workspace();
    project.files.push(added);
    let (found, runs) = project.ask(all);
    assert_eq!(found, [vec!["C"], vec![], vec!["C"]]);
    assert_eq!(
        runs,
        [1, 1, 1],
        "`q` and the files read before are as they were"
    );
}

/// Each file reports its own half of a collision across files, and loses it
/// when the other half goes.
#[test]
fn both_files_of_a_collision_report_it_until_one_is_edited() {
    let mut project = Project::new(&[
        "package p\nclass Config { fun f() = 1 }\nval x = 1",
        "package p\nclass Other",
    ]);
    let reports = |project: &Project| -> Vec<Vec<_>> {
        let of = |file: &SourceFile| {
            let classes = reports_of(
                &project.db,
                *file,
                Box::new(KotlinClassifierRedeclarationCheck),
            );
            let properties = reports_of(&project.db, *file, Box::new(KotlinRedeclarationCheck));
            classes.into_iter().chain(properties).collect()
        };
        project.files.iter().map(of).collect()
    };
    assert_eq!(reports(&project), [vec![], vec![]]);
    project.edit(1, "package p\nval x = 2\nclass Config");
    let class = |start| {
        let kind = DiagnosticKind::KClassifierRedeclaration;
        (
            start,
            start + "Config".len(),
            kind,
            vec!["Config".to_string()],
        )
    };
    let property = |start| {
        let kind = DiagnosticKind::KRedeclaration;
        (start, start + 1, kind, vec!["x".to_string()])
    };
    assert_eq!(
        reports(&project),
        [vec![class(16), property(43)], vec![class(26), property(14)]]
    );
    project.edit(1, "package p\nclass Renamed");
    assert_eq!(reports(&project), [vec![], vec![]]);
}

/// A cancelled call stops at the next file it would summarize, and the call
/// after it starts with what is done.
#[test]
fn a_call_cancelled_between_two_files_reads_no_further() {
    const FILE_COUNT: usize = 5;
    let cancellation = Arc::new(CallCancellation::default());
    let summaries = Arc::new(Mutex::new(0));
    let db = TestDb::with_event_hook({
        let (cancellation, summaries) = (Arc::clone(&cancellation), Arc::clone(&summaries));
        move |event| {
            if matches!(event.kind, salsa::EventKind::WillExecute { .. })
                && format!("{:?}", event.kind).contains(SUMMARY)
            {
                *summaries.lock() += 1;
                cancellation.cancel();
            }
        }
    });
    let (db, files) = files_of(db, &["package p\nclass C"; FILE_COUNT]);
    let mut bound = db.db().clone();
    bound.set_call(Some(cancellation));
    let stopped = salsa::Cancelled::catch(std::panic::AssertUnwindSafe(|| {
        let scope = package_scope_of(&bound, files[0]).unwrap();
        package_top_level_redeclarations(&bound, scope)
    }));
    assert!(
        matches!(stopped, Err(salsa::Cancelled::Local)),
        "{stopped:?}"
    );
    assert_eq!(*summaries.lock(), 1);
    drop(bound);

    let found = redeclarations(&db, files[0]);
    assert_eq!(names(&found.classifiers, &files, &db), [["C"]; FILE_COUNT]);
    let run = *summaries.lock();
    assert!((FILE_COUNT..=FILE_COUNT + 1).contains(&run), "{run}");
}
