// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Each phase's counted work and each check's executions on the counting
//! fixture, compared exactly with `tests/counting/counts.txt` (ADR-0406).
//!
//! A count has no noise, so a change that adds work to any phase fails here
//! until the expect file is regenerated, and the regenerated diff shows the
//! cost in review the way a gold diff shows behavior. Regenerate with
//! `UPDATE_EXPECT=1 cargo test --workspace --test counts`.
//!
//! The counters are process-wide, so this file holds a single test and runs
//! as its own binary. The fixture declares every type it uses, so the counts
//! don't depend on the JDK or Kotlin standard library a machine has.

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap fails the test"
)]

use vlie_test_support as _;

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use vlie_core::Language;
use vlie_diagnostics::DiagnosticKind;
use vlie_gold::layer::workspace_root;
use vlie_salsa::TestDb;

/// Every `.java` and `.kt` file under `dir`, sorted, so the files are interned
/// in the same order on every machine.
fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("reading {}: {e}", dir.display()))
        .map(|entry| entry.unwrap().path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            sources(&path, out);
        } else if matches!(
            path.extension().and_then(|e| e.to_str()),
            Some("java") | Some("kt")
        ) {
            out.push(path);
        }
    }
}

#[test]
fn counted_work_matches_the_expect_file() {
    let off = tracing::subscriber::with_default(
        tracing::subscriber::NoSubscriber::default(),
        counted_work,
    );
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::DEBUG)
        .with_writer(std::io::sink)
        .finish();
    let on = tracing::subscriber::with_default(subscriber, counted_work);
    assert_eq!(off, on, "logging changes counted work");
    let fixture = workspace_root().join("tests/counting");
    expect_test::expect_file![fixture.join("counts.txt")].assert_eq(&off);
    assert_kotlin_backtracking_is_cheap(&fixture);
}

/// The Kotlin parser discards less than 5% of its work (REQ-8127), counted as
/// the events of the speculative parses it takes back against all the events
/// it emits. A timer would measure the machine as well.
fn assert_kotlin_backtracking_is_cheap(fixture: &Path) {
    let mut paths = Vec::new();
    sources(fixture, &mut paths);
    paths.retain(|path| path.extension().is_some_and(|e| e == "kt"));
    let before = vlie_parser::counters::snapshot();
    for path in &paths {
        let text = std::fs::read_to_string(path).unwrap();
        vlie_parser::parse_kotlin(&text, vlie_parser::ParseMode::Full);
    }
    let work = vlie_runtime::counters::delta(&before, &vlie_parser::counters::snapshot());
    let value = |name: &str| work.iter().find(|c| c.name == name).unwrap().value;
    let (kept, discarded) = (value("parse_events"), value("events_discarded"));
    assert!(
        value("rollbacks") > 0,
        "no Kotlin source under {} makes the parser backtrack",
        fixture.display()
    );
    assert!(
        discarded * 20 < discarded + kept,
        "the Kotlin parser discarded {discarded} events and kept {kept}"
    );
}

fn counted_work() -> String {
    let fixture = workspace_root().join("tests/counting");
    let mut paths = Vec::new();
    sources(&fixture, &mut paths);
    assert!(!paths.is_empty(), "no sources under {}", fixture.display());

    let mut db = TestDb::new();
    let files: Vec<_> = paths
        .iter()
        .map(|path| {
            let text = std::fs::read_to_string(path).unwrap();
            let language = match path.extension().and_then(|e| e.to_str()) {
                Some("kt") => Language::Kotlin,
                _ => Language::Java,
            };
            let logical = path
                .strip_prefix(&fixture)
                .unwrap()
                .to_string_lossy()
                .replace(std::path::MAIN_SEPARATOR, "/");
            db.add_file_at(&logical, &text, language).0
        })
        .collect();
    db.seal_workspace();
    let java_files = files
        .iter()
        .filter(|file| file.language(db.db()) == Language::Java)
        .count() as u64;
    assert!(java_files > 0, "the fixture must exercise Java extensions");

    let work_before = vlie_analysis::counters::work_counts();
    let checks_before: Vec<u64> = DiagnosticKind::ALL
        .iter()
        .map(|&kind| vlie_runtime::counters::check_executions(kind))
        .collect();
    for &file in &files {
        vlie_analysis::all_diagnostics(db.db(), file);
    }
    let work = vlie_runtime::counters::delta(&work_before, &vlie_analysis::counters::work_counts());

    let mut out = String::new();
    writeln!(out, "# Work counted on tests/counting, as project totals.").unwrap();
    for count in &work {
        writeln!(out, "{} {} {}", count.phase.name(), count.name, count.value).unwrap();
    }
    writeln!(out, "# Check executions per diagnostic.").unwrap();
    for (&kind, &base) in DiagnosticKind::ALL.iter().zip(&checks_before) {
        let count = vlie_runtime::counters::check_executions(kind) - base;
        // The extension visitor reads one set of reports per Java file.
        // Fixed errors and configurable warnings share that single visit.
        if matches!(
            kind,
            DiagnosticKind::ExtensionFailed
                | DiagnosticKind::ExtensionError
                | DiagnosticKind::ExtensionWarning
        ) {
            assert_eq!(count, java_files, "{} executions", kind.code());
        }
        if count > 0 {
            writeln!(out, "check {} {count}", kind.code()).unwrap();
        }
    }

    out
}
