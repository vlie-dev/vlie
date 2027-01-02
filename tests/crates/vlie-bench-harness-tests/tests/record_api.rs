// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_bench_harness::record::{
    Bound, Conditions, Figure, ProbeLanguage, ProjectRecord, Record, Stats, Unit,
};
use vlie_test_support as _;

#[test]
fn stats_take_the_minimum_and_the_spread_against_it() {
    let stats = Stats::of(&[1.2, 1.0, 1.1]).unwrap();
    assert_eq!(stats.min, 1.0);
    assert!((stats.spread() - 0.2).abs() < 1e-9);
}

fn record(load: Option<&str>) -> Record {
    Record {
        kind: "lsp".into(),
        label: "test".into(),
        gated: false,
        conditions: Conditions {
            revision: "0123456789ab".into(),
            profile: "release".into(),
            machine: "linux x86_64, 4 cores".into(),
            runner_class: None,
            cpu_model: Some("test".into()),
            jobs: "auto".into(),
            cache: "warm".into(),
            load: load.map(str::to_owned),
        },
        projects: vec![ProjectRecord {
            language: None,
            invalid_reason: None,
            name: "p (java)".into(),
            figures: vec![Figure::new("index", Unit::Seconds, vec![1.5, 1.25])],
        }],
    }
}

#[test]
fn project_record_retains_language_and_invalid_reason() {
    let mut measured = record(None);
    measured.projects[0].language = Some(ProbeLanguage::Kotlin);
    measured.projects[0].invalid_reason = Some("cold condition failed".to_string());
    measured.projects[0].figures.clear();
    let json = serde_json::to_string(&measured).unwrap();
    assert!(json.contains(r#""language":"kotlin""#));
    let decoded: Record = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded, measured);
}

/// REQ-3920: a saved record reads back with the load it was measured
/// under, and the report header names it.
#[test]
fn a_saved_record_keeps_its_load() {
    let root = tempfile::tempdir().unwrap();
    let measured = record(Some("0.50, 1.25, 2.00"));
    let path = measured.save(root.path()).unwrap();
    assert_eq!(
        path,
        root.path().join("target/bench/0123456789ab-test.json")
    );
    let loaded = Record::load(root.path(), "0123456789ab-test").unwrap();
    assert_eq!(loaded, measured);
    assert_eq!(
        loaded.conditions.describe(),
        "revision 0123456789ab, profile release, auto jobs, warm stub cache, \
         on linux x86_64, 4 cores, CPU test, load 0.50, 1.25, 2.00"
    );
}

/// REQ-3920: a record saved without a load still reads, and its header
/// says that the load is unknown.
#[test]
fn a_record_without_a_load_reads_as_unknown() {
    let mut saved = serde_json::to_value(record(Some("0.50, 1.25, 2.00"))).unwrap();
    let removed = saved["conditions"].as_object_mut().unwrap().remove("load");
    assert!(removed.is_some());
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("old.json");
    std::fs::write(&path, saved.to_string()).unwrap();
    let loaded = Record::load(root.path(), path.to_str().unwrap()).unwrap();
    assert_eq!(loaded, record(None));
    assert!(loaded.conditions.describe().ends_with(", load unknown"));
}

/// REQ-3920: the runner class and the processor model are fields of their
/// own, and a budget keeps its bound beside the figure.
#[test]
fn a_saved_record_keeps_its_runner_class_and_budgets() {
    let mut measured = record(None);
    measured.gated = true;
    measured.conditions.runner_class = Some("hosted".into());
    measured.projects[0].figures = vec![
        Figure::new("p95 hover", Unit::Seconds, vec![0.01]).with_budget(Bound::below(0.05)),
        Figure::new("growth", Unit::Percent, vec![]).with_budget(Bound::at_most(10.0)),
    ];
    let root = tempfile::tempdir().unwrap();
    let path = measured.save(root.path()).unwrap();
    assert_eq!(
        Record::load(root.path(), path.to_str().unwrap()).unwrap(),
        measured
    );

    let json: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    assert_eq!(json["gated"], true);
    assert_eq!(json["conditions"]["runner_class"], "hosted");
    assert_eq!(json["conditions"]["cpu_model"], "test");
    assert_eq!(json["conditions"]["machine"], "linux x86_64, 4 cores");
    let figures = &json["projects"][0]["figures"];
    assert_eq!(
        figures[0]["budget"],
        serde_json::json!({"limit": 0.05, "inclusive": false})
    );
    assert_eq!(figures[1]["unit"], "percent");
    assert!(
        measured
            .conditions
            .describe()
            .contains("CPU test, runner class hosted, load")
    );
}

/// A record whose machine still holds the processor and the runner class
/// loads with neither, and only a record with the same text compares.
#[test]
fn a_record_without_a_processor_field_loads() {
    let mut saved = serde_json::to_value(record(None)).unwrap();
    saved.as_object_mut().unwrap().remove("gated");
    let conditions = saved["conditions"].as_object_mut().unwrap();
    conditions.remove("runner_class");
    conditions.remove("cpu_model");
    conditions["machine"] = "hosted: linux x86_64 test, 4 cores".into();
    let loaded: Record = serde_json::from_value(saved).unwrap();
    assert!(!loaded.gated);
    assert_eq!(loaded.conditions.runner_class, None);
    assert_eq!(loaded.conditions.cpu_model, None);
    assert!(loaded.conditions.comparable_with(&loaded.conditions));
    assert!(!loaded.conditions.comparable_with(&record(None).conditions));
}

#[test]
fn the_runner_class_stands_for_the_processor_model() {
    let base = record(None).conditions;
    let mut other = base.clone();
    other.cpu_model = Some("another".into());
    assert!(!base.comparable_with(&other));

    let hosted = |conditions: &Conditions, class: &str| Conditions {
        runner_class: Some(class.into()),
        ..conditions.clone()
    };
    assert!(hosted(&base, "a").comparable_with(&hosted(&other, "a")));
    assert!(!hosted(&base, "a").comparable_with(&hosted(&base, "b")));
    assert!(!hosted(&base, "a").comparable_with(&base));
    let mut resized = hosted(&base, "a");
    resized.machine = "linux x86_64, 2 cores".into();
    assert!(!hosted(&base, "a").comparable_with(&resized));
}

#[test]
fn a_budget_judges_the_fastest_run_and_the_highest_count() {
    let time = |samples| Figure::new("t", Unit::Seconds, samples).with_budget(Bound::below(0.05));
    assert!(time(vec![0.09, 0.04]).meets_budget());
    assert!(!time(vec![0.09, 0.05]).meets_budget());
    assert!(!time(vec![]).meets_budget());
    let count = |samples| Figure::new("c", Unit::Count, samples).with_budget(Bound::at_most(0.0));
    assert!(count(vec![0.0, 0.0]).meets_budget());
    assert!(!count(vec![0.0, 1.0]).meets_budget());
    assert!(Figure::new("none", Unit::Count, vec![]).meets_budget());
}

#[test]
fn stats_of_no_runs_is_none() {
    assert_eq!(Stats::of(&[]), None);
}

#[test]
fn save_rejects_empty_or_path_traversal_labels() {
    let root = tempfile::tempdir().unwrap();
    for bad in ["", "../escape", "a/b", r"a\b"] {
        let mut rec = record(None);
        rec.label = bad.to_string();
        assert!(rec.save(root.path()).is_err(), "label: {bad:?}");
    }
}

#[test]
fn record_workspace_root_prefers_callers_checkout_from_current_dir() {
    const ENV_KEY: &str = "VLIE_TEST_BENCH_WS_PROBE";
    if let Ok(expected) = std::env::var(ENV_KEY) {
        let found = vlie_bench_harness::record::workspace_root().expect("workspace_root");
        assert_eq!(
            found.canonicalize().unwrap(),
            std::path::PathBuf::from(&expected).canonicalize().unwrap()
        );
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let nested = dir.path().join("nested/dir");
    std::fs::create_dir_all(dir.path().join("crates/tools/vlie-xtask")).unwrap();
    std::fs::write(
        dir.path().join("crates/tools/vlie-xtask/Cargo.toml"),
        "[package]\nname = \"vlie-xtask\"\n",
    )
    .unwrap();
    std::fs::create_dir_all(&nested).unwrap();

    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "record_workspace_root_prefers_callers_checkout_from_current_dir",
        ])
        .current_dir(&nested)
        .env(ENV_KEY, dir.path())
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "stdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(stdout.contains("1 passed"), "stdout:\n{stdout}");
}
