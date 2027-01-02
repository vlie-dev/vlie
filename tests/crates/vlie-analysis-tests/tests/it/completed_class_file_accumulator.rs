// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use vlie_test_mocks::TestDb;

use rustc_hash::FxHashSet;
use vlie_analysis_compilation::class_files::{
    CompletedClassFiles, EXPANDED_TYPES, class_files_completed, declares_member,
};

#[test]
fn completed_classes_expand_shared_expression_types_once_per_file() {
    let (mut fixture, file) = TestDb::single_java(
        "class C { int f(int x) { return x + x; } int g(int y) { return y + y; } }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    // All expressions here have leaf types. Repeating any of those
    // types in either body contributes no new reachable class.
    let mut distinct = FxHashSet::default();
    for func in vlie_hir_queries::file_functions(db, file) {
        let inference = vlie_inference_bodies::inference(db, func);
        distinct.extend(inference.expr_types.values());
    }
    assert!(!distinct.is_empty());
    EXPANDED_TYPES.set(0);
    class_files_completed(db, file);
    assert_eq!(EXPANDED_TYPES.get(), distinct.len());
}

/// REQ-6902: an accumulator kept across batches replaces a file's
/// record when the file is analyzed again, keeps the other files'
/// records, moves the compilation's sample off a forgotten file, and
/// drops a compilation with its last file.
#[test]
fn a_record_replaces_the_files_earlier_one_and_forget_removes_it() {
    let mut db = TestDb::new();
    let (_, a) = db.add_java("package p; public class A {}");
    let (_, b) = db.add_java("package p; public class B {}");
    let (first_file, first) = db.add_java("class First { p.A a; }");
    let (second_file, second) = db.add_java("class Second { p.B b; }");
    db.seal_workspace();
    let lib = SmolStr::new(":lib");
    let app = SmolStr::new(":app");
    let assignments = vlie_salsa::ModuleAssignments::new(
        db.db(),
        std::collections::BTreeMap::from([
            (a, lib.clone()),
            (b, lib.clone()),
            (first, app.clone()),
            (second, app.clone()),
        ]),
        std::collections::BTreeMap::from([(lib.clone(), Vec::new()), (app, vec![lib])]),
    );
    db.db_mut().set_module_assignments(assignments);

    let classes = |completed: &CompletedClassFiles| -> Vec<String> {
        let mut names: Vec<String> = completed
            .recorded_classes()
            .map(|(_, fqn)| fqn.display())
            .filter(|name| name.starts_with("p."))
            .collect();
        names.sort();
        names.dedup();
        names
    };
    let mut completed = CompletedClassFiles::new();
    completed.record_file(db.db(), first_file);
    completed.record_file(db.db(), second_file);
    assert_eq!(classes(&completed), ["p.A", "p.B"]);
    assert_eq!(completed.compilation_count(), 1);

    db.set_file_text(first_file, "class First { p.B b; }");
    completed.record_file(db.db(), first_file);
    assert_eq!(
        classes(&completed),
        ["p.B"],
        "the edit replaced First's record"
    );

    completed.forget_file(first);
    assert_eq!(
        completed.samples().next(),
        Some(second),
        "the sample moved to the file left"
    );
    assert_eq!(classes(&completed), ["p.B"]);

    completed.forget_file(second);
    assert!(completed.compilation_count() == 0);
    assert!(completed.file_count() == 0);
}

#[test]
fn merge_subset_and_clear_preserve_compilation_entries() {
    let mut db = TestDb::new();
    let (_, a) = db.add_java("package p; public class A {}");
    let (_, b) = db.add_java("package p; public class B {}");
    let (first_file, first) = db.add_java("class First { p.A a; }");
    let (second_file, second) = db.add_java("class Second { p.B b; }");
    db.seal_workspace();
    let lib = SmolStr::new(":lib");
    let app = SmolStr::new(":app");
    let assignments = vlie_salsa::ModuleAssignments::new(
        db.db(),
        std::collections::BTreeMap::from([
            (a, lib.clone()),
            (b, lib.clone()),
            (first, app.clone()),
            (second, app.clone()),
        ]),
        std::collections::BTreeMap::from([(lib.clone(), Vec::new()), (app, vec![lib])]),
    );
    db.db_mut().set_module_assignments(assignments);

    let names = |completed: &CompletedClassFiles| -> Vec<String> {
        let mut out: Vec<String> = completed
            .recorded_classes()
            .map(|(_, fqn)| fqn.display())
            .filter(|name| name.starts_with("p."))
            .collect();
        out.sort();
        out.dedup();
        out
    };

    let mut base = CompletedClassFiles::new();
    base.record_file(db.db(), first_file);
    let mut delta = CompletedClassFiles::new();
    delta.record_file(db.db(), second_file);
    base.merge(delta);
    assert_eq!(names(&base), ["p.A", "p.B"]);

    let only_first = base.subset(&[first]);
    assert_eq!(names(&only_first), ["p.A"]);
    let only_second = base.subset(&[second]);
    assert_eq!(names(&only_second), ["p.B"]);

    base.clear();
    assert!(base.compilation_count() == 0);
    assert!(base.file_count() == 0);
}

#[test]
fn sample_is_always_lowest_file_id_across_record_merge_subset_forget() {
    let mut db = TestDb::new();
    let (f1, id1) = db.add_java("package p; class A {}");
    let (f2, id2) = db.add_java("package p; class B {}");
    let (f3, id3) = db.add_java("package p; class C {}");
    db.seal_workspace();

    let sample_of = |acc: &CompletedClassFiles| acc.samples().next();

    // Record in reverse order: sample must still be id1.
    let mut rev = CompletedClassFiles::new();
    rev.record_file(db.db(), f3);
    rev.record_file(db.db(), f2);
    rev.record_file(db.db(), f1);
    assert_eq!(sample_of(&rev), Some(id1));

    // Subset in reverse order: sample must still be id2.
    let sub = rev.subset(&[id3, id2]);
    assert_eq!(sample_of(&sub), Some(id2));

    // Merge in reverse order: sample must drop to id1.
    let mut merged = sub;
    let mut only_first = CompletedClassFiles::new();
    only_first.record_file(db.db(), f1);
    merged.merge(only_first);
    assert_eq!(sample_of(&merged), Some(id1));

    // Forget lowest file: sample advances to id2.
    merged.forget_file(id1);
    assert_eq!(sample_of(&merged), Some(id2));
}

#[test]
fn declares_member_ignores_enum_methods_named_like_missing_constant() {
    let mut db = TestDb::new();
    let (_, e_id) = db.add_java("package p; public enum E { X; public void Y() {} }");
    db.seal_workspace();
    let e_tid =
        vlie_declaration_index::resolve_type_id_from(db.db(), e_id, "p", "E").expect("enum E");
    assert!(declares_member(db.db(), e_id, e_tid, "X"));
    assert!(!declares_member(db.db(), e_id, e_tid, "Y"));
}
