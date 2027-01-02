// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use vlie_bench::bench::api_change::{
    Outcome, Sources, build_errors, changed, check_committed, comparison, compiler_errors,
    is_output, listed, selected, text_pass,
};

#[test]
fn a_script_keeps_the_parameters_and_adds_one() {
    assert_eq!(
        selected(Some("awaitility")).unwrap()[0].script(),
        "tx.change_signature('org.awaitility.core.ConditionFactory#timeoutMessage', \
         name='describeTimeout', parameters=['#0', 'boolean always = false'])"
    );
    assert_eq!(
        selected(Some("logbook")).unwrap()[0].script(),
        "tx.change_signature('org.zalando.logbook.HttpRequest#withBody', \
         name='withBuffering', parameters=['int limit = 0'])"
    );
    assert_eq!(
        selected(Some("jdbi")).unwrap()[0].script(),
        "tx.change_signature('org.jdbi.v3.core.spi.JdbiPlugin#customizeJdbi', \
         name='setUpJdbi')"
    );
}

#[test]
fn a_compiler_error_counts_once_however_often_the_build_prints_it() {
    let log = "[INFO] x\n[ERROR] /w/a/A.java:[3,4] cannot find symbol\n\
               [ERROR] file:///w/b/B.kt:5:6 Unresolved reference 'c'.\n\
               [ERROR] /w/a/A.java:[3,4] cannot find symbol\n\
               [ERROR] Failed to execute goal\n";
    let errors = compiler_errors(log, Path::new("/w"));
    let errors: Vec<&str> = errors.iter().map(String::as_str).collect();
    assert_eq!(
        errors,
        [
            "a/A.java:[3,4] cannot find symbol",
            "b/B.kt:5:6 Unresolved reference 'c'."
        ]
    );
}

#[test]
fn one_scenario_is_selected_by_its_project_name() {
    let scripts = |project| -> Vec<String> {
        selected(project)
            .unwrap()
            .iter()
            .map(|scenario| scenario.script())
            .collect()
    };
    let expected = [
        (
            "awaitility",
            "tx.change_signature('org.awaitility.core.ConditionFactory#timeoutMessage', name='describeTimeout', parameters=['#0', 'boolean always = false'])",
        ),
        (
            "logbook",
            "tx.change_signature('org.zalando.logbook.HttpRequest#withBody', name='withBuffering', parameters=['int limit = 0'])",
        ),
        (
            "jdbi",
            "tx.change_signature('org.jdbi.v3.core.spi.JdbiPlugin#customizeJdbi', name='setUpJdbi')",
        ),
    ];
    assert_eq!(scripts(None), expected.map(|(_, script)| script));
    for (project, script) in expected {
        assert_eq!(scripts(Some(project)), [script]);
    }
    for unknown in ["", "log", "Logbook"] {
        assert!(selected(Some(unknown)).is_err(), "{unknown:?}");
    }
}

#[test]
fn only_a_committed_transaction_counts() {
    assert!(check_committed(br#"{"tx":{"status":"committed"}}"#, "", "p").is_ok());
    for (answer, message) in [
        (r#"{"tx":{"status":"rolled_back"}}"#, "p was not committed"),
        (r#"{"tx":{}}"#, "p was not committed"),
        (r#"{}"#, "p was not committed"),
        ("", "gave no answer: boom"),
        ("not json", "gave no answer: boom"),
    ] {
        let error = check_committed(answer.as_bytes(), "boom", "p").unwrap_err();
        assert!(error.to_string().contains(message), "{answer:?}: {error}");
    }
}

#[test]
fn a_failed_build_with_no_compiler_error_is_not_a_measurement() {
    let root = Path::new("/w");
    let log = "[ERROR] /w/A.java:[1,1] x\n";
    assert_eq!(build_errors(false, log, root).unwrap().len(), 1);
    assert_eq!(build_errors(true, log, root).unwrap().len(), 1);
    assert!(
        build_errors(true, "BUILD SUCCESS", root)
            .unwrap()
            .is_empty()
    );

    let log: Vec<String> = (1..=40).map(|line| format!("line {line}")).collect();
    let error = build_errors(false, &log.join("\n"), root)
        .unwrap_err()
        .to_string();
    // The last thirty lines of the log explain the failure.
    assert!(error.contains("\nline 11\n"), "{error}");
    assert!(!error.contains("\nline 10\n"), "{error}");
    assert!(error.ends_with("line 40"), "{error}");
}

#[test]
fn only_errors_that_name_a_java_or_kotlin_file_are_compiler_errors() {
    let log = "[ERROR] /w/pom.xml:[1,1] bad\n[ERROR] A.scala:1 no\n[WARNING] /w/A.java:1 w\n\
               [ERROR] /other/B.java:2 e\n";
    let errors: Vec<String> = compiler_errors(log, Path::new("/w")).into_iter().collect();
    assert_eq!(errors, ["/other/B.java:2 e"]);
}

#[test]
fn at_most_ten_errors_are_listed_and_the_rest_are_counted() {
    let errors = |count: usize| (0..count).map(|i| format!("e{i:02}")).collect();
    assert_eq!(listed(&errors(0)), "");
    assert_eq!(listed(&errors(10)).lines().count(), 10);
    assert!(!listed(&errors(10)).contains("more"));
    let eleven = listed(&errors(11));
    assert_eq!(eleven.lines().count(), 11);
    assert!(eleven.ends_with("e09\nand 1 more"), "{eleven}");
}

fn sources(files: &[(&str, &str)]) -> Sources {
    files
        .iter()
        .map(|(path, text)| (PathBuf::from(path), (*text).to_string()))
        .collect()
}

#[test]
fn a_file_is_changed_when_its_text_differs_or_it_is_gone() {
    let before = sources(&[("a", "1"), ("b", "2"), ("c", "3")]);
    let after = sources(&[("a", "1"), ("b", "other"), ("d", "4")]);
    let found: Vec<PathBuf> = changed(&before, &after).into_iter().collect();
    // A file that only the result has is not a change of the original.
    assert_eq!(found, [PathBuf::from("b"), PathBuf::from("c")]);
}

#[test]
fn build_output_and_metadata_directories_hold_no_source() {
    for (name, output) in [
        ("target", true),
        (".git", true),
        (".vlie", true),
        ("targets", false),
        ("src", false),
        (".github", false),
    ] {
        assert_eq!(is_output(OsStr::new(name)), output, "{name}");
    }
}

#[test]
fn a_text_pass_costs_one_search_and_a_read_and_an_edit_of_each_match() {
    let original = sources(&[
        ("A.java", "int withBody() {\n  return 1;\n}\n"),
        ("B.kt", "val x = a.withBody()\n"),
        ("C.java", "class C {}\n"),
    ]);
    let (outcome, edits) = text_pass(&original, selected(Some("logbook")).unwrap()[0]);
    assert_eq!(
        edits,
        sources(&[
            ("A.java", "int withBuffering(int limit) {\n  return 1;\n}\n"),
            ("B.kt", "val x = a.withBuffering(0)\n"),
        ])
    );
    assert_eq!(outcome.changed.len(), 2);
    // One search, then a read and an edit of each of the two files.
    assert_eq!(outcome.calls, 5);
    // The name searched (8), each path twice (12 and 8), and each changed line
    // old and new (16 + 30, and 20 + 26).
    assert_eq!(outcome.sent, 8 + 12 + 8 + 46 + 46);
    // Each matching line with its path and two separators, then the files.
    assert_eq!(outcome.received, (6 + 16 + 2) + 31 + (4 + 20 + 2) + 21);
    assert!(outcome.errors.is_empty());

    let (none, edits) = text_pass(
        &sources(&[("C.java", "class C {}\n")]),
        selected(Some("logbook")).unwrap()[0],
    );
    assert!(edits.is_empty());
    assert_eq!((none.calls, none.sent, none.received), (1, 8, 0));
}

#[test]
fn the_comparison_counts_what_the_text_edits_missed_and_what_they_added() {
    let outcome = |changed: &[&str], errors: &[&str], seconds| Outcome {
        calls: 1,
        sent: 2,
        received: 3,
        seconds,
        changed: changed.iter().map(PathBuf::from).collect(),
        errors: errors.iter().map(|e| (*e).to_string()).collect(),
    };
    let transaction = outcome(&["a", "b", "c"], &[], 1.5);
    let text = outcome(&["a", "d"], &["d.java:1 no"], 0.25);
    let verified = sources(&[("a", "new"), ("b", "new"), ("c", "new"), ("d", "old")]);
    let edited = sources(&[("a", "new"), ("b", "old"), ("c", "old"), ("d", "new")]);

    let (report, figures) = comparison(
        selected(Some("jdbi")).unwrap()[0],
        &transaction,
        &text,
        &verified,
        &edited,
    );
    let value = |name: &str| {
        figures
            .iter()
            .find(|figure| figure.name == name)
            .map(|figure| figure.samples[0])
    };
    for (name, transaction, text) in [
        ("compiler errors", 0.0, 1.0),
        ("files changed", 3.0, 2.0),
        ("files missed", 0.0, 2.0),
        ("unrelated files changed", 0.0, 1.0),
        ("files that differ from the verified result", 0.0, 3.0),
        ("edit time in seconds", 1.5, 0.25),
    ] {
        assert_eq!(
            value(&format!("transaction: {name}")),
            Some(transaction),
            "{name}"
        );
        assert_eq!(value(&format!("text: {name}")), Some(text), "{name}");
    }
    assert!(
        report.starts_with("jdbi: `tx.change_signature("),
        "{report}"
    );
    assert!(report.contains("| files missed | 0 | 2 |\n"), "{report}");
    assert!(
        report.contains("| edit time in seconds | 1.50 | 0.25 |\n"),
        "{report}"
    );
    assert!(
        report.contains("\nafter the text edits:\nd.java:1 no\n"),
        "{report}"
    );
    assert!(!report.contains("after the transaction"), "{report}");
}
