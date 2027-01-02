// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The class files each compilation completes, kept by file across analysis
//! waves: what a record replaces, and what merging, selecting and forgetting
//! files leave.
//!
//! Each library class here is one class-file version newer than javac 25
//! reads in silence, so the diagnostics of an accumulator name exactly the
//! classes it holds.

use std::cell::RefCell;
use std::sync::Arc;
use std::time::Duration;

use rustc_hash::FxHashSet;
use vlie_analysis_compilation::class_files::{
    CompletedClassFiles, UnitReport, class_file_diagnostics, reachable,
};
use vlie_core::FileId;
use vlie_salsa::JarEntry;

use crate::class_dirs::{Archives, ClassFile, JAVA_25};
use crate::project::{Project, findings, java};

/// A library of `p.A`, `p.B` and `p.C`.
fn library(archives: &Archives) -> JarEntry {
    let newer = |name| ClassFile::class(name).version(JAVA_25 + 1, 0);
    archives.classes("lib", &["p/A", "p/B", "p/C"].map(newer))
}

/// A module of three files, each of which completes one library class.
fn project(archives: &Archives) -> Project {
    Project::new(&[
        ("app/main/First.java", "class First { p.A a; }"),
        ("app/main/Second.java", "class Second { p.B b; }"),
        ("app/main/Third.java", "class Third { p.C c; }"),
    ])
    .archive_class_path(archives, &[library(archives)])
    .versions(java(25, 25))
}

const FIRST: &str = "app/main/First.java";
const SECOND: &str = "app/main/Second.java";
const THIRD: &str = "app/main/Third.java";

/// What `project`'s `files`, recorded in this order, complete.
fn recorded(project: &Project, files: &[&str]) -> CompletedClassFiles {
    let mut completed = CompletedClassFiles::new();
    for file in files {
        completed.record_file(project.db.db(), project.file(file));
    }
    completed
}

/// Each finding's module and class.
fn classes(project: &Project, completed: &CompletedClassFiles) -> Vec<String> {
    findings(&completed.diagnostics(project.db.db()))
        .iter()
        .map(|finding| {
            finding
                .replace("ClassFileBigMajorVersion(", "")
                .replace(", 70, 69)", "")
        })
        .collect()
}

/// A caller that analyzes an edited file again replaces its
/// record alone, and a deleted file takes its record along.
#[test]
fn a_record_replaces_the_files_earlier_one_and_forget_removes_it() {
    let archives = Archives::new();
    let mut project = project(&archives);
    let mut completed = recorded(&project, &[FIRST, SECOND]);
    assert_eq!(classes(&project, &completed), ["p.A", "p.B"]);

    project.edit(FIRST, "class First { p.C c; }");
    completed.record_file(project.db.db(), project.file(FIRST));
    assert_eq!(classes(&project, &completed), ["p.B", "p.C"]);

    completed.forget_file(project.id(FIRST));
    completed.forget_file(project.id(FIRST));
    completed.forget_file(FileId::new(99));
    assert_eq!(classes(&project, &completed), ["p.B"]);

    completed.forget_file(project.id(SECOND));
    assert!(completed.diagnostics(project.db.db()).is_empty());
}

/// Files of one compilation that complete the same class report it once.
#[test]
fn a_class_two_files_complete_is_reported_once_and_outlives_either_file() {
    let archives = Archives::new();
    let mut project = project(&archives);
    project.edit(SECOND, "class Second { p.A a; }");
    let mut completed = recorded(&project, &[FIRST, SECOND]);
    assert_eq!(classes(&project, &completed), ["p.A"]);
    completed.forget_file(project.id(FIRST));
    assert_eq!(classes(&project, &completed), ["p.A"]);
}

/// A report a panic or a parse cap left incomplete says nothing about the
/// class files of its file, and a record from before it is stale.
#[test]
fn only_a_complete_report_is_recorded() {
    let archives = Archives::new();
    let project = project(&archives);
    let report = |partial, capped| UnitReport {
        unit: project.file(FIRST),
        diagnostics: Arc::default(),
        partial,
        capped,
        elapsed: Duration::ZERO,
    };
    for (partial, capped, expected) in [
        (false, false, &["p.A", "p.B"][..]),
        (true, false, &["p.B"]),
        (false, true, &["p.B"]),
        (true, true, &["p.B"]),
    ] {
        for before in [&[SECOND][..], &[FIRST, SECOND]] {
            let mut completed = recorded(&project, before);
            completed.record_report(project.db.db(), &report(partial, capped));
            assert_eq!(
                classes(&project, &completed),
                expected,
                "partial {partial}, capped {capped}, after {before:?}"
            );
        }
    }
}

/// javac alone reads class files this way, so a Kotlin file has no record,
/// nor has a file with so many errors that its bodies aren't analyzed.
#[test]
fn a_kotlin_file_and_a_file_without_semantics_have_no_record() {
    let archives = Archives::new();
    let mut project = Project::new(&[
        ("app/main/K.kt", "class K { val a: p.A? = null }"),
        (FIRST, "class First { p.A a; }"),
    ])
    .archive_class_path(&archives, &[library(&archives)])
    .versions(java(25, 25));
    let kotlin = recorded(&project, &["app/main/K.kt"]);
    assert!(kotlin.diagnostics(project.db.db()).is_empty());

    let mut completed = recorded(&project, &[FIRST]);
    assert_eq!(classes(&project, &completed), ["p.A"]);
    let errors = "int x = ; ".repeat(vlie_parse_queries::MAX_ERRORS_PER_FILE + 1);
    project.edit(FIRST, &format!("class First {{ p.A a; {errors} }}"));
    completed.record_file(project.db.db(), project.file(FIRST));
    assert!(completed.diagnostics(project.db.db()).is_empty());
}

/// A workspace can list a file the database has dropped.
#[test]
fn a_file_the_database_lacks_completes_nothing() {
    use salsa::Setter as _;
    use vlie_salsa::Db as _;

    let archives = Archives::new();
    let mut project = project(&archives);
    let workspace = project.db.db().workspace().unwrap();
    let files = vec![FileId::new(99), project.id(FIRST)];
    workspace.set_files(project.db.db_mut()).to(files.into());
    assert_eq!(
        findings(&*class_file_diagnostics(project.db.db())),
        ["ClassFileBigMajorVersion(p.A, 70, 69)"]
    );
}

/// Each compilation of each module completes class files of its own, and a
/// file that moves to another takes its record there.
#[test]
fn files_are_kept_by_their_compilation_and_follow_a_reassignment() {
    use salsa::Setter as _;
    use vlie_salsa::Compilation;

    let archives = Archives::new();
    let uses = "class Use { p.A a; }";
    let mut project = Project::new(&[
        ("app/main/A.java", uses),
        ("app/test/B.java", uses),
        ("lib/main/C.java", uses),
    ])
    .archive_class_path(&archives, &[library(&archives)])
    .versions(java(25, 25))
    .modules(&[("app", &[]), ("lib", &[])])
    .compilations(&["app/main", "app/test", "lib/main"].map(|name| (name, Compilation::default())))
    .options(
        crate::project::Options::default()
            .module("app", &[])
            .module("lib", &[]),
    );
    let files = ["app/main/A.java", "app/test/B.java", "lib/main/C.java"];
    let mut completed = recorded(&project, &files);
    assert_eq!(
        classes(&project, &completed),
        ["app: p.A", "app: p.A", "lib: p.A"]
    );

    // `B.java` becomes a file of `app`'s main compilation.
    let compilations = project.db.db().file_compilations().unwrap();
    let mut by_file = compilations.by_file(project.db.db()).clone();
    by_file.insert(
        project.id("app/test/B.java"),
        crate::project::compilation_id("app/main"),
    );
    compilations.set_by_file(project.db.db_mut()).to(by_file);
    completed.record_file(project.db.db(), project.file("app/test/B.java"));
    assert_eq!(classes(&project, &completed), ["app: p.A", "lib: p.A"]);
}

#[test]
fn merging_replaces_the_records_of_files_both_hold_in_any_order() {
    let archives = Archives::new();
    let mut project = project(&archives);
    let before = recorded(&project, &[FIRST, SECOND]);
    project.edit(FIRST, "class First { p.C c; }");
    let after = recorded(&project, &[FIRST, THIRD]);

    let merged = |base: &CompletedClassFiles, delta: &CompletedClassFiles| {
        let mut merged = base.clone();
        merged.merge(delta.clone());
        classes(&project, &merged)
    };
    assert_eq!(merged(&before, &after), ["p.B", "p.C"]);
    assert_eq!(merged(&after, &before), ["p.A", "p.B", "p.C"]);
    let empty = CompletedClassFiles::new();
    assert_eq!(merged(&empty, &before), ["p.A", "p.B"]);
    assert_eq!(merged(&before, &empty), ["p.A", "p.B"]);

    // Waves of distinct files give one result in whatever order they end.
    let waves = [FIRST, SECOND, THIRD].map(|file| recorded(&project, &[file]));
    for order in [[0, 1, 2], [2, 1, 0], [1, 2, 0]] {
        let mut all = CompletedClassFiles::new();
        for wave in order {
            all.merge(waves[wave].clone());
        }
        assert_eq!(classes(&project, &all), ["p.B", "p.C"], "{order:?}");
    }
}

#[test]
fn a_subset_holds_the_records_of_its_files_alone() {
    let archives = Archives::new();
    let project = project(&archives);
    let all = recorded(&project, &[FIRST, SECOND]);
    for (files, expected) in [
        (&[FIRST][..], &["p.A"][..]),
        (&[SECOND, FIRST], &["p.A", "p.B"]),
        // `Third` has no record.
        (&[THIRD, SECOND], &["p.B"]),
        (&[], &[]),
    ] {
        let ids: Vec<FileId> = files.iter().map(|file| project.id(file)).collect();
        let (subset, ran) = project.executed(&["class_files_completed"], |_| all.subset(&ids));
        assert_eq!(classes(&project, &subset), expected, "{files:?}");
        assert!(ran.is_empty(), "a selection analyzes no file");
    }
    assert_eq!(classes(&project, &all), ["p.A", "p.B"]);

    let mut cleared = all;
    cleared.clear();
    assert!(cleared.diagnostics(project.db.db()).is_empty());
    cleared.record_file(project.db.db(), project.file(FIRST));
    assert_eq!(classes(&project, &cleared), ["p.A"], "it records again");
}

/// The files of one compilation share its options, but a model can give
/// them several levels. The file with the lowest ID decides, so the answer
/// never follows the order the files were analyzed or merged in.
#[test]
fn the_first_file_of_the_compilation_gives_the_javac_that_reads_it() {
    let archives = Archives::new();
    // To javac 26 the classes are of its own version.
    let project = project(&archives).file_versions(java(26, 26), &[(SECOND, java(25, 25))]);
    let all = recorded(&project, &[THIRD, FIRST, SECOND]);
    for (files, expected) in [
        (&[FIRST, SECOND, THIRD][..], &[][..]),
        (&[THIRD, SECOND, FIRST], &[]),
        (&[SECOND, THIRD], &["p.B", "p.C"]),
        (&[THIRD, SECOND], &["p.B", "p.C"]),
        (&[THIRD], &[]),
    ] {
        let completed = recorded(&project, files);
        assert_eq!(classes(&project, &completed), expected, "{files:?}");

        let mut merged = CompletedClassFiles::new();
        for file in files {
            merged.merge(recorded(&project, &[file]));
        }
        assert_eq!(classes(&project, &merged), expected, "{files:?} merged");

        let ids: Vec<_> = files.iter().map(|file| project.id(file)).collect();
        assert_eq!(
            classes(&project, &all.subset(&ids)),
            expected,
            "{files:?} selected"
        );
    }

    let mut completed = recorded(&project, &[THIRD, FIRST, SECOND]);
    completed.forget_file(project.id(FIRST));
    assert_eq!(classes(&project, &completed), ["p.B", "p.C"]);
    completed.record_file(project.db.db(), project.file(FIRST));
    assert!(classes(&project, &completed).is_empty());
}

/// The expressions of a file share most of their types, so a walk from
/// every expression expands each type once. The walk of `n` roots over a
/// chain of `n` nodes would otherwise take their square.
#[test]
fn a_node_many_roots_share_is_expanded_once() {
    const NODES: usize = 200;
    let asked = RefCell::new(Vec::new());
    let roots = (0..NODES).chain(0..NODES);
    let reached = reachable(roots, |node, next: &mut Vec<usize>| {
        asked.borrow_mut().push(node);
        // Each node leads to the next two, and the last ones to the first.
        next.extend([(node + 1) % NODES, (node + 2) % NODES]);
    });
    let mut asked = asked.into_inner();
    asked.sort_unstable();
    assert_eq!(asked, (0..NODES).collect::<Vec<_>>());
    assert_eq!(reached, (0..NODES).collect::<FxHashSet<_>>());
}

#[test]
fn a_walk_reaches_what_its_roots_lead_to_and_nothing_else() {
    let edges: [(u8, &[u8]); 5] = [(1, &[2, 3]), (2, &[4]), (3, &[1]), (4, &[]), (5, &[4])];
    let next = |node: u8, out: &mut Vec<u8>| {
        out.extend(
            edges
                .iter()
                .filter(|(from, _)| *from == node)
                .flat_map(|(_, to)| *to),
        );
    };
    for (roots, expected) in [
        (&[][..], &[][..]),
        (&[4], &[4]),
        (&[1], &[1, 2, 3, 4]),
        (&[5, 2], &[2, 4, 5]),
    ] {
        let mut reached: Vec<u8> = reachable(roots.iter().copied(), next).into_iter().collect();
        reached.sort_unstable();
        assert_eq!(reached, expected, "from {roots:?}");
    }
}
