// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use vlie_bench::bench::daemon::{accept_answer, compare, operations, select_projects};
use vlie_bench::bench::probe;

#[test]
fn daemon_selection_keeps_the_five_required_projects_including_mixed_pmd() {
    let root = tempfile::tempdir().unwrap();
    let corpus = root.path().join("tests/.cache/check-corpus");
    for probe in probe::PROBES {
        std::fs::create_dir_all(corpus.join(probe.name)).unwrap();
    }
    let selected = select_projects(root.path()).unwrap();
    let names: Vec<_> = selected
        .iter()
        .map(|project| project.name.as_str())
        .collect();
    assert_eq!(
        names,
        ["disruptor", "hikaricp", "vavr", "jackson-databind", "pmd"]
    );
    assert_eq!(selected[4].language, Some(probe::ProbeLanguage::Mixed));
    std::fs::remove_dir(corpus.join("pmd")).unwrap();
    assert!(select_projects(root.path()).is_err());
}

#[test]
fn each_project_is_measured_on_the_four_required_operations() {
    let operations = operations(Path::new("/p/A.java"), Path::new("/p"), 42);
    let lines: Vec<(&str, String)> = operations
        .iter()
        .map(|(name, arguments)| {
            let words: Vec<_> = arguments.iter().map(|a| a.to_str().unwrap()).collect();
            (*name, words.join(" "))
        })
        .collect();
    let expected = [
        ("check", "check --no-sync --file /p/A.java --project /p"),
        (
            "references",
            "bench query /p references --file /p/A.java --offset 42",
        ),
        (
            "rename",
            "bench query /p rename --file /p/A.java --offset 42",
        ),
        (
            "symbols",
            "bench query /p symbols --file /p/A.java --offset 42",
        ),
    ];
    for ((name, line), (expected_name, expected_line)) in lines.iter().zip(expected) {
        assert_eq!((*name, line.as_str()), (expected_name, expected_line));
    }
}

#[test]
fn only_a_finished_answer_of_the_right_kind_is_measured() {
    for (case, service, code, stdout, stderr, warm, accepted) in [
        ("clean", false, Some(0), "", "", false, Some(0)),
        ("diagnostics", false, Some(1), "", "", false, Some(1)),
        ("a crash", false, Some(2), "", "", false, None),
        ("a signal", false, None, "", "", false, None),
        ("reused", false, Some(0), "", "Warm run 1s", true, Some(0)),
        ("not reused", false, Some(0), "", "Cold run 1s", true, None),
        ("a count", true, Some(0), "3\n", "", false, Some(0)),
        ("nothing found", true, Some(0), "0\n", "", false, None),
        ("not a count", true, Some(0), "three", "", false, None),
        ("a failed query", true, Some(1), "3", "", false, None),
    ] {
        let found = accept_answer(service, code, stdout.as_bytes(), stderr.as_bytes(), warm);
        assert_eq!(found.ok(), accepted, "{case}");
    }
}

#[test]
fn a_warm_run_is_faster_only_when_its_minimum_beats_the_cold_minimum() {
    for (cold, warm, faster) in [
        (vec![2.0, 3.0], vec![1.0, 4.0], true),
        (vec![2.0, 3.0], vec![2.0, 2.5], false),
        (vec![1.0], vec![1.5], false),
    ] {
        let compared = compare("p", "check", cold.clone(), warm.clone()).unwrap();
        assert_eq!(compared.faster, faster, "cold {cold:?}, warm {warm:?}");
    }
    let compared = compare("p", "rename", vec![2.0, 3.0], vec![1.0, 1.1]).unwrap();
    assert_eq!(
        compared.line,
        "p rename: cold 2.000s (50.0% spread), warm 1.000s (10.0% spread)"
    );
    let names: Vec<_> = compared.figures.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["rename cold", "rename warm"]);
    assert!(compare("p", "check", vec![], vec![1.0]).is_err());
    assert!(compare("p", "check", vec![1.0], vec![]).is_err());
}
