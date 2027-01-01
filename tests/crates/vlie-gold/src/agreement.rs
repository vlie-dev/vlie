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

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "compiler.err.prob.found.req";

    fn verdict(line: &str) -> Verdict {
        Verdict::parse(line).expect("a well-formed verdict")
    }

    fn error(code: &'static str, line: usize) -> LocatedDiagnostic {
        LocatedDiagnostic {
            code,
            severity: Severity::Error,
            start_line: line,
            javac_line: line,
        }
    }

    fn keys() -> CompilerKeyMap {
        CompilerKeyMap::from_entries(&[("prob.found.req", &["J08001"])], &[], &[])
    }

    fn disagreements(
        verdict: &Verdict,
        reported: &[LocatedDiagnostic],
        keys: &CompilerKeyMap,
    ) -> Vec<String> {
        let agreement = compare_with_verdict(verdict, reported, keys, |_, _| None);
        assert!(agreement.withheld.is_empty(), "{agreement:?}");
        agreement.disagreements
    }

    fn check(recorded: &str, reported: &[LocatedDiagnostic]) -> Vec<String> {
        disagreements(&verdict(recorded), reported, &keys())
    }

    fn rejected() -> String {
        format!("javac 25 reject h=00 {KEY}@3:5")
    }

    #[test]
    fn an_accepted_fixture_fails_on_a_vlie_error() {
        let accepted = "javac 25 accept h=00";
        assert!(check(accepted, &[]).is_empty());
        let warning = LocatedDiagnostic {
            severity: Severity::Warning,
            ..error("J50002", 2)
        };
        assert!(check(accepted, &[warning]).is_empty());
        assert_eq!(
            check(accepted, &[error("J08001", 2)]),
            [
                "javac accepts the fixture, and Vlie reports J08001",
                "Vlie reports J08001 on line 2, where javac reports no error",
            ]
        );
    }

    #[test]
    fn a_rejected_fixture_fails_on_a_missed_or_extra_error_line() {
        assert!(check(&rejected(), &[error("J08001", 3)]).is_empty());
        assert_eq!(
            check(&rejected(), &[]),
            [
                "javac rejects the fixture, and Vlie reports no error".to_string(),
                format!(
                    "javac reports {KEY} on line 3, where Vlie reports no J08001 (it reports no error)"
                ),
            ]
        );
        assert_eq!(
            check(&rejected(), &[error("J08001", 3), error("J08001", 4)]),
            ["Vlie reports J08001 on line 4, where javac reports no error"]
        );
        assert_eq!(
            check(&rejected(), &[error("J06001", 3)]),
            [format!(
                "javac reports {KEY} on line 3, where Vlie reports no J08001 (it reports J06001)"
            )]
        );
    }

    #[test]
    fn rejected_source_path_keeps_compilation_errors_comparable() {
        let keys = CompilerKeyMap::from_entries(
            &[
                ("illegal.argument.for.option", &["J33010"]),
                (
                    "modulesourcepath.must.be.specified.with.dash.m.option",
                    &["J33011"],
                ),
                ("prob.found.req", &["J08001"]),
            ],
            &[],
            &[],
        );
        let rejected = verdict(
            "javac 27.0.1.1 reject h=00 compiler.err.illegal.argument.for.option@0:0 compiler.err.modulesourcepath.must.be.specified.with.dash.m.option@0:0",
        );
        let ide = [error("J33010", 0), error("J33011", 0), error("J08001", 7)];
        assert!(disagreements(&rejected, &ide, &keys).is_empty());
        assert!(!disagreements(&rejected, &ide[1..], &keys).is_empty());
        let with_source = verdict(
            "javac 27.0.1.1 reject h=00 compiler.err.illegal.argument.for.option@0:0 compiler.err.prob.found.req@3:5",
        );
        assert!(!disagreements(&with_source, &ide, &keys).is_empty());
    }

    #[test]
    fn a_warning_does_not_answer_a_recorded_error() {
        let warning = LocatedDiagnostic {
            severity: Severity::Warning,
            ..error("J08001", 3)
        };
        assert_eq!(check(&rejected(), &[warning]).len(), 2);
    }

    /// A diagnostic whose range starts above the position javac reports it at
    /// answers javac's line.
    #[test]
    fn the_recorded_javac_position_answers_javacs_line() {
        let spanning = LocatedDiagnostic {
            start_line: 2,
            ..error("J08001", 3)
        };
        assert!(check(&rejected(), &[spanning]).is_empty());
    }

    /// One diagnostic over two lines is one answer, even when javac reports
    /// its key on both.
    #[test]
    fn a_diagnostic_answers_one_line() {
        let spanning = LocatedDiagnostic {
            start_line: 2,
            ..error("J08001", 3)
        };
        let recorded = format!("javac 25 reject h=00 {KEY}@2:5 {KEY}@3:5");
        assert_eq!(
            check(&recorded, &[spanning]),
            [format!(
                "javac reports {KEY} on line 2, where Vlie reports no J08001 (it reports no error)"
            )]
        );
        assert!(check(&recorded, &[spanning, error("J08001", 2)]).is_empty());
    }

    #[test]
    fn an_unmapped_recorded_key_is_named_whatever_its_level() {
        for key in ["compiler.err.no.such.key", "compiler.warn.no.such.key"] {
            let recorded = format!("javac 25 accept h=00 {key}@1:1");
            assert_eq!(
                check(&recorded, &[]),
                [format!("no descriptor maps the recorded key {key}")]
            );
        }
    }

    /// Two recorded errors of one key on one line, narrowed to different
    /// codes, each need a code of their own.
    #[test]
    fn each_recorded_error_of_a_shared_key_is_checked_on_its_own() {
        let keys = CompilerKeyMap::from_descriptors();
        for (recorded, first, second) in [
            (
                "compiler.err.already.defined(-,kindname.method)@3:1 \
                 compiler.err.already.defined(-,kindname.variable)@3:9",
                "J05007",
                "J05006",
            ),
            (
                "compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@3:1 \
                 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@3:9",
                "J08001",
                "J08009",
            ),
        ] {
            let verdict = verdict(&format!("javac 25 reject h=00 {recorded}"));
            let one = disagreements(&verdict, &[error(first, 3)], &keys);
            assert_eq!(one.len(), 1, "{one:?}");
            let both = disagreements(&verdict, &[error(first, 3), error(second, 3)], &keys);
            assert!(both.is_empty(), "{both:?}");
        }
    }

    /// A withheld key is recorded with its requirement and disagrees with
    /// nothing, and any other compiler-only key of the fixture still does.
    #[test]
    fn a_withheld_key_is_recorded_and_another_still_fails() {
        let recorded = format!("javac 25 reject h=00 {KEY}@3:5 {KEY}@4:5 {KEY}@5:5");
        let agreement = compare_with_verdict(
            &verdict(&recorded),
            &[error("J08001", 3)],
            &keys(),
            |d, codes| (codes == ["J08001"] && d.line == 4).then_some("REQ-2723"),
        );
        assert_eq!(agreement.withheld, [format!("{KEY}@4:5 REQ-2723")]);
        assert_eq!(
            agreement.disagreements,
            [format!(
                "javac reports {KEY} on line 5, where Vlie reports no J08001 (it reports no error)"
            )]
        );
    }

    #[test]
    fn a_key_outside_the_comparison_disagrees_with_nothing() {
        let recorded = "javac 25 accept h=00 compiler.warn.incubating.modules@0:0";
        assert!(check(recorded, &[]).is_empty());
    }

    #[test]
    fn a_mapped_warning_needs_no_vlie_diagnostic() {
        let recorded = "javac 25 accept h=00 compiler.warn.prob.found.req@3:5";
        assert!(check(recorded, &[]).is_empty());
    }

    #[test]
    fn a_compilation_diagnostic_answers_line_0() {
        let recorded = format!("javac 25 reject h=00 {KEY}@0:0");
        assert!(check(&recorded, &[error("J08001", 0)]).is_empty());
        assert_eq!(check(&recorded, &[error("J08001", 1)]).len(), 2);
    }

    /// javac stops at an option it rejects before it reads a file. Another
    /// error without a position leaves the files compared, and so does a
    /// warning about an option.
    #[test]
    fn rejected_options_say_nothing_of_the_files() {
        let keys = CompilerKeyMap::from_descriptors();
        let in_file = error("J08001", 7);
        let check = |recorded: &str, reported: &[LocatedDiagnostic]| {
            disagreements(&verdict(recorded), reported, &keys)
        };
        let extra = ["Vlie reports J08001 on line 7, where javac reports no error"];

        let rejected = "javac 27 reject h=00 compiler.err.bad.name.for.option@0:0";
        assert!(check(rejected, &[error("J33017", 0), in_file]).is_empty());
        assert_eq!(check(rejected, &[in_file]).len(), 1);

        let later = "javac 27 reject h=00 compiler.err.add.exports.with.release@0:0";
        assert_eq!(check(later, &[error("J33019", 0), in_file]), extra);
        let warned = "javac 27 reject h=00 compiler.warn.addopens.ignored@0:0 \
                      compiler.err.add.exports.with.release@0:0";
        assert_eq!(check(warned, &[error("J33019", 0), in_file]), extra);
    }

    #[test]
    fn neither_position_on_javacs_line_is_a_disagreement() {
        let spanning = LocatedDiagnostic {
            start_line: 1,
            javac_line: 2,
            ..error("J08001", 3)
        };
        assert_eq!(check(&rejected(), &[spanning]).len(), 2);
    }
}
