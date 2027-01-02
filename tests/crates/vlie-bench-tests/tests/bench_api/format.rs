// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::{TextRange, TextSize};
use vlie_bench::bench::format::{
    METHODS, Workload, generated, generated_workload, load, measure, render_report, tree,
};
use vlie_bench_harness::record::{Conditions, Figure, ProjectRecord, Record, Unit};
use vlie_core::Language;
use vlie_formatter::{FormatOptions, format_range, format_source};

/// The default workload is at least 1,000 lines, and the formatter
/// rewrites every method of it, so a pass that returned its input
/// unchanged would not be measured as formatting.
#[test]
fn the_generated_files_are_a_thousand_lines_that_need_formatting() {
    for language in [Language::Java, Language::Kotlin] {
        let (input, expected) = generated(language);
        assert!(input.lines().count() >= 1_000, "{language:?}");
        assert_eq!(input.matches("a  +  b").count(), METHODS, "{language:?}");
        let printed = format_source(&input, language, &FormatOptions::default()).unwrap();
        assert_eq!(printed.code, expected, "{language:?}");
    }
}

/// The range request of each default workload lands on a statement that
/// needs formatting, so the `range` figure times a request that edits.
#[test]
fn the_range_request_of_a_generated_file_produces_an_edit() {
    for language in [Language::Java, Language::Kotlin] {
        let workload = generated_workload("generated", language);
        let target = TextSize::try_from(workload.target).unwrap();
        let root = tree(&workload.text, language);
        let edit = format_range(
            &root,
            &workload.text,
            TextRange::empty(target),
            language,
            &FormatOptions::default(),
        )
        .unwrap()
        .expect("the target statement needs formatting");
        assert!(edit.new_text.contains("a + b"), "{language:?}");
    }
}

/// A range request in a script edits the script's statement, which a
/// source file has none of at its top level.
#[test]
fn a_range_request_in_a_script_edits_its_top_level_statement() {
    let text = "println(1  +  2)\n";
    let edit = format_range(
        &tree(text, Language::KotlinScript),
        text,
        TextRange::empty(TextSize::new(11)),
        Language::KotlinScript,
        &FormatOptions::default(),
    )
    .unwrap()
    .expect("the statement needs formatting");
    assert!(edit.new_text.contains("1 + 2"), "{}", edit.new_text);
}

#[test]
fn measure_takes_one_sample_per_run() {
    let workload = Workload {
        name: "tiny".to_string(),
        text: "class A {}\n".to_string(),
        language: Language::Java,
        target: 0,
    };
    let figures = measure(&workload, 3).unwrap();
    assert_eq!(figures[0].samples.len(), 3);
    assert_eq!(figures[1].samples.len(), 3);
    assert_eq!(figures[2].samples, [1.0]);
}

#[test]
fn a_file_is_formatted_in_the_language_its_extension_names() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("build.gradle.kts");
    std::fs::write(&script, "println(1)\n").unwrap();
    assert_eq!(load(&script).unwrap().language, Language::KotlinScript);
    let other = dir.path().join("notes.txt");
    std::fs::write(&other, "").unwrap();
    assert!(load(&other).is_err());
}

#[test]
fn load_places_range_target_on_a_utf8_char_boundary() {
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        ("Utf8.java", "class A {String s=\"ééééééééééééééé\";}\n"),
        ("Utf8.kt", "val s = \"ééééééééééé\"\n"),
    ] {
        let file = dir.path().join(name);
        std::fs::write(&file, source).unwrap();
        let mid = source.len() / 2;
        assert!(
            !source.is_char_boundary(mid),
            "{name}: expected midpoint {mid} inside a multi-byte character"
        );
        let workload = load(&file).unwrap();
        assert!(workload.text.is_char_boundary(workload.target), "{name}");
        assert!(workload.target < mid, "{name}");
        assert!(measure(&workload, 1).is_ok(), "{name}");
    }
}

#[test]
fn the_report_shows_times_with_their_spread_and_counts_without() {
    let record = Record {
        kind: "format".into(),
        label: "t".into(),
        gated: false,
        conditions: Conditions::current("debug", None, false),
        projects: vec![ProjectRecord {
            language: None,
            invalid_reason: None,
            name: "A.java".into(),
            figures: vec![
                Figure::new("format", Unit::Seconds, vec![0.002, 0.003]),
                Figure::new("range", Unit::Seconds, Vec::new()),
                Figure::new("lines", Unit::Count, vec![1_000.0]),
            ],
        }],
    };
    let out = render_report(&record);
    assert!(
        out.contains("A.java\n  format      2.00 ms  (spread 50%)\n"),
        "{out}"
    );
    assert!(out.contains("  lines         1000\n"), "{out}");
    // A figure with no run has no line.
    assert!(!out.contains("range"), "{out}");
    assert!(out.contains("under 100 ms (REQ-3902, REQ-8200)"), "{out}");
}
