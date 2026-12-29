// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Single-module source path and class output tests.

use std::collections::BTreeMap;
use std::path::PathBuf;

use vlie_common::{DiagnosticKind, Language};

use super::placement_checks::path_under_dir;
use super::*;

/// J25047 (`FileNotOnSourcePath`) matches a compiled `module-info.java`
/// only when it shares the file's `CompilationScope`: an unrecorded file
/// never treats a recorded descriptor as part of its compilation, even
/// with the same build module assignment.
#[test]
fn file_not_on_source_path_requires_same_compilation_scope() {
    use vlie_salsa::{Compilation, CompilationId, FileCompilations, ModuleAssignments};

    let main = CompilationId {
        module: ":app".into(),
        name: "main".into(),
    };
    let count_j25047 = |db: &vlie_salsa::TestDb, file: SourceFile| {
        module_diagnostics(db.db(), file)
            .iter()
            .filter(|d| d.kind == DiagnosticKind::FileNotOnSourcePath)
            .count()
    };

    for with_same_module in [false, true] {
        let mut db = vlie_salsa::TestDb::new();
        let (_, sp_unused) = db.add_file_at(
            "sourcepath/r/Unused.java",
            "package r; class Unused {}",
            Language::Java,
        );
        let (_, descriptor_id) =
            db.add_file_at("m/module-info.java", "module m {}", Language::Java);
        let (unrecorded, unrecorded_id) = db.add_file_at(
            "m/q/Unrecorded.java",
            "package q; class Unrecorded {}",
            Language::Java,
        );
        let (recorded, recorded_id) = db.add_file_at(
            "m/q/Recorded.java",
            "package q; class Recorded {}",
            Language::Java,
        );
        db.seal_workspace();

        let entries = vec![SmolStr::new("sourcepath")];
        let paths = vlie_salsa::SourcePaths::new(
            db.db(),
            BTreeMap::from([(SmolStr::new(":app"), entries.clone())]),
            Some(entries),
            [sp_unused].into_iter().collect(),
        );
        vlie_salsa::Db::set_source_paths(db.db_mut(), paths);

        let compilations = FileCompilations::new(
            db.db(),
            BTreeMap::from([(descriptor_id, main.clone()), (recorded_id, main.clone())]),
            BTreeMap::from([(main.clone(), Compilation::default())]),
        );
        vlie_salsa::Db::set_file_compilations(db.db_mut(), compilations);

        if with_same_module {
            let modules = ModuleAssignments::new(
                db.db(),
                BTreeMap::from([
                    (descriptor_id, ":app".into()),
                    (unrecorded_id, ":app".into()),
                    (recorded_id, ":app".into()),
                ]),
                BTreeMap::new(),
            );
            db.db_mut().set_module_assignments(modules);
        }

        assert_eq!(
            count_j25047(&db, unrecorded),
            0,
            "with_same_module={with_same_module}"
        );
        assert_eq!(
            count_j25047(&db, recorded),
            1,
            "with_same_module={with_same_module}"
        );
    }
}

/// J25047 (`FileNotOnSourcePath`) exempts compiled source files located
/// under the compilation's class output directory (`-d`), matching javac's
/// `Modules.checkSourceLocation`, while still reporting files outside it
/// (including sibling directories that only share a string prefix).
#[test]
fn file_not_on_source_path_exempts_files_under_class_output_dir() {
    use vlie_salsa::{Compilation, CompilationId, FileCompilations};

    let main = CompilationId {
        module: ":app".into(),
        name: "main".into(),
    };
    let count_j25047 = |db: &vlie_salsa::TestDb, file: SourceFile| {
        module_diagnostics(db.db(), file)
            .iter()
            .filter(|d| d.kind == DiagnosticKind::FileNotOnSourcePath)
            .count()
    };

    let mut db = vlie_salsa::TestDb::new();
    let (_, sp_descriptor) = db.add_file_at(
        "/workspace/sourcepath/module-info.java",
        "module m {}",
        Language::Java,
    );
    let (in_output, in_output_id) = db.add_file_at(
        "/workspace/target/classes/com/x/Generated.java",
        "package com.x; public class Generated {}",
        Language::Java,
    );
    let (sibling_prefix, sibling_prefix_id) = db.add_file_at(
        "/workspace/target/classes_extra/com/x/Sibling.java",
        "package com.x; public class Sibling {}",
        Language::Java,
    );
    let (outside, outside_id) = db.add_file_at(
        "/workspace/other/com/x/Outside.java",
        "package com.x; public class Outside {}",
        Language::Java,
    );
    db.seal_workspace();

    let entries = vec![SmolStr::new("/workspace/sourcepath")];
    let paths = vlie_salsa::SourcePaths::new(
        db.db(),
        BTreeMap::new(),
        Some(entries),
        [sp_descriptor].into_iter().collect(),
    );
    vlie_salsa::Db::set_source_paths(db.db_mut(), paths);

    let compilation = Compilation {
        class_output_dir: vlie_salsa::ClassOutputDirectory::Present(PathBuf::from(
            "/workspace/target/classes",
        )),
        ..Default::default()
    };
    let compilations = FileCompilations::new(
        db.db(),
        BTreeMap::from([
            (in_output_id, main.clone()),
            (sibling_prefix_id, main.clone()),
            (outside_id, main.clone()),
        ]),
        BTreeMap::from([(main, compilation)]),
    );
    vlie_salsa::Db::set_file_compilations(db.db_mut(), compilations);

    assert_eq!(
        count_j25047(&db, in_output),
        0,
        "file under the compilation's class_output_dir must be exempted from J25047"
    );
    assert_eq!(
        count_j25047(&db, sibling_prefix),
        1,
        "sibling directory sharing a string prefix with class_output_dir must still report J25047"
    );
    assert_eq!(
        count_j25047(&db, outside),
        1,
        "file outside source path and class_output_dir must still report J25047"
    );
}

/// `path_under_dir` lexically normalizes `.` and `..` segments, handles
/// relative and absolute roots, rejects empty or escaping directories, and
/// requires a `/` path boundary.
#[test]
fn path_under_dir_normalizes_dot_parent_and_root_paths() {
    let empty_output = vlie_salsa::ClassOutputDirectory::from(Some(PathBuf::new()));
    assert!(path_under_dir(
        "com/x/A.java",
        empty_output.as_deref().unwrap()
    ));
    let cases = [
        ("com/x/A.java", ".", true),
        ("A.java", ".", true),
        ("com/x/A.java", "target/..", true),
        ("com/x/A.java", "./target/..", true),
        ("/abs/A.java", ".", false),
        ("com/x/A.java", "", false),
        ("com/x/A.java", "..", false),
        ("com/x/A.java", "target/../..", false),
        (
            "/workspace/target/classes/com/x/A.java",
            "/workspace/sub/../target/./classes/",
            true,
        ),
        (
            "/workspace/target/classes_extra/com/x/A.java",
            "/workspace/sub/../target/classes",
            false,
        ),
        ("/workspace/A.java", "/", true),
        ("workspace/A.java", "/", false),
        ("target/classes/A.java", "target/classes", true),
        ("target/classes", "target/classes", false),
    ];
    for (path, dir, expected) in cases {
        assert_eq!(
            path_under_dir(path, std::path::Path::new(dir)),
            expected,
            "path={path:?}, dir={dir:?}"
        );
    }
}

/// A compilation's `class_output_dir` exempts only files belonging to that
/// compilation, never a file belonging to a sibling compilation.
#[test]
fn file_not_on_source_path_isolates_class_output_dir_across_compilations() {
    use vlie_salsa::{Compilation, CompilationId, FileCompilations};

    let app_a = CompilationId {
        module: ":a".into(),
        name: "main".into(),
    };
    let app_b = CompilationId {
        module: ":b".into(),
        name: "main".into(),
    };
    let mut db = vlie_salsa::TestDb::new();
    let (_, sp_descriptor) = db.add_file_at(
        "/workspace/sourcepath/module-info.java",
        "module m {}",
        Language::Java,
    );
    let (in_a_out, in_a_out_id) = db.add_file_at(
        "/workspace/a/classes/com/x/InA.java",
        "package com.x; public class InA {}",
        Language::Java,
    );
    let (b_in_a_out, b_in_a_out_id) = db.add_file_at(
        "/workspace/a/classes/com/x/FromB.java",
        "package com.x; public class FromB {}",
        Language::Java,
    );
    db.seal_workspace();

    let entries = vec![SmolStr::new("/workspace/sourcepath")];
    let paths = vlie_salsa::SourcePaths::new(
        db.db(),
        BTreeMap::new(),
        Some(entries),
        [sp_descriptor].into_iter().collect(),
    );
    vlie_salsa::Db::set_source_paths(db.db_mut(), paths);

    let compilations = FileCompilations::new(
        db.db(),
        BTreeMap::from([(in_a_out_id, app_a.clone()), (b_in_a_out_id, app_b.clone())]),
        BTreeMap::from([
            (
                app_a,
                Compilation {
                    class_output_dir: vlie_salsa::ClassOutputDirectory::Present(PathBuf::from(
                        "/workspace/a/classes",
                    )),
                    ..Default::default()
                },
            ),
            (
                app_b,
                Compilation {
                    class_output_dir: vlie_salsa::ClassOutputDirectory::Present(PathBuf::from(
                        "/workspace/b/classes",
                    )),
                    ..Default::default()
                },
            ),
        ]),
    );
    vlie_salsa::Db::set_file_compilations(db.db_mut(), compilations);

    let count_j25047 = |file: SourceFile| {
        module_diagnostics(db.db(), file)
            .iter()
            .filter(|d| d.kind == DiagnosticKind::FileNotOnSourcePath)
            .count()
    };
    assert_eq!(count_j25047(in_a_out), 0, "file in its own output dir");
    assert_eq!(
        count_j25047(b_in_a_out),
        1,
        "file in another compilation's output dir must still report J25047"
    );
}

/// REQ-9422: mutating a compilation's `class_output_dir` in
/// `FileCompilations` invalidates `module_diagnostics` and toggles J25047.
#[test]
fn file_not_on_source_path_recomputes_when_class_output_dir_changes() {
    use salsa::Setter;
    use vlie_salsa::{Compilation, CompilationId, FileCompilations};

    let main = CompilationId {
        module: ":app".into(),
        name: "main".into(),
    };
    let mut db = vlie_salsa::TestDb::new();
    let (_, sp_descriptor) = db.add_file_at(
        "/workspace/sourcepath/module-info.java",
        "module m {}",
        Language::Java,
    );
    let (generated, generated_id) = db.add_file_at(
        "/workspace/target/classes/com/x/Generated.java",
        "package com.x; public class Generated {}",
        Language::Java,
    );
    db.seal_workspace();

    let entries = vec![SmolStr::new("/workspace/sourcepath")];
    let paths = vlie_salsa::SourcePaths::new(
        db.db(),
        BTreeMap::new(),
        Some(entries),
        [sp_descriptor].into_iter().collect(),
    );
    vlie_salsa::Db::set_source_paths(db.db_mut(), paths);

    let compilations = FileCompilations::new(
        db.db(),
        BTreeMap::from([(generated_id, main.clone())]),
        BTreeMap::from([(main.clone(), Compilation::default())]),
    );
    vlie_salsa::Db::set_file_compilations(db.db_mut(), compilations);

    let count_j25047 = |db: &vlie_salsa::TestDb| {
        module_diagnostics(db.db(), generated)
            .iter()
            .filter(|d| d.kind == DiagnosticKind::FileNotOnSourcePath)
            .count()
    };

    assert_eq!(
        count_j25047(&db),
        1,
        "without class_output_dir, file outside source path reports J25047"
    );

    compilations
        .set_compilations(db.db_mut())
        .to(BTreeMap::from([(
            main.clone(),
            Compilation {
                class_output_dir: vlie_salsa::ClassOutputDirectory::Present(PathBuf::from(
                    "/workspace/target/classes",
                )),
                ..Default::default()
            },
        )]));
    assert_eq!(
        count_j25047(&db),
        0,
        "setting class_output_dir covering the file clears J25047"
    );

    compilations
        .set_compilations(db.db_mut())
        .to(BTreeMap::from([(
            main,
            Compilation {
                class_output_dir: vlie_salsa::ClassOutputDirectory::Present(PathBuf::from(
                    "/workspace/other/classes",
                )),
                ..Default::default()
            },
        )]));
    assert_eq!(
        count_j25047(&db),
        1,
        "moving class_output_dir away restores J25047"
    );
}
