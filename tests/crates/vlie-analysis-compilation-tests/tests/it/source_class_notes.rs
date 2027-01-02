// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_compilation::class_files::source_class_notes;
use vlie_salsa::TestDb;

use crate::class_file_annotations::add_standard_retention;

/// Whether a class file holds an annotation is written on the annotation
/// interface, so an edit of its retention changes the notes of each
/// class, Java's or Kotlin's, that uses it.
#[test]
fn notes_follow_the_retention_of_an_annotation_of_another_file() {
    let interface = |retention: &str| {
        format!(
            "import java.lang.annotation.*;\n\
                 @Retention(RetentionPolicy.{retention}) @interface Ann {{ E e(); }}\n\
                 enum E {{ X }}"
        )
    };
    let (mut db, java) = TestDb::single_java("@Ann(e = E.X) class J {}");
    let (kotlin, _) = db.add_kotlin("@Ann(e = E.X) class K");
    let (annotation, _) = db.add_java(&interface("RUNTIME"));
    add_standard_retention(&mut db);
    db.seal_workspace();
    let constants = |db: &TestDb| {
        [java, kotlin].map(|file| {
            source_class_notes(db.db(), file)
                .iter()
                .map(|(_, notes)| notes.annotation_enum_constants.len())
                .sum::<usize>()
        })
    };
    assert_eq!(constants(&db), [1, 1]);

    db.set_file_text(annotation, &interface("SOURCE"));
    assert_eq!(constants(&db), [0, 0]);
}

#[test]
fn nested_annotation_worklist_records_inner_enum_constants() {
    let mut db = TestDb::new();
    add_standard_retention(&mut db);
    db.add_java("package p; public enum E { X, Y }");
    db.add_java(
        "package p; import java.lang.annotation.*; \
             @Retention(RetentionPolicy.RUNTIME) public @interface Inner { E e(); }",
    );
    db.add_java(
        "package p; import java.lang.annotation.*; \
             @Retention(RetentionPolicy.RUNTIME) public @interface Outer { Inner value(); }",
    );
    let (file, _) = db.add_java("package p; @Outer(@Inner(e = E.Y)) public class C {}");
    db.seal_workspace();
    let notes = source_class_notes(db.db(), file);
    let (_, notes) = notes
        .iter()
        .find(|(path, _)| path.iter().map(|name| name.as_str()).eq(["C"]))
        .expect("notes for C");
    let constants: Vec<_> = notes
        .annotation_enum_constants
        .iter()
        .map(|constant| (constant.annotation.as_deref(), constant.constant.as_str()))
        .collect();
    assert_eq!(constants, [(Some("p.Inner"), "Y")]);
}
