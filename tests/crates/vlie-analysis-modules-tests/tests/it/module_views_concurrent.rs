// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Files of different modules checked at once on snapshots of one database,
//! with calls and revisions cancelled meanwhile.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Barrier, mpsc};

use vlie_analysis_modules::module_graph::module_diagnostics;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_salsa::{CallCancellation, SourceFile, TestDb, VlieDatabase};

use crate::graphs::QueryLog;
use crate::project::Project;

const MODULES: usize = 8;

fn class_path(index: usize) -> String {
    format!("m{index}/p{index}/X.java")
}

/// Module `m<n>` requires `m<n-1>`, transitively for an odd `n`, and its one
/// class imports a class of `m<n-2>`.
fn chain(db: TestDb) -> Project {
    let mut files = Vec::new();
    for n in 0..MODULES {
        let transitive = if n % 2 == 1 { "transitive " } else { "" };
        let requires = match n {
            0 => String::new(),
            _ => format!("requires {transitive}m{};", n - 1),
        };
        let import = match n {
            0 | 1 => String::new(),
            _ => format!("import p{}.X;", n - 2),
        };
        files.push((
            format!("m{n}/module-info.java"),
            format!("module m{n} {{ {requires} exports p{n}; }}\n"),
        ));
        files.push((
            class_path(n),
            format!("package p{n};\n{import}\npublic class X {{}}\n"),
        ));
    }
    let files: Vec<_> = files
        .iter()
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .collect();
    Project::in_database(db, &files)
}

/// What the checks of `m<n>`'s class report: the import of `m<n-2>` is
/// unread unless `m<n-1>` carries it, as an odd one does.
fn expected(n: usize) -> Vec<String> {
    if n < 3 || n.is_multiple_of(2) {
        return Vec::new();
    }
    let far = n - 2;
    vec![format!(
        "{:?} p{far} m{n} m{far}",
        DiagnosticKind::PackageNotVisible
    )]
}

fn summary(diagnostics: &[Diagnostic]) -> Vec<String> {
    diagnostics
        .iter()
        .map(|d| format!("{:?} {}", d.kind, d.args.join(" ")))
        .collect()
}

fn check(db: &VlieDatabase, file: SourceFile) -> Vec<String> {
    summary(&module_diagnostics(db, file))
}

fn classes(project: &Project) -> Vec<SourceFile> {
    (0..MODULES).map(|n| project.file(&class_path(n))).collect()
}

/// Checks each of `files` on its own thread and snapshot, all started
/// together.
fn check_at_once(project: &Project, files: &[SourceFile]) -> Vec<Vec<String>> {
    let start = Barrier::new(files.len());
    std::thread::scope(|scope| {
        let threads: Vec<_> = files
            .iter()
            .map(|&file| {
                let (db, start) = (project.db.db().clone(), &start);
                scope.spawn(move || {
                    start.wait();
                    check(&db, file)
                })
            })
            .collect();
        threads
            .into_iter()
            .map(|thread| thread.join().unwrap())
            .collect()
    })
}

/// Each thread reads its own module's view, over one graph built once.
#[test]
fn distinct_views_read_at_once_report_their_own_modules() {
    let (db, log) = QueryLog::database();
    let mut project = chain(db);
    let files = classes(&project);
    let wanted: Vec<_> = (0..MODULES).map(expected).collect();
    let queries = ["module_graph", "projected_graph", "module_diagnostics"];
    assert_eq!(check_at_once(&project, &files), wanted, "cold");
    assert_eq!(log.runs(queries), [1, MODULES, MODULES]);
    assert_eq!(check_at_once(&project, &files), wanted, "warm");
    assert_eq!(log.runs(queries), [0, 0, 0]);

    // `m2` carries `m1` now, which only `m3` and those above it can see.
    let descriptor = project.file("m2/module-info.java");
    project.db.set_file_text(
        descriptor,
        "module m2 { requires transitive m1; exports p2; }\n",
    );
    let mut wanted = wanted;
    wanted[3].clear();
    assert_eq!(check_at_once(&project, &files), wanted, "after an edit");
    assert_eq!(log.runs(queries), [1, MODULES, MODULES - 2]);
}

/// A call cancelled inside its own projection stops there, the calls beside
/// it finish, and the next call computes what it left.
#[test]
fn a_cancelled_call_leaves_the_views_beside_it_intact() {
    const VICTIM: &str = "cancelled-view";
    let cancellation = Arc::new(CallCancellation::default());
    let reached = Arc::new(AtomicBool::new(false));
    let db = TestDb::with_event_hook({
        let (cancellation, reached) = (Arc::clone(&cancellation), Arc::clone(&reached));
        move |event| {
            if std::thread::current().name() == Some(VICTIM)
                && matches!(event.kind, salsa::EventKind::WillExecute { .. })
                && format!("{:?}", event.kind).contains("projected_graph")
            {
                reached.store(true, Ordering::Release);
                cancellation.cancel();
            }
        }
    });
    let project = chain(db);
    let files = classes(&project);
    let last = MODULES - 1;
    std::thread::scope(|scope| {
        let mut bound = project.db.db().clone();
        bound.set_call(Some(Arc::clone(&cancellation)));
        let file = files[last];
        let victim = std::thread::Builder::new()
            .name(VICTIM.to_string())
            .spawn_scoped(scope, move || {
                salsa::Cancelled::catch(std::panic::AssertUnwindSafe(|| check(&bound, file)))
            })
            .unwrap();
        let beside = check_at_once(&project, &files[..last]);
        assert_eq!(beside, (0..last).map(expected).collect::<Vec<_>>());
        let stopped = victim.join().unwrap();
        assert!(
            matches!(stopped, Err(salsa::Cancelled::Local)),
            "{stopped:?}"
        );
    });
    assert!(reached.load(Ordering::Acquire));
    assert_eq!(check(project.db.db(), files[last]), expected(last));
}

/// An edit interrupts the checks that read the revision before it, and the
/// checks after it read the edited descriptor.
#[test]
fn an_edit_interrupts_the_views_of_the_revision_before_it() {
    let mut project = chain(TestDb::new());
    let files = classes(&project);
    let (started, running) = mpsc::channel();
    std::thread::scope(|scope| {
        let readers: Vec<_> = files[3..6]
            .iter()
            .map(|&file| {
                let (db, started) = (project.db.db().clone(), started.clone());
                scope.spawn(move || {
                    let mut seen = Vec::new();
                    let stopped = salsa::Cancelled::catch(std::panic::AssertUnwindSafe(|| {
                        for round in 0_u64.. {
                            let found = check(&db, file);
                            if round == 0 {
                                seen = found;
                                started.send(()).unwrap();
                            } else {
                                assert_eq!(seen, found);
                            }
                        }
                    }));
                    (seen, stopped)
                })
            })
            .collect();
        for _ in &readers {
            running.recv().unwrap();
        }
        let descriptor = project.file("m2/module-info.java");
        project.db.set_file_text(descriptor, "module m2 {}\n");
        for (n, reader) in (3..6).zip(readers) {
            let (seen, stopped) = reader.join().unwrap();
            assert_eq!(seen, expected(n));
            assert!(matches!(stopped, Err(salsa::Cancelled::PendingWrite)));
        }
    });
    let after = check(project.db.db(), files[4]);
    let kept = format!(
        "{:?} X m2 p2 m4",
        DiagnosticKind::TypeNotVisibleAcrossModule
    );
    assert_eq!(after, [kept], "m3 still carries m2, which exports nothing");
}
