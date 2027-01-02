// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Whether Vlie's diagnostics on a fixture agree with the compiler verdict
//! the fixture records (REQ-9424), which needs no compiler.

use std::collections::BTreeSet;

use vlie_diagnostics::{CompilerKeyMap, DiagnosticKind, JavacStage, Severity};
use vlie_fixtures::{Verdict, VerdictDiagnostic};

/// One Vlie diagnostic placed in the whole fixture.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct LocatedDiagnostic {
    /// The diagnostic code, such as `J08001`.
    pub code: &'static str,
    /// The diagnostic's default level.
    pub severity: Severity,
    /// The one-based fixture line its range starts on, or 0 for a diagnostic
    /// of the compilation, which no file holds.
    pub start_line: usize,
    /// The one-based fixture line of the position it records as javac's,
    /// which is its start line unless it records another.
    pub javac_line: usize,
}

/// How Vlie's diagnostics compare with a recorded verdict.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Agreement {
    /// Each way they disagree, one sentence each.
    pub disagreements: Vec<String>,
    /// Each recorded error no Vlie Error answers because a requirement
    /// withholds it, written `<key>@<line>:<column> <requirement>`.
    pub withheld: Vec<String>,
}

impl LocatedDiagnostic {
    fn is_on(&self, line: usize) -> bool {
        self.start_line == line || self.javac_line == line
    }
}

/// Compares `reported` with `verdict`. A Vlie Error answers the recorded
/// errors of one line: the line of its javac position when javac reports one
/// of its keys there, and the line its range starts on otherwise. They
/// disagree on:
///
/// - a recorded key that no descriptor maps (REQ-9428) and that isn't
///   outside the comparison;
/// - an accepted fixture with a Vlie Error, or a rejected one without;
/// - a recorded error key with no Vlie Error of a code it maps to on its
///   line, unless `withholding` names the requirement that withholds the
///   codes, given last, at the recorded position (REQ-5351);
/// - a Vlie Error on a line with no recorded error, except one in a file
///   when javac rejected its options: it stops before it reads a file, so
///   its silence there says nothing, while Vlie still analyzes the files.
pub fn compare_with_verdict(
    verdict: &Verdict,
    reported: &[LocatedDiagnostic],
    keys: &CompilerKeyMap,
    withholding: impl Fn(&VerdictDiagnostic, &[String]) -> Option<&'static str>,
) -> Agreement {
    let errors: Vec<&LocatedDiagnostic> = reported
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .collect();
    let codes_of = |d: &VerdictDiagnostic| {
        keys.codes_narrowed(&d.key, d.fragment.as_deref(), d.kind.as_deref())
    };
    let recorded_on = |line: usize, code: &str| {
        verdict.diagnostics.iter().any(|d| {
            d.line == line
                && d.key.starts_with("compiler.err.")
                && codes_of(d).is_some_and(|codes| codes.iter().any(|c| c == code))
        })
    };
    let read_no_file = verdict
        .diagnostics
        .iter()
        .any(|d| d.key.starts_with("compiler.err.") && codes_of(d).is_some_and(rejects_options));
    // The line each error answers.
    let answered: Vec<usize> = errors
        .iter()
        .map(|d| match recorded_on(d.javac_line, d.code) {
            true => d.javac_line,
            false => d.start_line,
        })
        .collect();
    let mut unmapped = BTreeSet::new();
    let mut missed = BTreeSet::new();
    let mut withheld = Vec::new();
    let mut error_lines = BTreeSet::new();
    for diagnostic in &verdict.diagnostics {
        if CompilerKeyMap::outside_comparison(&diagnostic.key).is_some() {
            continue;
        }
        let is_error = diagnostic.key.starts_with("compiler.err.");
        if is_error {
            error_lines.insert(diagnostic.line);
        }
        let Some(codes) = codes_of(diagnostic) else {
            unmapped.insert(diagnostic.key.as_str());
            continue;
        };
        // Each recorded error is checked against its own codes, because two
        // of one key on one line can narrow to different codes.
        let line = diagnostic.line;
        if is_error
            && !errors
                .iter()
                .zip(&answered)
                .any(|(d, &answers)| answers == line && codes.iter().any(|c| c == d.code))
        {
            if let Some(requirement) = withholding(diagnostic, codes) {
                withheld.push(format!(
                    "{}@{line}:{} {requirement}",
                    diagnostic.key, diagnostic.column
                ));
                continue;
            }
            let there: BTreeSet<&str> = errors
                .iter()
                .zip(&answered)
                .filter(|(_, answers)| **answers == line)
                .map(|(d, _)| d.code)
                .collect();
            let there = if there.is_empty() {
                "no error".to_string()
            } else {
                join(there, ", ")
            };
            missed.insert((
                line,
                format!(
                    "javac reports {} on line {line}, where Vlie reports no {} (it reports {there})",
                    diagnostic.key,
                    join(codes.iter().map(String::as_str), " or "),
                ),
            ));
        }
    }
    let mut problems: Vec<String> = unmapped
        .into_iter()
        .map(|key| format!("no descriptor maps the recorded key {key}"))
        .collect();
    if verdict.accepts && !errors.is_empty() {
        let codes: BTreeSet<&str> = errors.iter().map(|d| d.code).collect();
        problems.push(format!(
            "javac accepts the fixture, and Vlie reports {}",
            join(codes, ", ")
        ));
    } else if !verdict.accepts && errors.is_empty() && (withheld.is_empty() || !missed.is_empty()) {
        // Errors that are all withheld leave a rejected fixture without one.
        problems.push("javac rejects the fixture, and Vlie reports no error".to_string());
    }
    problems.extend(missed.into_iter().map(|(_, message)| message));
    for diagnostic in errors {
        if read_no_file && diagnostic.start_line != 0 {
            continue;
        }
        if !error_lines.iter().any(|&line| diagnostic.is_on(line)) {
            problems.push(format!(
                "Vlie reports {} on line {}, where javac reports no error",
                diagnostic.code, diagnostic.start_line
            ));
        }
    }
    Agreement {
        disagreements: problems,
        withheld,
    }
}

/// Whether `codes`, which a recorded error maps to, are ones javac reports
/// while it validates its options.
fn rejects_options(codes: &[String]) -> bool {
    codes.iter().any(|code| {
        DiagnosticKind::from_code(code)
            .is_some_and(|kind| kind.javac_stage() == Some(JavacStage::Options))
    })
}

fn join<'a>(words: impl IntoIterator<Item = &'a str>, separator: &str) -> String {
    words.into_iter().collect::<Vec<_>>().join(separator)
}
