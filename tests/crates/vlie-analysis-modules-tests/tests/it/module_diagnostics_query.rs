// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! When the tracked query `module_diagnostics` runs again, and what its memo
//! holds.

use std::sync::Arc;

use parking_lot::Mutex;
use vlie_analysis_modules::module_graph::set_memo_capacity;
use vlie_diagnostics::DiagnosticKind::{
    ExportedApiTypeNotExported, ImportModuleNotFound, InaccessibleType, ModuleInfoNotAtModuleRoot,
    ModuleNotFound, PackageNotVisible, ServiceImplementationConstructorNotPublic,
    ServiceImplementationNotPublic, ServiceIsEnum,
};
use vlie_salsa::TestDb;

use crate::archives::Archives;
use crate::project::{DiagnosticProject as _, Expected, Project};

/// The executions of `module_diagnostics` while `run` runs.
fn executions(logs: &Arc<Mutex<Option<Vec<String>>>>, run: impl FnOnce()) -> usize {
    *logs.lock() = Some(Vec::new());
    run();
    let log = logs.lock().take().unwrap_or_default();
    log.iter()
        .filter(|line| line.contains("WillExecute") && line.contains("module_diagnostics("))
        .count()
}

const FILES: &[(&str, &str)] = &[
    ("m/module-info.java", "module m { requires n; }"),
    ("m/p/C.java", "package p; class C { x.T t; }"),
    ("m/p/D.java", "package p; class D { }"),
    ("n/module-info.java", "module n { exports x; }"),
    ("n/x/T.java", "package x; public class T { }"),
];

fn logged() -> (Project, Arc<Mutex<Option<Vec<String>>>>) {
    let logs = Arc::new(Mutex::new(None));
    let project = Project::in_database(TestDb::with_logs(Arc::clone(&logs)), FILES);
    (project, logs)
}

#[test]
fn an_edit_of_a_descriptor_is_read_by_the_files_of_its_module() {
    let (mut project, _) = logged();
    project.expect("required", "m/p/C.java", &[]);
    project.expect("exists", "m/module-info.java", &[]);

    project.edit("m/module-info.java", "module m { }");
    project.expect(
        "no longer read",
        "m/p/C.java",
        &[(PackageNotVisible, "⟦x.T⟧", &["x", "m", "n"])],
    );

    project.edit("m/module-info.java", "module m { requires n; }");
    project.expect("required again", "m/p/C.java", &[]);

    project.edit("n/module-info.java", "module other { exports x; }");
    project.expect(
        "renamed",
        "m/module-info.java",
        &[(ModuleNotFound, "⟦requires n;⟧", &["n"])],
    );
}

#[test]
fn a_file_is_checked_again_only_when_something_it_reads_changes() {
    let (mut project, logs) = logged();
    let all = |project: &Project| {
        for (path, _) in FILES {
            project.module_diagnostics(path);
        }
    };
    assert_eq!(executions(&logs, || all(&project)), FILES.len(), "at first");
    assert_eq!(executions(&logs, || all(&project)), 0, "unchanged");

    // A comment in a descriptor leaves the graph as it was, so only the
    // descriptor itself is checked again.
    project.edit("n/module-info.java", "module n { /* x */ exports x; }");
    assert_eq!(executions(&logs, || all(&project)), 1, "a comment");

    // Nothing else reads the body of `D`.
    project.edit("m/p/D.java", "package p; class D { int i; }");
    let others = || {
        for path in ["m/module-info.java", "n/module-info.java", "n/x/T.java"] {
            project.module_diagnostics(path);
        }
    };
    assert_eq!(executions(&logs, others), 0, "another file");
}

/// A descriptor reads the declaration of each implementation it names, and
/// not what its methods do.
#[test]
fn a_descriptor_follows_the_declaration_of_an_implementation() {
    let logs = Arc::new(Mutex::new(None));
    let class = |text: &str| format!("package q; {text}");
    let mut project = Project::in_database(
        TestDb::with_logs(Arc::clone(&logs)),
        &[
            (
                "m/module-info.java",
                "module m { exports p; provides p.S with q.I; }",
            ),
            ("m/p/S.java", "package p; public interface S {}"),
            (
                "m/q/I.java",
                &class("public class I implements p.S { public I() {} void f() {} }"),
            ),
        ],
    );
    let fault = |kind| vec![(kind, "⟦q.I⟧", &["q.I"] as &[&str])];
    let edits: &[(&str, &str, usize, Vec<Expected<'_>>)] = &[
        ("at first", "", 1, Vec::new()),
        (
            "the body of a method",
            "public class I implements p.S { public I() {} void f() { int x = 1; } }",
            0,
            Vec::new(),
        ),
        (
            "the access of its constructor",
            "public class I implements p.S { private I() {} void f() { int x = 1; } }",
            1,
            fault(ServiceImplementationConstructorNotPublic),
        ),
        (
            "its own access",
            "class I implements p.S { private I() {} void f() { int x = 1; } }",
            1,
            fault(ServiceImplementationNotPublic),
        ),
    ];
    for (edit, text, expected_runs, expected) in edits {
        if !text.is_empty() {
            project.edit("m/q/I.java", &class(text));
        }
        let runs = executions(&logs, || {
            project.module_diagnostics("m/module-info.java");
        });
        assert_eq!(runs, *expected_runs, "{edit}");
        project.expect(edit, "m/module-info.java", expected);
    }
}

/// The same holds of the service a `uses` names.
#[test]
fn a_descriptor_follows_the_declaration_of_a_service() {
    let logs = Arc::new(Mutex::new(None));
    let mut project = Project::in_database(
        TestDb::with_logs(Arc::clone(&logs)),
        &[
            ("m/module-info.java", "module m { uses p.S; }"),
            ("m/p/S.java", "package p; public class S { void f() {} }"),
        ],
    );
    let edits: &[(&str, usize, &[Expected<'_>])] = &[
        ("package p; public class S { void f() {} }", 1, &[]),
        (
            "package p; public class S { void f() { int x = 1; } }",
            0,
            &[],
        ),
        (
            "package p; public enum S { A }",
            1,
            &[(ServiceIsEnum, "⟦p.S⟧", &["p.S"])],
        ),
        (
            "package p; class S { }",
            1,
            &[(InaccessibleType, "⟦p.S⟧", &["S", "package-private"])],
        ),
        ("package p; public interface S { }", 1, &[]),
    ];
    for (text, expected_runs, expected) in edits {
        project.edit("m/p/S.java", text);
        let runs = executions(&logs, || {
            project.module_diagnostics("m/module-info.java");
        });
        assert_eq!(runs, *expected_runs, "{text}");
        project.expect(text, "m/module-info.java", expected);
    }
}

/// Each build fact a check reads is an input of its query.
#[test]
fn a_change_of_a_build_fact_is_read_by_the_checks() {
    let mut project = Project::new(&[
        (
            "m/module-info.java",
            "module m { exports p; requires java.sql; requires lib; }",
        ),
        ("m/p/C.java", "package p; public class C { public q.Q f; }"),
        ("m/q/Q.java", "package q; public class Q { }"),
        ("App.java", "import module no.such; class App { }"),
    ]);
    let descriptor = "m/module-info.java";
    let lost: &[Expected<'_>] = &[(ModuleNotFound, "⟦requires lib;⟧", &["lib"])];
    project.expect("no archive", descriptor, lost);
    project = project.with_archives(Archives::new().standard_jdk().jar("lib.jar", None, &[]));
    project.expect("the class path", descriptor, &[]);

    project.expect("no lint", "m/p/C.java", &[]);
    project = project.javac(&["-Xlint:exports"]);
    project.expect(
        "the options",
        "m/p/C.java",
        &[(
            ExportedApiTypeNotExported,
            "q⟦.Q⟧",
            &["class", "q.Q", "module 'm'"],
        )],
    );

    project = project.java(24);
    project.expect("Java 24", "App.java", &[]);
    project = project.java(25);
    project.expect(
        "the release",
        "App.java",
        &[(
            ImportModuleNotFound,
            "⟦import module no.such;⟧",
            &["no.such"],
        )],
    );

    let placed = [
        (descriptor, "other"),
        ("m/p/C.java", "other"),
        ("m/q/Q.java", "other"),
    ];
    project = project.on_module_source_path(&placed);
    project.expect(
        "a directory it is not in",
        descriptor,
        &[(ModuleInfoNotAtModuleRoot, "⟦module⟧ m", &["other"])],
    );
    project = project.on_module_source_path(&placed.map(|(path, _)| (path, "m")));
    project.expect("its own directory", descriptor, &[]);
}

/// Past the capacity the least recently read file is checked again, with the
/// same result.
#[test]
fn the_memo_holds_the_files_last_read() {
    let (mut project, logs) = logged();
    set_memo_capacity(project.db.db_mut(), 1);
    let first = project.module_diagnostics("m/p/C.java");
    project.module_diagnostics("m/p/D.java");
    // A new revision is when Salsa drops what is over the capacity.
    project.edit("m/p/D.java", "package p; class D { }  ");
    let mut again = None;
    let runs = executions(&logs, || {
        again = Some(project.module_diagnostics("m/p/C.java"));
    });
    assert_eq!(runs, 1, "evicted");
    assert_eq!(again.as_deref(), Some(&*first));
}
