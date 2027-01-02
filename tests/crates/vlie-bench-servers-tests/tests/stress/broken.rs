// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};
use vlie_bench_harness::{
    facts::positions::{Expected, Site},
    facts::schema::Pos,
    outcome::Outcome,
};
use vlie_bench_servers::servers::scenarios::stress::broken::{
    Break, Case, broken, broken_copy, error_at_or_after, first_method_close, is_method_header,
};
use vlie_bench_servers::servers::{catalog, scenarios::stress::position_of};
use vlie_bench_servers_tests::{Fixture, Outcomes};

use crate::peer::*;

const SOURCE: &str = "package p;\n\
    // a { brace in a comment\n\
    class A {\n\
    \x20   String s = \"{\";\n\
    \x20   int f(int x) {\n\
    \x20       if (x > 0) { return 1; }\n\
    \x20       return x;\n\
    \x20   }\n\
    \x20   void g() {\n\
    \x20       int y = 2;\n\
    \x20       s.length();\n\
    \x20   }\n\
    }\n";

fn member() -> usize {
    SOURCE.find("length").unwrap()
}

#[test]
fn the_brace_copy_drops_the_first_method_s_closing_brace() {
    let (copy, line) = broken(SOURCE, Break::Brace, member()).unwrap();
    // The brace is on line 7; the token before it ends line 6, where a
    // parser expecting the brace reports.
    assert_eq!(line, 6);
    assert_eq!(copy.lines().nth(7), Some("    "));
    assert_eq!(copy.len(), SOURCE.len() - 1);
    assert_eq!(copy.matches('}').count() + 1, SOURCE.matches('}').count());
}

/// The token before the brace may end in a character of several bytes.
#[test]
fn a_brace_after_a_non_ascii_comment_is_removed() {
    let text = "class A {\n    void f() {\n        g(); // caf\u{e9}\n    }\n    int m;\n}\n";
    let (copy, line) = broken(text, Break::Brace, text.find("m;").unwrap()).unwrap();
    assert_eq!(line, 2);
    assert_eq!(copy.lines().nth(3), Some("    "));
}

#[test]
fn the_semicolon_copy_drops_the_last_statement_s_semicolon_before_the_member() {
    let (copy, line) = broken(SOURCE, Break::Semicolon, member()).unwrap();
    assert_eq!(line, 9);
    assert_eq!(copy.lines().nth(9), Some("        int y = 2"));
}

/// A copy breaks the file only before the member, so the member's answer
/// depends on the recovery from it.
#[test]
fn no_copy_is_made_without_a_break_on_a_line_before_the_member() {
    let one_line = "class A { void f() { a(); b.c(); } }\n";
    let at = one_line.find("c()").unwrap();
    assert_eq!(broken(one_line, Break::Brace, at), None);
    assert_eq!(broken(one_line, Break::Semicolon, at), None);
    let field_only = "class A {\n    int x;\n    int y;\n}\n";
    let at = field_only.find('y').unwrap();
    assert_eq!(broken(field_only, Break::Brace, at), None);
    assert_eq!(broken(field_only, Break::Semicolon, at), None);
    // Before the first method's end, there is nothing to break ahead of.
    assert_eq!(
        broken(SOURCE, Break::Brace, SOURCE.find("x > 0").unwrap()),
        None
    );
}

#[test]
fn the_first_method_s_end_is_found_past_types_fields_and_initializers() {
    for (text, line) in [
        (
            "class A {\n  class B {\n    int x;\n  }\n  void f() {\n  }\n}\n",
            Some(5),
        ),
        (
            "class A {\n  static {\n  }\n  Object o = new Object() {\n  };\n  A() {\n  }\n}\n",
            Some(6),
        ),
        (
            "class A {\n  @S(value = \"x\")\n  void f() {\n  }\n  void g() {\n  }\n}\n",
            Some(3),
        ),
        (
            "class A {\n  String s = \"\"\"\n      f() {\n      \"\"\";\n  void f() {\n  }\n}\n",
            Some(5),
        ),
        (
            "class A {\n  char c = '{'; /* void g() { */\n  void f() {\n    a(\"\\\"}\");\n  }\n}\n",
            Some(4),
        ),
        ("class A {\n  int x;\n}\n", None),
        ("interface I {\n  void f();\n}\n", None),
        ("class A {\n  void f() {\n", None),
        ("class A {\n  /* void f() {\n  }\n}\n", None),
    ] {
        let found = first_method_close(text).map(|at| position_of(text, at).0);
        assert_eq!(found, line, "{text:?}");
    }
}

#[test]
fn a_method_header_has_parentheses_and_declares_no_type_or_value() {
    for (header, method) in [
        (" void f() ", true),
        (" A() ", true),
        (" @Override public void run() throws X ", true),
        (" @Test(expected = X.class) void f() ", true),
        (" @a.b.C ( value = d(1) , of = new E() ) void f() ", true),
        (" @A @B void f(@C(x = 1) int p) ", true),
        (r#" @A("(") void f() "#, true),
        (r#" @A(")") void f() "#, true),
        (" @interface T ", false),
        (" class B ", false),
        (" record R(int a) ", false),
        (" Runnable r = () -> ", false),
        (" Object o = new Object() ", false),
        (" @A(x = 1) static ", false),
        (" @A( ", false),
        ("", false),
    ] {
        assert_eq!(is_method_header(header), method, "{header:?}");
    }
}

#[test]
fn a_missing_brace_passes_on_an_error_ending_at_or_after_its_line() {
    let at = |start: u32, end: u32, severity: u32| {
        json!([{"severity": severity, "range": {"start": {"line": start, "character": 0},
            "end": {"line": end, "character": 1}}}])
    };
    for (answer, passes) in [
        (at(12, 12, 1), true),
        (at(7, 7, 1), true),
        (at(3, 7, 1), true),
        (at(3, 6, 1), false),
        (at(12, 12, 2), false),
        (json!({"items": at(8, 8, 1)}), true),
        (json!({"diagnostics": at(8, 8, 1)}), true),
        (json!({"kind": "unchanged"}), false),
        (Value::Null, false),
    ] {
        assert_eq!(error_at_or_after(&answer, 7), passes, "{answer}");
    }
}

fn case(fixture: &Fixture, member: usize) -> Case {
    Case {
        file: fixture.dir.path().join("A.java"),
        text: SOURCE.to_string(),
        symbols: Expected::Symbols(vec!["A".to_string()]),
        member: Site {
            file: fixture.dir.path().join("A.java"),
            position: position_of(SOURCE, member),
            expected: Expected::Label("length".to_string()),
        },
    }
}

fn by_figure(
    session: &vlie_bench_servers::servers::session::Session<'_>,
) -> Vec<(String, Outcome)> {
    session
        .results()
        .iter()
        .flat_map(|r| r.outcomes.0.keys().map(|o| (r.figure.clone(), *o)))
        .collect()
}

fn named(kind: &str, outcomes: [Outcome; 3]) -> Vec<(String, Outcome)> {
    ["symbols", "completion", "diagnostics"]
        .iter()
        .zip(outcomes)
        .map(|(figure, outcome)| (format!("{figure}, {kind}"), outcome))
        .collect()
}

/// REQ-3965: the copy is a new document beside the file, and each request
/// about it is its own figure.
#[test]
fn a_broken_copy_is_opened_beside_its_file_and_judged_on_three_figures() {
    for (kind, name, suffix, line) in [
        (Break::Brace, "missing brace", "ABrace.java", 6),
        (Break::Semicolon, "missing semicolon", "ASemicolon.java", 9),
    ] {
        let fixture = Fixture::new(&[("A.java", SOURCE)], &[]);
        let capabilities = json!({"documentSymbolProvider": true,
            "completionProvider": {}, "diagnosticProvider": {}});
        let suffix = suffix.replace('A', "AVlieBench");
        let (mut session, seen) = scripted(&fixture, capabilities, move |m| {
            Some(match m["method"].as_str() {
                Some("textDocument/documentSymbol") => vec![ok(m, json!([{"name": "A"}]))],
                Some("textDocument/completion") => vec![ok(m, json!([{"label": "no"}]))],
                Some("textDocument/diagnostic") => vec![ok(m, report(&[line]))],
                _ => Vec::new(),
            })
        });
        let spec = catalog::find("P1").unwrap();
        let case = case(&fixture, member());
        broken_copy(&mut session, spec, &case, kind, 0);
        assert_eq!(
            by_figure(&session),
            named(name, [Outcome::Passed, Outcome::Failed, Outcome::Passed])
        );
        let opened = seen.of(&mut session, "textDocument/didOpen");
        let (uri, text) = whole_text(&opened[0]).unwrap();
        assert!(uri.ends_with(&suffix), "{uri}");
        assert_eq!(text.len(), SOURCE.len() - 1);
        assert_eq!(seen.of(&mut session, "textDocument/didClose").len(), 1);
        assert!(!fixture.dir.path().join(&suffix).exists());
    }
}

/// REQ-3945: a request the server doesn't offer is not sent.
#[test]
fn a_request_a_server_does_not_offer_is_not_sent_for_a_broken_copy() {
    let fixture = Fixture::new(&[("A.java", SOURCE)], &[]);
    let (mut session, seen) = scripted(&fixture, json!({"diagnosticProvider": {}}), |m| {
        Some(match m["method"].as_str() {
            Some("textDocument/diagnostic") => vec![ok(m, report(&[6, 9]))],
            _ => Vec::new(),
        })
    });
    let spec = catalog::find("P1").unwrap();
    let case = case(&fixture, member());
    broken_copy(&mut session, spec, &case, Break::Semicolon, 0);
    let mut outcomes = session.outcomes("P1");
    outcomes.sort();
    assert_eq!(outcomes, [Outcome::Passed, Outcome::NotOffered]);
    assert!(
        seen.of(&mut session, "textDocument/documentSymbol")
            .is_empty()
    );
    assert!(seen.of(&mut session, "textDocument/completion").is_empty());
}

/// REQ-3944: an error reply is `error`, not a wait that runs out, unless it
/// asks to be asked again.
#[test]
fn a_pull_answered_with_an_error_ends_the_wait_for_the_break() {
    for (codes, outcome) in [
        (vec![-32603], Outcome::Error),
        (vec![-32801, -32802], Outcome::Passed),
    ] {
        let fixture = Fixture::new(&[("A.java", SOURCE)], &[]);
        let mut codes_left = codes.clone().into_iter();
        let (mut session, _) = scripted(&fixture, json!({"diagnosticProvider": {}}), move |m| {
            Some(match m["method"].as_str() {
                Some("textDocument/diagnostic") => match codes_left.next() {
                    Some(code) => vec![error(m, code)],
                    None => vec![ok(m, report(&[9]))],
                },
                _ => Vec::new(),
            })
        });
        let spec = catalog::find("P1").unwrap();
        let case = case(&fixture, member());
        broken_copy(&mut session, spec, &case, Break::Semicolon, 0);
        assert_eq!(
            by_figure(&session)[2],
            ("diagnostics, missing semicolon".to_string(), outcome),
            "{codes:?}"
        );
    }
}

/// A server that pushes may report the copy's other errors first.
#[test]
fn a_push_passes_once_it_reports_the_break() {
    let fixture = Fixture::new(&[("A.java", SOURCE)], &[]);
    let (mut session, _) = scripted(&fixture, json!({}), |m| {
        Some(match whole_text(m) {
            Some((uri, _)) => vec![publish(&uri, None, &[2]), publish(&uri, None, &[9])],
            None => Vec::new(),
        })
    });
    let spec = catalog::find("P1").unwrap();
    let case = case(&fixture, member());
    broken_copy(&mut session, spec, &case, Break::Semicolon, 0);
    assert_eq!(
        by_figure(&session)[2],
        (
            "diagnostics, missing semicolon".to_string(),
            Outcome::Passed
        )
    );
}

#[test]
fn a_file_with_nothing_to_break_is_no_site_on_every_figure() {
    let fixture = Fixture::new(&[("A.java", SOURCE)], &[]);
    let (mut session, seen) = scripted(&fixture, json!({}), |_| Some(Vec::new()));
    let spec = catalog::find("P1").unwrap();
    let mut case = case(&fixture, member());
    case.member.position = Pos(0, 0);
    broken_copy(&mut session, spec, &case, Break::Brace, 0);
    assert_eq!(
        by_figure(&session),
        named("missing brace", [Outcome::NoSite; 3])
    );
    assert!(seen.of(&mut session, "textDocument/didOpen").is_empty());
}
