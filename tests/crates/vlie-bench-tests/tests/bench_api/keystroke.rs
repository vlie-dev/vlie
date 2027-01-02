// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use vlie_bench::bench::keystroke::{
    LOCALS_PER_METHOD, METHODS, NONE_DECLINED, check_budget, check_reparses, declined_figure,
    language_for_path, measure, reference_inputs, render_report, reparse_figure,
    reparseable_body_lines, validate_input_len,
};
use vlie_bench_harness::record::{Conditions, Figure, ProjectRecord, Record, Unit};
use vlie_parse_queries::{Language, ParseMode};

#[test]
fn reparseable_body_lines_select_incremental_body_lines_for_all_indentations() {
    let java = "class A {\n    void f() {\n        int a = 1;\n        int b = 2;\n    }\n}\n";
    let java_indices: Vec<usize> = reparseable_body_lines(java, Language::Java, None)
        .into_iter()
        .map(|(idx, _)| idx)
        .collect();
    assert_eq!(java_indices, [3, 2, 4]);

    let tabbed = "class A {\n\tvoid f() {\n\t\tint a = 1;\n\t}\n}\n";
    let tabbed_indices: Vec<usize> = reparseable_body_lines(tabbed, Language::Java, None)
        .into_iter()
        .map(|(idx, _)| idx)
        .collect();
    assert_eq!(tabbed_indices, [2, 3]);

    // Top-level Kotlin function with two-space indentation: the parser
    // boundary rule finds it without an indentation heuristic.
    let kotlin = "fun f(): Int {\n  val a = 1\n  return a\n}\n";
    let kotlin_indices: Vec<usize> = reparseable_body_lines(kotlin, Language::Kotlin, None)
        .into_iter()
        .map(|(idx, _)| idx)
        .collect();
    assert_eq!(kotlin_indices, [2, 1, 3]);
}

#[test]
fn every_keystroke_reparses_a_java_body() {
    let text = "class A {\n    void f() {\n        int a = 1;\n        int b = 2;\n    }\n}\n";
    let figures = measure(text, Language::Java, ParseMode::Full, 20).unwrap();
    let declined = figures
        .iter()
        .find(|f| f.name == "full: declined reparses")
        .unwrap();
    assert_eq!(declined.samples, [0.0]);
}

#[test]
fn keystroke_gate_reference_inputs() {
    let lines_per_method = LOCALS_PER_METHOD + 3;
    let midpoint = 5_000 / 2;
    let mut expected_line_indices: Vec<usize> = (1..4_999)
        .filter(|&idx| (idx - 1) % lines_per_method != 0)
        .collect();
    expected_line_indices.sort_by_key(|&idx| (idx.abs_diff(midpoint), idx));
    expected_line_indices.truncate(100);

    for (_, language, text) in reference_inputs() {
        assert_eq!(text.lines().count(), 5_000);
        let body_statements = text
            .lines()
            .filter(|line| line.starts_with("        ") && !line.trim().is_empty())
            .count();
        assert_eq!(body_statements, METHODS * (LOCALS_PER_METHOD + 1));

        let mut line_starts = Vec::with_capacity(5_000);
        let mut offset = 0usize;
        for line in text.split_inclusive('\n') {
            line_starts.push(offset);
            offset += line.len();
        }
        let expected: Vec<(usize, usize)> = expected_line_indices
            .iter()
            .map(|&idx| (idx, line_starts[idx]))
            .collect();
        assert_eq!(reparseable_body_lines(&text, language, Some(100)), expected);

        let return_line = match language {
            Language::Java => "        return local38;\n",
            _ => "        return local38\n",
        };
        assert_eq!(text.matches(return_line).count(), METHODS);
        for mode in [ParseMode::Full, ParseMode::Diet] {
            let figures = measure(&text, language, mode, 20).unwrap();
            assert_eq!(
                figures
                    .iter()
                    .find(|f| f.name.ends_with("declined reparses"))
                    .unwrap()
                    .samples,
                [0.0]
            );
            assert_eq!(
                figures
                    .iter()
                    .find(|f| f.name == reparse_figure(mode))
                    .unwrap()
                    .samples
                    .len(),
                20
            );
        }
    }
}

#[test]
fn keystroke_gate_checks_minimum_per_file_and_mode() {
    let budget = vlie_bench_interactive::lsp::KEYSTROKE_BUDGET.limit;
    let mut projects = ["Keystroke.java", "Keystroke.kt"].map(|name| ProjectRecord {
        language: None,
        invalid_reason: None,
        name: name.to_string(),
        figures: [ParseMode::Full, ParseMode::Diet]
            .into_iter()
            .flat_map(|mode| {
                [
                    Figure::new(
                        reparse_figure(mode),
                        Unit::Seconds,
                        vec![budget * 2.0, budget],
                    ),
                    Figure::new(declined_figure(mode), Unit::Count, vec![0.0]),
                ]
            })
            .collect(),
    });
    assert!(check_budget(&projects).is_ok());
    projects[0].figures[0].samples = vec![budget * 2.0];
    projects[1].figures[2].samples = vec![budget * 3.0];
    assert!(check_reparses(&projects).is_ok());
    let error = check_budget(&projects).unwrap_err().to_string();
    assert_eq!(
        error,
        "Keystroke.java: full: minimum keystroke reparse 10.000 ms exceeds 5.000 ms\n\
         Keystroke.kt: diet: minimum keystroke reparse 15.000 ms exceeds 5.000 ms"
    );
    projects[1].figures[2].samples.clear();
    assert!(check_reparses(&projects).is_ok());
    assert!(
        check_budget(&projects)
            .unwrap_err()
            .to_string()
            .contains("missing")
    );
    assert!(measure("", Language::Java, ParseMode::Full, 0).is_err());
}

/// A declined keystroke fails the gate however fast the others are, and
/// so does a record that doesn't count them.
#[test]
fn keystroke_gate_rejects_a_declined_reparse() {
    let source = "class A {\n    void f() {\n        int a = 1;\n    }\n}\n";
    let mut project = ProjectRecord {
        language: None,
        invalid_reason: None,
        name: "A.java".to_string(),
        figures: [ParseMode::Full, ParseMode::Diet]
            .into_iter()
            .flat_map(|mode| measure(source, Language::Java, mode, 2).unwrap())
            .collect(),
    };
    for figure in &mut project.figures {
        let budget = if figure.name.ends_with("minimum keystroke reparse") {
            // The clock isn't under test here.
            figure.samples = vec![0.001];
            Some(vlie_bench_interactive::lsp::KEYSTROKE_BUDGET)
        } else if figure.name.ends_with("declined reparses") {
            Some(NONE_DECLINED)
        } else {
            None
        };
        assert_eq!(figure.budget, budget, "{}", figure.name);
    }
    assert!(check_budget(std::slice::from_ref(&project)).is_ok());

    let declined = project
        .figures
        .iter()
        .position(|figure| figure.name == declined_figure(ParseMode::Diet))
        .unwrap();
    project.figures[declined].samples = vec![3.0];
    assert_eq!(
        check_budget(std::slice::from_ref(&project))
            .unwrap_err()
            .to_string(),
        "A.java: diet: declined reparses 3 exceeds 0"
    );
    project.figures.remove(declined);
    assert!(check_budget(&[project]).is_err());
}

#[test]
fn language_for_path_handles_java_kt_kts_and_rejects_other() {
    assert_eq!(
        language_for_path(Path::new("A.java")).unwrap(),
        Language::Java
    );
    assert_eq!(
        language_for_path(Path::new("A.kt")).unwrap(),
        Language::Kotlin
    );
    assert_eq!(
        language_for_path(Path::new("build.gradle.kts")).unwrap(),
        Language::KotlinScript
    );
    assert!(language_for_path(Path::new("notes.txt")).is_err());
}

#[test]
fn validate_input_len_bounds_before_parsing() {
    assert!(validate_input_len(0).is_ok());
    assert!(validate_input_len(u32::MAX as usize - 1).is_ok());
    assert!(validate_input_len(u32::MAX as usize).is_err());
    assert!(validate_input_len(usize::MAX).is_err());
}

#[test]
fn every_keystroke_reparses_a_kotlin_script() {
    let script = "fun task() {\n        val a = 1\n        val b = a + 2\n}\n";
    let figures = measure(script, Language::KotlinScript, ParseMode::Full, 4).unwrap();
    let declined = figures
        .iter()
        .find(|f| f.name == "full: declined reparses")
        .unwrap();
    assert_eq!(declined.samples, [0.0]);
}

#[test]
fn a_text_with_no_body_or_no_line_has_nothing_to_edit() {
    for text in ["", "\n", "interface I {\n    void f();\n}\n"] {
        assert!(
            reparseable_body_lines(text, Language::Java, None).is_empty(),
            "{text:?}"
        );
        assert!(
            measure(text, Language::Java, ParseMode::Full, 2).is_err(),
            "{text:?}"
        );
    }
}

#[test]
fn a_limit_keeps_the_body_lines_nearest_the_middle() {
    let java = "class A {\n    void f() {\n        int a = 1;\n        int b = 2;\n    }\n}\n";
    for (limit, expected) in [
        (Some(0), vec![]),
        (Some(1), vec![3]),
        (Some(2), vec![3, 2]),
        (Some(9), vec![3, 2, 4]),
    ] {
        let lines: Vec<usize> = reparseable_body_lines(java, Language::Java, limit)
            .into_iter()
            .map(|(line, _)| line)
            .collect();
        assert_eq!(lines, expected, "{limit:?}");
    }
}

#[test]
fn the_report_shows_times_in_milliseconds_and_counts_as_numbers() {
    let record = Record {
        kind: "keystroke".into(),
        label: "t".into(),
        gated: false,
        conditions: Conditions::current("debug", None, false),
        projects: vec![ProjectRecord {
            language: None,
            invalid_reason: None,
            name: "A.java".into(),
            figures: vec![
                Figure::new(
                    reparse_figure(ParseMode::Full),
                    Unit::Seconds,
                    vec![0.002, 0.001],
                ),
                Figure::new(declined_figure(ParseMode::Full), Unit::Count, vec![2.0]),
                Figure::new("full: whole parse", Unit::Seconds, Vec::new()),
            ],
        }],
    };
    let out = render_report(&record);
    assert!(
        out.contains("full: minimum keystroke reparse     1.00 ms\n"),
        "{out}"
    );
    assert!(
        out.contains("full: declined reparses                  2\n"),
        "{out}"
    );
    assert!(!out.contains("whole parse"), "{out}");
    assert!(out.contains("under 5 ms"), "{out}");
}
