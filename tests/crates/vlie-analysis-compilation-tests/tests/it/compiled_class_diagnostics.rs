// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use std::sync::Arc;
use vlie_analysis_compilation::class_files::{
    CompletedClassFiles, binary_name, class_file_diagnostics, class_files_completed,
    source_class_notes,
};
use vlie_core::Language;
use vlie_diagnostics::{DiagnosticKind, Severity};
use vlie_salsa::TestDb;

use crate::class_file_annotations::add_standard_retention;

/// ADR-0695: another build module's source class is a class file to the
/// module that reads it, whose notes are what its class file holds: the
/// enum constant `@Ann(e = E.Y)` names, with `Ann` given a value, and
/// nothing of `@Gone`, whose `SOURCE` retention keeps it out. The
/// reading module completes `Ann` too, and the declaring module reads
/// its own classes from source.
#[test]
fn another_modules_source_class_is_read_as_its_class_file() {
    let mut db = TestDb::new();
    add_standard_retention(&mut db);
    let (_, e) = db.add_java("package p; public enum E { X, Y, Z }");
    let (_, ann) = db.add_java(
        "package p; import java.lang.annotation.*; \
             @Retention(RetentionPolicy.RUNTIME) public @interface Ann { E e() default E.X; }",
    );
    let (_, gone) = db.add_java(
        "package p; import java.lang.annotation.*; \
             @Retention(RetentionPolicy.SOURCE) public @interface Gone { E e(); }",
    );
    let (c_file, c) = db.add_java(
        "package p; public class C { @Ann(e = E.Y) public void m() {} \
             @Gone(e = E.Z) public void n() {} }",
    );
    let (use_file, user) = db.add_java("class U { p.C c; }");
    db.seal_workspace();
    let lib = SmolStr::new(":lib");
    let app = SmolStr::new(":app");
    let assignments = vlie_salsa::ModuleAssignments::new(
        db.db(),
        std::collections::BTreeMap::from([
            (e, lib.clone()),
            (ann, lib.clone()),
            (gone, lib.clone()),
            (c, lib.clone()),
            (user, app.clone()),
        ]),
        std::collections::BTreeMap::from([(lib.clone(), Vec::new()), (app, vec![lib])]),
    );
    db.db_mut().set_module_assignments(assignments);

    let notes = source_class_notes(db.db(), c_file);
    let (_, c_notes) = notes
        .iter()
        .find(|(path, _)| path.iter().map(SmolStr::as_str).eq(["C"]))
        .unwrap();
    assert_eq!(
        c_notes.annotation_enum_constants,
        vec![vlie_binary_declarations::AnnotationEnumConstant {
            annotation: Some(SmolStr::new("p.Ann")),
            enum_class: SmolStr::new("p.E"),
            constant: SmolStr::new("Y"),
        }]
    );
    assert_eq!(c_notes.annotation_types, vec![SmolStr::new("p.Ann")]);

    let names = |file| -> Vec<String> {
        class_files_completed(db.db(), file)
            .iter()
            .map(|t| binary_name(db.db(), *t))
            .filter(|n| n.starts_with("p."))
            .collect()
    };
    assert_eq!(names(use_file), ["p.Ann", "p.C"]);
    assert!(names(c_file).is_empty());
}

/// Compile `db`'s Java with javac 25, which reports a missing enum
/// constant of a class file with no option.
fn compile_with_javac_25(db: &mut TestDb) {
    let versions = vlie_core::TargetVersions {
        java: vlie_core::JavaVersion::V25,
        java_compiler: vlie_core::JavaVersion::V25,
        ..Default::default()
    };
    let versions =
        vlie_salsa::LanguageVersions::new(db.db(), std::collections::BTreeMap::new(), versions);
    db.db_mut().set_language_versions(versions);
}

/// A class file has no source file, so a compilation whose first file is
/// generated gets its class-file warnings all the same.
#[test]
fn a_generated_first_file_keeps_the_compilations_class_file_warnings() {
    let mut db = TestDb::new();
    let (_, e) = db.add_java("package p; public enum E { X }");
    let (_, ann) = db.add_java(
        "package p; import java.lang.annotation.*; \
             @Retention(RetentionPolicy.RUNTIME) public @interface Ann { E e(); }",
    );
    let (_, c) = db.add_java("package p; public class C { @Ann(e = E.X) public void m() {} }");
    let (_, generated) = db.add_file_at(
        "target/generated-sources/G.java",
        "class G { p.C c; }",
        Language::Java,
    );
    let (_, written) = db.add_java("class U { p.C c; }");
    db.seal_workspace();
    let base = SmolStr::new(":base");
    let lib = SmolStr::new(":lib");
    let app = SmolStr::new(":app");
    // `app` depends on `lib` alone, so it can't find the enum `lib` names.
    let assignments = vlie_salsa::ModuleAssignments::new(
        db.db(),
        std::collections::BTreeMap::from([
            (e, base.clone()),
            (ann, lib.clone()),
            (c, lib.clone()),
            (generated, app.clone()),
            (written, app.clone()),
        ]),
        std::collections::BTreeMap::from([
            (base.clone(), Vec::new()),
            (lib.clone(), vec![base]),
            (app, vec![lib]),
        ]),
    );
    db.db_mut().set_module_assignments(assignments);
    compile_with_javac_25(&mut db);

    let found: Vec<_> = class_file_diagnostics(db.db())
        .iter()
        .map(|d| (d.diagnostic.kind, d.lint))
        .collect();
    // javac 25 reports the note with no lint category.
    assert!(
        found.contains(&(DiagnosticKind::UnknownEnumConstantReason, Some("always"))),
        "{found:?}"
    );
}

/// The enum constants a class file's annotations name are looked up only
/// where one of the two codes about them is on in a file of the
/// compilation (REQ-7420), and each is reported at its own level.
#[test]
fn enum_constants_are_looked_up_only_where_a_code_about_them_is_on() {
    use std::collections::{BTreeMap, BTreeSet};
    use vlie_diagnostics::{LevelTable, PathGlobs, PathLints, PathOverride};

    let reason = DiagnosticKind::UnknownEnumConstantReason;
    let unknown = DiagnosticKind::UnknownEnumConstant;
    let globs = |glob: &str| PathGlobs::compile(vec![glob.to_owned()]).unwrap();
    let entry = |levels: &[(DiagnosticKind, Option<Severity>)]| {
        let entry = PathOverride {
            files: globs("app/**"),
            levels: Arc::new(LevelTable {
                rules: levels
                    .iter()
                    .map(|&(kind, level)| (kind.code().to_owned(), level))
                    .collect(),
                ..LevelTable::default()
            }),
        };
        PathLints::new("".into(), "".into(), PathGlobs::default(), [entry].into())
    };
    let excluded = |glob: &str| PathLints::new("".into(), "".into(), globs(glob), Box::default());
    let hint = Some(Severity::Hint);
    for (path_lints, looked_up, expected) in [
        (
            PathLints::default(),
            true,
            vec![(reason, Severity::Warning), (unknown, Severity::Warning)],
        ),
        (excluded("app/**"), false, vec![]),
        (entry(&[(reason, None), (unknown, None)]), false, vec![]),
        // A file of the declaring module says nothing about `app`.
        (
            excluded("lib/**"),
            true,
            vec![(reason, Severity::Warning), (unknown, Severity::Warning)],
        ),
        // With one code off, the other keeps the constants it had.
        (
            entry(&[(reason, None), (unknown, hint)]),
            true,
            vec![(unknown, Severity::Hint)],
        ),
        (
            entry(&[(unknown, None)]),
            true,
            vec![(reason, Severity::Warning)],
        ),
    ] {
        let logs = Arc::new(parking_lot::Mutex::new(None));
        let mut db = TestDb::with_logs(Arc::clone(&logs));
        add_standard_retention(&mut db);
        let mut add = |path: &str, text: &str| db.add_file_at(path, text, Language::Java);
        // `app` sees `Seen` without a constant `Gone`, and not `Hidden`.
        let (_, hidden) = add("base/p/Hidden.java", "package p; public enum Hidden { X }");
        let (_, seen) = add("lib/p/Seen.java", "package p; public enum Seen { X, Gone }");
        let (_, old_seen) = add("app/p/Seen.java", "package p; public enum Seen { X }");
        let (_, ann) = add(
            "lib/p/Ann.java",
            "package p; import java.lang.annotation.*; \
                 @Retention(RetentionPolicy.RUNTIME) public @interface Ann { \
                 Hidden h(); Seen s(); }",
        );
        let annotated = "package p; public class C { \
                 @Ann(h = Hidden.X, s = Seen.Gone) public void m() {} }";
        let (c_file, c) = add("lib/p/C.java", annotated);
        let (user_file, user) = add("app/U.java", "class U { p.C c; }");
        db.seal_workspace();
        let [base, lib, app] = [":base", ":lib", ":app"].map(SmolStr::new);
        let assignments = vlie_salsa::ModuleAssignments::new(
            db.db(),
            BTreeMap::from([
                (hidden, base.clone()),
                (seen, lib.clone()),
                (old_seen, app.clone()),
                (ann, lib.clone()),
                (c, lib.clone()),
                (user, app.clone()),
            ]),
            BTreeMap::from([
                (base.clone(), Vec::new()),
                (lib.clone(), vec![base]),
                (app, vec![lib]),
            ]),
        );
        db.db_mut().set_module_assignments(assignments);
        let config = vlie_salsa::DiagnosticsConfig::builder(
            BTreeSet::new(),
            BTreeSet::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            true,
            None,
            None,
        )
        .path_lints(path_lints.clone())
        .new(db.db());
        db.db_mut().set_diagnostics_config(config);
        compile_with_javac_25(&mut db);

        let mut completed = CompletedClassFiles::new();
        completed.record_file(db.db(), user_file);
        // An edit makes the annotations of `C` be read again where the
        // evaluation asks for them.
        db.set_file_text(c_file, &annotated.replace("m()", "n()"));
        *logs.lock() = Some(Vec::new());
        let found: Vec<_> = completed
            .diagnostics(db.db())
            .into_iter()
            .map(|d| (d.diagnostic.kind, d.severity))
            .collect();
        let ran = logs.lock().take().unwrap();
        assert_eq!(found, expected, "{path_lints:?}");
        assert_eq!(
            ran.iter()
                .any(|event| event.contains("source_class_notes(")),
            looked_up,
            "{path_lints:?}: {ran:?}"
        );
    }
}

#[test]
fn static_named_import_completes_owning_class() {
    let mut db = TestDb::new();
    let (_, e) = db.add_java("package p; public enum E { X }");
    let (user_file, user) = db.add_java("package q; import static p.E.X; class U {}");
    db.seal_workspace();
    let lib = SmolStr::new(":lib");
    let app = SmolStr::new(":app");
    let assignments = vlie_salsa::ModuleAssignments::new(
        db.db(),
        std::collections::BTreeMap::from([(e, lib.clone()), (user, app.clone())]),
        std::collections::BTreeMap::from([(lib.clone(), Vec::new()), (app, vec![lib])]),
    );
    db.db_mut().set_module_assignments(assignments);

    let completed: Vec<String> = class_files_completed(db.db(), user_file)
        .iter()
        .map(|t| binary_name(db.db(), *t))
        .collect();
    assert!(
        completed.iter().any(|name| name == "p.E"),
        "import static p.E.X should complete p.E, got {completed:?}"
    );
}
