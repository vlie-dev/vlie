// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_bench_harness::record::Unit;
use vlie_bench_harness::servers::Description;
use vlie_bench_harness::{outcome::Outcome, servers::LaunchContext};
use vlie_bench_harness_tests::minimal_description;
use vlie_bench_servers::servers::record::{Kind, ScenarioResult};
use vlie_bench_servers::servers::{
    build_phase_seconds, choose, clear_state, merge, once, scratch_clone, start_from_no_model,
};

fn named(id: &str) -> Description {
    let mut desc = minimal_description();
    desc.id = id.to_string();
    desc
}

/// A run without a server it was asked for would pass for one that
/// measured it.
#[test]
fn servers_are_chosen_by_id_in_description_order() {
    let all = [named("jdtls"), named("vlie"), named("javacs")];
    for (asked, chosen) in [
        (&[] as &[&str], &["jdtls", "vlie", "javacs"] as &[&str]),
        (&["vlie"], &["vlie"]),
        (&["javacs", "jdtls"], &["jdtls", "javacs"]),
        (&["vlie", "vlie"], &["vlie"]),
    ] {
        let ids: Vec<String> = asked.iter().map(|i| (*i).to_string()).collect();
        let found: Vec<&str> = choose(&all, &ids)
            .unwrap()
            .iter()
            .map(|d| d.id.as_str())
            .collect();
        assert_eq!(found, chosen, "{asked:?}");
    }
    assert!(choose(&[], &[]).unwrap().is_empty());
}

#[test]
fn an_unknown_server_is_refused_beside_a_known_one() {
    let all = [named("jdtls"), named("vlie")];
    for asked in [["vlie", "JDTLS"], ["nope", "vlie"], ["vlie", ""]] {
        let ids: Vec<String> = asked.iter().map(|i| (*i).to_string()).collect();
        let error = choose(&all, &ids).unwrap_err().to_string();
        let unknown = asked.iter().find(|a| **a != "vlie").unwrap();
        assert!(error.contains(&format!("`{unknown}`")), "{error}");
        assert!(error.contains("jdtls, vlie"), "{error}");
    }
}

fn context(dir: &std::path::Path) -> LaunchContext {
    LaunchContext {
        install: dir.to_path_buf(),
        jdk: None,
        heap: String::new(),
        collector: String::new(),
        state: dir.join("state"),
        project: dir.join("project"),
        port: None,
    }
}

/// REQ-3935: a cold run starts from no state, so state that is still
/// there after the attempt to delete it is an error.
#[test]
fn state_is_deleted_or_the_run_is_not_cold() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = context(dir.path());
    let mut desc = minimal_description();
    desc.state.paths = vec!["{state}".to_string(), "{project}/.example".to_string()];
    // Neither is there yet.
    clear_state(&desc, &ctx).unwrap();
    std::fs::create_dir_all(ctx.state.join("index")).unwrap();
    std::fs::create_dir(&ctx.project).unwrap();
    std::fs::write(ctx.project.join(".example"), "").unwrap();
    std::fs::write(ctx.project.join("A.java"), "").unwrap();
    clear_state(&desc, &ctx).unwrap();
    assert!(!ctx.state.exists());
    assert!(!ctx.project.join(".example").exists());
    assert!(ctx.project.join("A.java").exists(), "only the named state");
    // A path that can't be looked at isn't known to be gone.
    std::fs::remove_dir_all(&ctx.project).unwrap();
    std::fs::write(&ctx.project, "").unwrap();
    let error = clear_state(&desc, &ctx).unwrap_err().to_string();
    assert!(error.contains(".example"), "{error}");
}

/// A link that stands for state goes, and what it points at stays.
#[cfg(unix)]
#[test]
fn a_linked_state_path_is_removed_without_its_target() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = context(dir.path());
    let target = dir.path().join("shared");
    std::fs::create_dir(&target).unwrap();
    std::os::unix::fs::symlink(&target, &ctx.state).unwrap();
    let mut desc = minimal_description();
    desc.state.paths = vec!["{state}".to_string()];
    clear_state(&desc, &ctx).unwrap();
    assert!(std::fs::symlink_metadata(&ctx.state).is_err());
    assert!(target.is_dir());
}

/// REQ-3931: a once-per-run figure names the events the catalog gives its
/// scenario, and the cache state it was measured in.
#[test]
fn a_once_figure_takes_its_events_from_the_catalog() {
    let passed = once("B2", "first syntax answer", "warm").passed(1.5);
    assert_eq!(passed.figure, "first syntax answer (warm)");
    assert_eq!(
        (passed.start.as_str(), passed.stop.as_str()),
        ("process spawn", "passing documentSymbol first byte")
    );
    assert_eq!((passed.unit, passed.kind), (Unit::Seconds, Kind::PerRun));
    assert_eq!(passed.runs, [vec![1.5]]);
    assert_eq!(passed.outcomes.count(Outcome::Passed), 1);
    assert!(passed.first_round.is_empty());
    let failed = once("B2", "first syntax answer", "cold").failed(Outcome::Crashed);
    assert_eq!(failed.runs, [Vec::<f64>::new()]);
    assert_eq!(failed.outcomes.count(Outcome::Crashed), 1);
    assert_eq!(failed.outcomes.total(), 1);
    let unknown = once("Z9", "nothing", "cold").passed(0.0);
    assert_eq!((unknown.start.as_str(), unknown.stop.as_str()), ("", ""));
}

#[test]
fn merging_keeps_each_runs_samples_apart() {
    let mut into = Vec::new();
    let first = once("B2", "first syntax answer", "cold").passed(1.0);
    merge(&mut into, vec![first], 0);
    let second = once("B2", "first syntax answer", "cold").passed(2.0);
    merge(&mut into, vec![second], 1);
    assert_eq!(into.len(), 1);
    assert_eq!(into[0].runs, vec![vec![1.0], vec![2.0]]);
    assert_eq!(into[0].outcomes.count(Outcome::Passed), 2);
}

/// A figure that a run didn't reach keeps its place, so the later run's
/// sample isn't read as the earlier one's.
#[test]
fn a_run_without_a_sample_keeps_its_place() {
    let mut into = Vec::new();
    let late = once("B3", "semantic", "cold").passed(3.0);
    merge(&mut into, vec![late], 2);
    assert_eq!(into[0].runs, [vec![], vec![], vec![3.0]]);
    let mut first_failed = once("B3", "semantic", "cold").failed(Outcome::Timeout);
    first_failed.first_round = vec![0.5];
    merge(&mut into, vec![first_failed], 4);
    assert_eq!(into[0].runs, [vec![], vec![], vec![3.0], vec![], vec![]]);
    assert_eq!(into[0].first_round, [0.5]);
    assert_eq!(into[0].outcomes.count(Outcome::Passed), 1);
    assert_eq!(into[0].outcomes.count(Outcome::Timeout), 1);
}

#[test]
fn only_the_same_scenario_and_figure_are_merged() {
    let mut into = Vec::new();
    let row = |id, figure| once(id, figure, "cold").passed(1.0);
    merge(
        &mut into,
        vec![row("B2", "a"), row("B3", "a"), row("B2", "b")],
        0,
    );
    merge(&mut into, vec![row("B2", "a"), row("B2", "a")], 0);
    let found: Vec<(&str, &str, usize)> = into
        .iter()
        .map(|r| (r.id.as_str(), r.figure.as_str(), r.runs[0].len()))
        .collect();
    assert_eq!(
        found,
        [
            ("B2", "a (cold)", 3),
            ("B3", "a (cold)", 1),
            ("B2", "b (cold)", 1)
        ]
    );
}

fn cold_milestones() -> Vec<ScenarioResult> {
    let mut results = Vec::new();
    for (run, seconds) in [(0, 9.0), (1, 10.0)] {
        let semantic = once("B3", "first semantic answer", "cold").passed(seconds);
        let warm = once("B3", "first semantic answer", "warm").passed(1.0);
        merge(&mut results, vec![semantic, warm], run);
    }
    results
}

fn totals(results: &[ScenarioResult]) -> Vec<&ScenarioResult> {
    results.iter().filter(|r| r.id == "A8").collect()
}

/// REQ-3939: a server that reads a prepared model starts its clock at the
/// preparation, so A7 is added to each cold milestone and no warm one.
#[test]
fn a_model_servers_cold_milestones_include_its_preparation() {
    let mut results = cold_milestones();
    results.push(once("A7", "model preparation", "cold").passed(20.0));
    // REQ-3983: the build phase is a part of A7, not another 5 s of it.
    results.push(once("A7", "of which the Maven build phase", "cold").passed(5.0));
    start_from_no_model(&mut results, true);
    let totals = totals(&results);
    assert_eq!(totals.len(), 1);
    assert_eq!(
        totals[0].figure,
        "first semantic answer, from no model (cold)"
    );
    assert_eq!(totals[0].runs, vec![vec![29.0], vec![30.0]]);
    assert_eq!(totals[0].start, "import start");
    assert_eq!(totals[0].stop, "passing definition first byte");
    assert_eq!(totals[0].outcomes.count(Outcome::Passed), 2);
}

/// Only the five milestones after `initialize` have a total: the answer to
/// `initialize` needs no model, and memory and shutdown aren't milestones.
#[test]
fn each_milestone_after_initialize_has_a_total() {
    let mut results: Vec<ScenarioResult> = ["B1", "B2", "B3", "B4", "B5", "B6", "N1", "A1", "A6"]
        .iter()
        .map(|id| once(id, id, "cold").passed(1.0))
        .collect();
    start_from_no_model(&mut results, false);
    let figures: Vec<&str> = totals(&results).iter().map(|r| r.figure.as_str()).collect();
    let expected: Vec<String> = ["B2", "B3", "B4", "B5", "B6"]
        .iter()
        .map(|id| format!("{id}, from no model (cold)"))
        .collect();
    assert_eq!(figures, expected);
}

/// A server that imports inside its startup already has the import in
/// its milestones, so they are repeated as they are.
#[test]
fn a_self_importing_servers_milestones_are_repeated_unchanged() {
    let mut results = cold_milestones();
    results.push(once("A7", "model preparation", "cold").passed(20.0));
    start_from_no_model(&mut results, false);
    let totals = totals(&results);
    assert_eq!(totals.len(), 1);
    assert_eq!(totals[0].runs, vec![vec![9.0], vec![10.0]]);
    assert_eq!(totals[0].start, "process spawn");
}

/// The sum is unknown without the preparation's time.
#[test]
fn a_failed_or_missing_preparation_leaves_no_total() {
    let failed = once("A7", "model preparation", "cold").failed(Outcome::Error);
    for preparation in [Some(failed), None] {
        let mut results = cold_milestones();
        results.extend(preparation.clone());
        let before = results.len();
        start_from_no_model(&mut results, true);
        assert_eq!(results.len(), before, "{preparation:?}");
    }
}

#[test]
fn a_milestone_a_run_missed_stays_missed_in_its_total() {
    let mut results = Vec::new();
    merge(
        &mut results,
        vec![once("B5", "indexed", "cold").failed(Outcome::Timeout)],
        0,
    );
    merge(
        &mut results,
        vec![once("B5", "indexed", "cold").passed(2.0)],
        1,
    );
    results.push(once("A7", "model preparation", "cold").passed(3.0));
    start_from_no_model(&mut results, true);
    let totals = totals(&results);
    assert_eq!(totals[0].runs, vec![vec![], vec![5.0]]);
    assert_eq!(totals[0].outcomes.count(Outcome::Timeout), 1);
    assert_eq!(totals[0].outcomes.count(Outcome::Passed), 1);
}

/// REQ-3983: the lines `vlie sync` writes, as `vlie-sync-maven` formats them.
#[test]
fn the_build_phase_seconds_are_read_from_the_sync_line() {
    for (output, seconds) in [
        (
            "Syncing project at /p...\nMaven build phase: ran test-compile, 8.7 s\n",
            Some(8.7),
        ),
        ("Maven build phase: ran compile, 0.0 s\r\n", Some(0.0)),
        (
            "Maven build phase: ran test-compile (failed) then compile (succeeded), 61.2 s",
            Some(61.2),
        ),
        (
            "Maven build phase: skipped, built since the last change",
            Some(0.0),
        ),
        (
            "Maven build phase: ran compile, 1.0 s\nMaven build phase: ran compile, 2.0 s",
            Some(1.0),
        ),
        ("Syncing project at /p...\n", None),
        ("", None),
        ("  Maven build phase: ran compile, 1.0 s", None),
        ("Maven build phase: ran compile", None),
        ("Maven build phase: ran compile, 1.0", None),
        ("Maven build phase: ran compile, soon s", None),
        ("Maven build phase: failed, 1.0 s", None),
    ] {
        assert_eq!(build_phase_seconds(output), seconds, "{output:?}");
    }
}

#[test]
fn a_scratch_clone_replaces_the_previous_one() {
    let dir = tempfile::tempdir().unwrap();
    let from = dir.path().join("from");
    std::fs::create_dir_all(&from).unwrap();
    std::fs::write(from.join("A.java"), "class A {}").unwrap();
    let to = dir.path().join("work/to");
    scratch_clone(&from, &to).unwrap();
    std::fs::write(to.join("edited.java"), "x").unwrap();
    scratch_clone(&from, &to).unwrap();
    assert!(to.join("A.java").is_file());
    assert!(!to.join("edited.java").exists());
}
