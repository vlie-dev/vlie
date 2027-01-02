// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_bench::bench::flow::{
    FlowArgs, PASSES, PERCENTILES, RunSamples, measure, measure_on_analysis_stack, pass_figures,
    render_report,
};
use vlie_bench::bench::probe::Selected;
use vlie_bench_harness::record::{Conditions, Figure, ProjectRecord, Record, Unit};
use vlie_bench_interactive::lsp::percentile;

#[test]
fn percentile_takes_the_nearest_rank() {
    let samples: Vec<f64> = (1..=100).rev().map(f64::from).collect();
    assert_eq!(percentile(&samples, 0.50), 50.0);
    assert_eq!(percentile(&samples, 0.95), 95.0);
    assert_eq!(percentile(&samples, 0.99), 99.0);
    assert_eq!(percentile(&samples, 1.0), 100.0);
    assert_eq!(percentile(&[7.0], 0.5), 7.0);
    assert!(percentile(&[], 0.5).is_nan());
}

#[test]
fn the_budgets_are_the_requirements_numbers() {
    let budgets: Vec<f64> = PASSES.iter().map(|pass| pass.budget * 1000.0).collect();
    assert_eq!(budgets, [1.0, 0.5, 0.5, 0.1]);
}

/// A project of one Java and one Kotlin file has a body in each, and every
/// pass reports every percentile once per run.
#[test]
fn measure_times_every_pass_on_a_java_and_a_kotlin_body() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("A.java"),
        "class A { int f(int n) { int x; if (n > 0) { x = 1; } else { x = 2; } return x; } }\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("B.kt"),
        "fun g(n: Int): Int { val x: Int; if (n > 0) { x = 1 } else { x = 2 }; return x }\n",
    )
    .unwrap();
    let project = Selected {
        language: None,
        name: "tiny".to_string(),
        dir: dir.path().to_path_buf(),
        question: "",
        expect_movement: true,
    };
    let args = FlowArgs {
        project: None,
        runs: 2,
        jobs: Some(1),
        label: None,
    };
    let figures = measure(&project, &args).unwrap();
    let bodies = figures.iter().find(|f| f.name == "bodies").unwrap();
    assert_eq!(bodies.samples[0], 3.0, "{bodies:?}");
    for pass in &PASSES {
        for (label, _) in PERCENTILES {
            let figure = figures
                .iter()
                .find(|f| f.name == format!("{}:{label}", pass.name))
                .unwrap();
            assert_eq!(figure.samples.len(), 2);
        }
    }
}

fn project_of(files: &[(&str, &str)]) -> (tempfile::TempDir, Selected) {
    let dir = tempfile::tempdir().unwrap();
    for (name, text) in files {
        std::fs::write(dir.path().join(name), text).unwrap();
    }
    let project = Selected {
        language: None,
        name: "tiny".to_string(),
        dir: dir.path().to_path_buf(),
        question: "",
        expect_movement: true,
    };
    (dir, project)
}

fn args() -> FlowArgs {
    FlowArgs {
        project: None,
        runs: 1,
        jobs: Some(1),
        label: None,
    }
}

fn body_count(figures: &[Figure]) -> f64 {
    figures.iter().find(|f| f.name == "bodies").unwrap().samples[0]
}

/// An abstract method and a field without an initializer have no body, so
/// they are not timed as one.
#[test]
fn a_declaration_with_no_body_is_not_counted() {
    let (_dir, project) = project_of(&[(
        "A.java",
        "abstract class A { int field; abstract int f(); interface I { void g(); } int h() { return 1; } }\n",
    )]);
    let figures = measure_on_analysis_stack(&project, &args()).unwrap();
    // `h` and the default constructor have bodies.
    assert_eq!(body_count(&figures), 2.0);
}

/// A body nested to the depth budget lowers on the measuring thread's
/// stack, which the main thread's would overflow.
#[test]
fn a_deeply_nested_body_is_measured() {
    let depth = 1_500;
    let mut text = String::from("class A { void f(int n) {\n");
    text.push_str(&"if (n > 0) {\n".repeat(depth));
    text.push_str(&"}\n".repeat(depth));
    text.push_str("} }\n");
    let (_dir, project) = project_of(&[("A.java", &text)]);
    let figures = measure_on_analysis_stack(&project, &args()).unwrap();
    assert_eq!(body_count(&figures), 2.0);
}

#[test]
fn each_run_gives_one_sample_of_each_pass_and_percentile() {
    let run = |base: f64| -> RunSamples {
        std::array::from_fn(|pass| vec![base + pass as f64, base + pass as f64 + 10.0])
    };
    let figures = pass_figures(2, &[run(1.0), run(2.0)]);
    let samples = |name: &str| {
        figures
            .iter()
            .find(|f| f.name == name)
            .map(|f| f.samples.clone())
    };
    assert_eq!(figures.len(), 1 + 4 * 4);
    assert_eq!(samples("bodies"), Some(vec![2.0]));
    assert_eq!(samples("cfg:p50"), Some(vec![1.0, 2.0]));
    assert_eq!(samples("cfg:max"), Some(vec![11.0, 12.0]));
    assert_eq!(samples("reachability:p95"), Some(vec![14.0, 15.0]));
}

#[test]
fn the_report_puts_each_pass_beside_its_budget() {
    let record = Record {
        kind: "flow".into(),
        label: "t".into(),
        gated: false,
        conditions: Conditions::current("debug", None, false),
        projects: vec![ProjectRecord {
            language: None,
            invalid_reason: None,
            name: "tiny".into(),
            figures: vec![
                Figure::new("bodies", Unit::Count, vec![3.0]),
                Figure::new("cfg:p50", Unit::Seconds, vec![0.000_010, 0.000_012]),
            ],
        }],
    };
    let out = render_report(&record);
    assert!(out.contains("tiny (3 bodies)\n"), "{out}");
    let line = |pass: &str| {
        out.lines()
            .find(|line| line.trim_start().starts_with(pass))
            .unwrap()
    };
    assert!(
        line("cfg").contains("10.0 µs         -         -         -"),
        "{out}"
    );
    assert!(line("cfg").ends_with("< 1000 µs  (spread 20%)"), "{out}");
    assert!(
        line("definite-assignment").ends_with("<  500 µs  (spread 0%)"),
        "{out}"
    );
    assert!(
        line("reachability").ends_with("<  100 µs  (spread 0%)"),
        "{out}"
    );
    assert!(
        out.contains("cfg REQ-2727, definite-assignment REQ-2728"),
        "{out}"
    );
}
