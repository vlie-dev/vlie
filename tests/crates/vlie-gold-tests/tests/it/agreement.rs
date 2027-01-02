// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::{TextRange, TextSize};
use vlie_core::Language;
use vlie_diagnostics::{CompilerKeyMap, Diagnostic, DiagnosticKind, Severity};
use vlie_fixtures::Verdict;
use vlie_gold::{GoldWriter, LocatedDiagnostic, compare_with_verdict};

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
    CompilerKeyMap::from_descriptors()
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
    let codes = keys().codes(KEY).unwrap().join(" or ");
    assert!(check(&rejected(), &[error("J08001", 3)]).is_empty());
    assert_eq!(
        check(&rejected(), &[]),
        [
            "javac rejects the fixture, and Vlie reports no error".to_string(),
            format!(
                "javac reports {KEY} on line 3, where Vlie reports no {codes} (it reports no error)"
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
            "javac reports {KEY} on line 3, where Vlie reports no {codes} (it reports J06001)"
        )]
    );
}

#[test]
fn rejected_source_path_keeps_compilation_errors_comparable() {
    let keys = CompilerKeyMap::from_descriptors();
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
    let codes = keys().codes(KEY).unwrap().join(" or ");
    let spanning = LocatedDiagnostic {
        start_line: 2,
        ..error("J08001", 3)
    };
    let recorded = format!("javac 25 reject h=00 {KEY}@2:5 {KEY}@3:5");
    assert_eq!(
        check(&recorded, &[spanning]),
        [format!(
            "javac reports {KEY} on line 2, where Vlie reports no {codes} (it reports no error)"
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
    let codes = keys().codes(KEY).unwrap().join(" or ");
    let recorded = format!("javac 25 reject h=00 {KEY}@3:5 {KEY}@4:5 {KEY}@5:5");
    let agreement = compare_with_verdict(
        &verdict(&recorded),
        &[error("J08001", 3)],
        &keys(),
        |d, codes| (codes.iter().any(|code| code == "J08001") && d.line == 4).then_some("REQ-2723"),
    );
    assert_eq!(agreement.withheld, [format!("{KEY}@4:5 REQ-2723")]);
    assert_eq!(
        agreement.disagreements,
        [format!(
            "javac reports {KEY} on line 5, where Vlie reports no {codes} (it reports no error)"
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

fn withheld(
    source: &str,
    (line, column): (usize, usize),
    code: &str,
    reported: Option<(DiagnosticKind, &str)>,
) -> Option<&'static str> {
    let gold = GoldWriter::try_new(source, "Fixture.java", Language::Java)
        .map_err(|e| e.message)
        .unwrap();
    let mut files = vec![Vec::new(); gold.files().len()];
    let last = files.len() - 1;
    if let Some((kind, text)) = reported {
        let start = gold.files()[last].content.find(text).unwrap();
        let start = TextSize::from(u32::try_from(start).unwrap());
        files[last].push(Diagnostic::new(
            kind,
            TextRange::at(start, TextSize::of(text)),
        ));
    }
    let recorded = format!("javac 25 reject h=00 compiler.err.any@{line}:{column}");
    let verdict = Verdict::parse(&recorded).unwrap();
    gold.withholding_requirement(&verdict.diagnostics[0], &[code.to_string()], &files)
}

#[test]
fn reachability_is_withheld_only_in_the_body_with_a_recovery_node() {
    let source = "class A {\n    void a() { int x = ; return; x = 1; }\n    \
                  void b() { return; b(); }\n}\n";
    assert_eq!(withheld(source, (2, 33), "J20001", None), Some("REQ-2723"));
    assert_eq!(withheld(source, (3, 24), "J20001", None), None);
    assert_eq!(withheld(source, (2, 33), "J08001", None), None);
}

#[test]
fn an_error_at_a_construct_without_its_operand_is_withheld() {
    let source = "class A {\n    Runnable a = A::;\n    Runnable b = A::c;\n}\n";
    assert_eq!(withheld(source, (2, 18), "J11012", None), Some("REQ-5352"));
    assert_eq!(withheld(source, (3, 18), "J11012", None), None);
    assert_eq!(withheld(source, (2, 18), "J01008", None), None);
}

#[test]
fn an_error_at_a_reported_name_is_withheld() {
    let source = "class A {\n    int a = b.c;\n}\n";
    let unresolved = Some((DiagnosticKind::UnresolvedName, "b"));
    assert_eq!(
        withheld(source, (2, 14), "J15031", unresolved),
        Some("REQ-5352")
    );
    assert_eq!(withheld(source, (2, 14), "J15031", None), None);
    let private = Some((DiagnosticKind::InaccessibleMember, "b"));
    assert_eq!(withheld(source, (2, 14), "J15031", private), None);
}

#[test]
fn an_error_of_a_descriptor_is_withheld_only_without_its_module() {
    let header = "// ===== file: module-info.java =====\n";
    let missing = format!("{header}import java.util.List;\n");
    let reported = Some((DiagnosticKind::UnresolvedImport, "List"));
    assert_eq!(
        withheld(&missing, (0, 0), "J04005", reported),
        Some("REQ-5352")
    );
    assert_eq!(
        withheld(&missing, (2, 1), "J25006", reported),
        Some("REQ-5352")
    );
    assert_eq!(withheld(&missing, (0, 0), "J04005", None), None);
    let open = format!("{header}open com.example\n");
    let reported = Some((DiagnosticKind::JUnexpectedInDeclaration, "com"));
    assert_eq!(
        withheld(&open, (0, 0), "J04005", reported),
        Some("REQ-5352")
    );

    let declared = format!("{header}module m {{\n    requires absent;\n}}\n");
    let reported = Some((DiagnosticKind::ModuleNotFound, "absent"));
    assert_eq!(withheld(&declared, (0, 0), "J04005", reported), None);
    assert_eq!(withheld(&declared, (2, 1), "J25006", reported), None);
}

#[test]
fn a_check_of_an_unresolved_type_is_withheld() {
    let missing = Some((DiagnosticKind::UnresolvedTypeRef, "Missing"));
    let class = "class A extends Missing implements Runnable {}\n";
    assert_eq!(withheld(class, (1, 1), "J13008", missing), Some("REQ-6846"));
    assert_eq!(withheld(class, (1, 1), "J13010", missing), Some("REQ-4759"));
    assert_eq!(withheld(class, (1, 1), "J13008", None), None);

    let other = "class T { void f(R r) { switch (r) { case B b -> {} } } }\n\
                 sealed interface R permits B, C {}\nfinal class B implements R {}\n\
                 final class C implements R {}\nsealed interface S permits Missing {}\n";
    assert_eq!(withheld(other, (1, 25), "J22002", missing), None);

    let sealed = "class T { void f(S s) { switch (s) { case A a -> {} } } }\n\
                  final class A implements S {}\nsealed interface S permits A, Missing {}\n";
    assert_eq!(
        withheld(sealed, (1, 25), "J22002", missing),
        Some("REQ-5053")
    );
    assert_eq!(withheld(sealed, (1, 25), "J22002", None), None);

    let nested = "class T { void f(S s, Runnable r) { switch (s) { default -> \
                  { switch (r) { case A a -> {} } } } } }\n\
                  final class A implements S {}\nsealed interface S permits A, Missing {}\n";
    assert_eq!(
        withheld(nested, (1, 37), "J22002", missing),
        Some("REQ-5053")
    );
    assert_eq!(withheld(nested, (1, 63), "J22002", missing), None);

    let call = "class A { void f() { try { g(); } catch (java.io.IOException e) {} } }\n";
    let unresolved = Some((DiagnosticKind::UnresolvedMethod, "g()"));
    assert_eq!(
        withheld(call, (1, 35), "J23003", unresolved),
        Some("REQ-5105")
    );
    assert_eq!(withheld(call, (1, 35), "J23003", None), None);
}

#[test]
fn a_documentation_reference_is_withheld_beside_an_unresolved_scope() {
    let import = "import p.Gone;\n/** {@link Gone} */\nclass A { q.R r; }\n";
    let unresolved = Some((DiagnosticKind::UnresolvedImport, "import p.Gone;"));
    assert_eq!(
        withheld(import, (2, 12), "J28023", unresolved),
        Some("REQ-9650")
    );
    assert_eq!(withheld(import, (2, 12), "J28023", None), None);
    let member = Some((DiagnosticKind::UnresolvedTypeRef, "R r"));
    assert_eq!(withheld(import, (2, 12), "J28023", member), None);
    let superclass = "/** {@link #run} */\nclass A extends Gone {}\n";
    let missing = Some((DiagnosticKind::UnresolvedTypeRef, "Gone"));
    assert_eq!(
        withheld(superclass, (1, 12), "J28023", missing),
        Some("REQ-9650")
    );
}

#[test]
fn a_module_dependent_error_is_withheld_when_a_module_is_unknown() {
    let first = "// ===== file: a/A.java =====\n// MODULE: :app\nclass A {}\n";
    let second = "// ===== file: b/A.java =====\n";
    let unknown = format!("{first}{second}class A {{}}\n");
    assert_eq!(withheld(&unknown, (5, 1), "J05001", None), Some("REQ-1112"));
    assert_eq!(withheld(&unknown, (5, 1), "J05002", None), Some("REQ-1112"));
    assert_eq!(withheld(&unknown, (5, 1), "J08001", None), None);
    let known = format!("{first}{second}// MODULE: :lib\nclass A {{}}\n");
    assert_eq!(withheld(&known, (6, 1), "J05001", None), None);
    let third = "// ===== file: c/C.java =====\nclass C {}\n";
    let clash = format!("{known}{third}");
    assert_eq!(withheld(&clash, (6, 1), "J05001", None), None);
}

#[test]
fn an_unresolved_name_is_withheld_under_an_incomplete_class_path() {
    let body = "class A { Missing a; }\n";
    let incomplete = format!("//! workspace-classpath: incomplete\n{body}");
    assert_eq!(
        withheld(&incomplete, (2, 11), "J06007", None),
        Some("REQ-1113")
    );
    assert_eq!(withheld(&incomplete, (2, 11), "J08001", None), None);
    assert_eq!(withheld(body, (1, 11), "J06007", None), None);
}

#[test]
fn an_error_outside_the_analyzed_files_is_not_withheld() {
    let source = "//! workspace-classpath: incomplete\n// ===== file: A.java =====\n\
                  class A { Missing a; }\n// ===== file: sourcepath/B.java =====\n\
                  class B { Missing b; }\n";
    assert_eq!(withheld(source, (3, 11), "J06007", None), Some("REQ-1113"));
    assert_eq!(withheld(source, (5, 11), "J06007", None), None);
}

#[test]
fn an_illegal_character_is_withheld_where_it_is_undecodable() {
    let source = "class A { int a = 1 \u{fffd}; }\n";
    let undecodable = Some((DiagnosticKind::IllegalCharForEncoding, "\u{fffd}"));
    assert_eq!(
        withheld(source, (1, 21), "J00001", undecodable),
        Some("REQ-4076")
    );
    assert_eq!(withheld(source, (1, 21), "J00001", None), None);
}
