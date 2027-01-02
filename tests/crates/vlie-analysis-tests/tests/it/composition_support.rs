// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A composition whose stages answer what a test gives them, so that one
//! rule of the composition is checked on findings no source has to produce.

use std::cell::RefCell;
use std::sync::Arc;

use rowan::{TextRange, TextSize};
use vlie_analysis::composition::{DIAGNOSTIC_STAGES, DiagnosticStage, collect_diagnostics};
use vlie_diagnostics::{Diagnostic, DiagnosticKind, DiagnosticReport};
use vlie_salsa::{AvailabilityLevel, Db, SourceFile, TestDb};

const STAGES: usize = DIAGNOSTIC_STAGES.len();

thread_local! {
    /// What each stage answers on this thread. A stage's query is a plain
    /// function, so it can't capture its answer.
    static ANSWERS: RefCell<[Vec<Diagnostic>; STAGES]> =
        const { RefCell::new([const { Vec::new() }; STAGES]) };
}

fn answer<const STAGE: usize>(_: &dyn Db, _: SourceFile) -> Arc<[Diagnostic]> {
    ANSWERS.with_borrow(|answers| answers[STAGE].as_slice().into())
}

/// The stages of the composition, each answering what [`ANSWERS`] holds.
fn stubbed_stages() -> [DiagnosticStage; STAGES] {
    let mut stages = DIAGNOSTIC_STAGES;
    stages[0].query = answer::<0>;
    stages[1].query = answer::<1>;
    stages[2].query = answer::<2>;
    stages[3].query = answer::<3>;
    stages[4].query = answer::<4>;
    stages[5].query = answer::<5>;
    stages[6].query = answer::<6>;
    stages[7].query = answer::<7>;
    stages
}

/// The report of `file` at `level` when the named stages find `findings` and
/// every other stage finds nothing.
pub(super) fn compose_at(
    db: &TestDb,
    file: SourceFile,
    level: AvailabilityLevel,
    findings: &[(&str, Vec<Diagnostic>)],
) -> DiagnosticReport {
    let mut answers = [const { Vec::new() }; STAGES];
    for (name, found) in findings {
        let stage = DIAGNOSTIC_STAGES
            .iter()
            .position(|stage| stage.name == *name)
            .unwrap_or_else(|| panic!("no stage is named {name}"));
        answers[stage].clone_from(found);
    }
    ANSWERS.set(answers);
    collect_diagnostics(db.db(), file, level, &stubbed_stages())
}

/// [`compose_at`] with every stage available, on the one Java file `source`.
pub(super) fn compose_java(source: &str, findings: &[(&str, Vec<Diagnostic>)]) -> DiagnosticReport {
    let (mut db, file) = TestDb::single_java(source);
    db.seal_workspace();
    compose_at(&db, file, AvailabilityLevel::FullSemantic, findings)
}

/// The first place `text` stands in `source`.
pub(super) fn range_of(source: &str, text: &str) -> TextRange {
    let start = source
        .find(text)
        .unwrap_or_else(|| panic!("{text:?} isn't in {source:?}"));
    TextRange::at(TextSize::try_from(start).unwrap(), TextSize::of(text))
}

pub(super) fn start_of(source: &str, text: &str) -> TextSize {
    range_of(source, text).start()
}

pub(super) fn finding(source: &str, kind: DiagnosticKind, text: &str) -> Diagnostic {
    Diagnostic::new(kind, range_of(source, text))
}

pub(super) fn finding_of(
    source: &str,
    kind: DiagnosticKind,
    text: &str,
    args: &[&str],
) -> Diagnostic {
    let args = args.iter().map(smol_str::SmolStr::new);
    Diagnostic::with_args(kind, range_of(source, text), args)
}

/// Each finding as `CODE@text`, in the order of the report.
pub(super) fn rendered(source: &str, diagnostics: &[Diagnostic]) -> Vec<String> {
    diagnostics
        .iter()
        .map(|d| format!("{}@{}", d.code(), &source[d.range]))
        .collect()
}
