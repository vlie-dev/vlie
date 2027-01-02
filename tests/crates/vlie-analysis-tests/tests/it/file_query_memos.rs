// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! When the semantic and the HIR query of a file run again, and how long
//! their memos are kept.

use std::sync::Arc;

use parking_lot::Mutex;
use salsa::plumbing::AsId as _;
use vlie_analysis::{hir_diagnostics, semantic_diagnostics, set_memo_capacity};
use vlie_core::{Language, MemoBudget};
use vlie_diagnostics::DiagnosticKind;
use vlie_salsa::{SourceFile, TestDb};

type Logs = Arc<Mutex<Option<Vec<String>>>>;

/// The codes of the two queries of `file`, each in the order it reports.
fn codes(db: &TestDb, file: SourceFile) -> [Vec<&'static str>; 2] {
    let codes = |found: &[vlie_diagnostics::Diagnostic]| found.iter().map(|d| d.code()).collect();
    [
        codes(&semantic_diagnostics(db.db(), file)),
        codes(&hir_diagnostics(db.db(), file)),
    ]
}

/// Whether the semantic and the HIR query of `file` ran while `work` did.
fn ran(logs: &Logs, file: SourceFile, work: impl FnOnce()) -> [bool; 2] {
    *logs.lock() = Some(Vec::new());
    work();
    let lines = logs.lock().take().unwrap();
    ["semantic_diagnostics", "hir_diagnostics"].map(|query| {
        let key = format!("{query}({:?})", file.as_id());
        lines
            .iter()
            .any(|line| line.contains("WillExecute") && line.contains(&key))
    })
}

/// Each query follows an edit of its own file and of a declaration the file
/// reads, and keeps its answer over an edit of a body elsewhere.
#[test]
fn a_file_is_checked_again_when_what_it_reads_changes() {
    for (language, library, body, declaration, user, edited, found) in [
        (
            Language::Java,
            "class Base { void m() { int a = 1; } }",
            "class Base { void m() { int a = 2; } }",
            "final class Base { void m() { int a = 2; } }",
            "class Use extends Base { void f(Base b) { b.m(); } }",
            "class Use extends Base { void f(Base b) { b.m(); b.m(); } }",
            "J13011",
        ),
        (
            Language::Kotlin,
            "open class Base { fun m() { val a = 1 } }",
            "open class Base { fun m() { val a = 2 } }",
            "class Base { fun m() { val a = 2 } }",
            "class Use : Base() { fun f(b: Base) { b.m() } }",
            "class Use : Base() { fun f(b: Base) { b.m(); b.m() } }",
            "K13016",
        ),
    ] {
        let logs = Logs::default();
        let mut db = TestDb::with_logs(logs.clone());
        let base = db.add_file_lang(library, language).0;
        let file = db.add_file_lang(user, language).0;
        db.seal_workspace();
        assert_eq!(codes(&db, file), [[""; 0]; 2], "{language:?}");

        db.set_file_text(base, body);
        let again = ran(&logs, file, || {
            codes(&db, file);
        });
        assert_eq!(again, [false, false], "{language:?}: a body elsewhere");

        db.set_file_text(file, edited);
        let again = ran(&logs, file, || {
            codes(&db, file);
        });
        assert_eq!(again, [true, true], "{language:?}: its own text");

        db.set_file_text(base, declaration);
        let again = ran(&logs, file, || {
            assert_eq!(codes(&db, file)[0], [found], "{language:?}");
        });
        assert!(again[0], "{language:?}: a declaration it reads");
    }
}

/// The HIR query follows a declaration that decides what a name in a body
/// means: a nested class reads `size` from its superclass, and where that has
/// none, from an outer instance it doesn't have.
#[test]
fn a_bodys_checks_follow_a_declaration_elsewhere() {
    let logs = Logs::default();
    let mut db = TestDb::with_logs(logs.clone());
    let declaring = "open class Base { val size: Int = 1 }";
    let library = db.add_kotlin(declaring).0;
    let user = "class Outer(val size: Int) { class In : Base() { fun f(): Int { return size } } }";
    let file = db.add_kotlin(user).0;
    db.seal_workspace();
    assert_eq!(codes(&db, file)[1], [""; 0]);
    for (text, found) in [
        (
            "open class Base",
            &[DiagnosticKind::KInaccessibleOuterClassReceiver.code()][..],
        ),
        (declaring, &[]),
    ] {
        db.set_file_text(library, text);
        let again = ran(&logs, file, || {
            assert_eq!(codes(&db, file)[1], found, "{text}");
        });
        assert!(again[1], "{text}");
    }
}

/// The soft flush keeps one memo of each query, a pool at the declared
/// size leaves them as they are, and a restore gives a flushed database its
/// declared sizes back.
#[test]
fn a_budget_decides_how_many_files_stay_checked() {
    const FILES: usize = 12;
    let pool = MemoBudget::Pool {
        threads: 1,
        scale: 1,
    };
    let restore = MemoBudget::Restore {
        threads: 1,
        scale: 1,
    };
    for (budgets, kept) in [
        (&[][..], FILES),
        (&[pool], FILES),
        (&[MemoBudget::Flush], 1),
        (&[MemoBudget::Flush, pool], 1),
        (&[MemoBudget::Flush, restore], FILES),
    ] {
        let logs = Logs::default();
        let mut db = TestDb::with_logs(logs.clone());
        let files: Vec<SourceFile> = (0..FILES)
            .map(|at| db.add_java(&format!("class C{at} {{ void m() {{}} }}")).0)
            .collect();
        db.seal_workspace();
        for &budget in budgets {
            set_memo_capacity(db.db_mut(), budget);
        }
        for &file in &files {
            codes(&db, file);
        }
        db.db_mut().gc_sweep();
        // The latest file first, so that reading one evicts none still to
        // be read.
        let again: Vec<[bool; 2]> = files
            .iter()
            .rev()
            .map(|&file| {
                ran(&logs, file, || {
                    codes(&db, file);
                })
            })
            .collect();
        for query in [0, 1] {
            let held = again.iter().filter(|ran| !ran[query]).count();
            assert_eq!(held, kept, "{budgets:?}, query {query}");
        }
    }
}
