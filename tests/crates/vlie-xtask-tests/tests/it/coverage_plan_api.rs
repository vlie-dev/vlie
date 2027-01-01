// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Coverage planning for the current package graph and a scratch Git change.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};
use vlie_xtask_verify::verify::coverage_plan::{self, Mode};
use vlie_xtask_verify::verify::graph::WorkspaceGraph;

fn write(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args([
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=.no-hooks",
        ])
        .args(args)
        .current_dir(root)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
}

fn commit(root: &Path) {
    git(root, &["add", "."]);
    git(root, &["commit", "--allow-empty", "-qm", "fixture"]);
}

fn plan(root: &Path, mode: &str) -> Value {
    let mode = if mode == "full" {
        Mode::Full
    } else {
        Mode::Changed
    };
    serde_json::to_value(coverage_plan::from_checkout(root, mode).unwrap()).unwrap()
}

fn unit_packages(plan: &Value) -> BTreeSet<String> {
    plan["jobs"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|job| job["kind"] == "unit")
        .flat_map(|job| job["crates"].as_array().unwrap())
        .map(|name| name.as_str().unwrap().to_owned())
        .collect()
}

/// The names come from manifests and trees alone, including new test owners.
#[test]
fn a_new_crate_and_a_new_test_crate_are_planned_by_themselves() {
    let checkout = tempfile::tempdir().unwrap();
    let root = checkout.path();
    write(
        root,
        "Cargo.toml",
        "[package]\nname = \"vlie\"\n[workspace]\nmembers = [\"crates/new\", \"crates/tools\"]\n",
    );
    write(root, "Cargo.lock", "# fixture\n");
    write(root, "crates/new/Cargo.toml", "[package]\nname = \"new\"\n");
    write(root, "crates/new/tests/it.rs", "");
    write(
        root,
        "crates/tools/Cargo.toml",
        "[package]\nname = \"tools\"\n[package.metadata.vlie]\ntest-crate = true\ntest-tools = [\"maven\"]\n",
    );
    for tree in ["diagnostics", "pipeline"] {
        write(root, &format!("tests/{tree}/java/01-a/A.java"), "");
    }
    write(root, "tests/layers/cst/kotlin/A.kt", "");
    write(root, "tests/layers/cst/kotlin/A.kt.cst.gold", "");
    git(root, &["init", "-q"]);
    commit(root);
    let full = plan(root, "full");
    assert_eq!(full["crates"]["tools"]["test_crate"], true);
    assert_eq!(full["crates"]["new"]["test_crate"], false);
    assert_eq!(full["crates"]["new"]["integration_targets"], json!(["it"]));
    let jobs = full["jobs"].as_array().unwrap();
    let names: Vec<_> = jobs
        .iter()
        .map(|job| job["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "unit-1-of-1",
            "unit-tools",
            "gold-diagnostics-java-1-of-1",
            "gold-layers-kotlin-1-of-1",
            "gold-pipeline-java-1-of-1"
        ]
    );
    assert_eq!(jobs[0]["kind"], "unit");
    assert_eq!(jobs[0]["crates"], json!(["new", "vlie"]));
    let saving: Vec<_> = jobs
        .iter()
        .filter(|job| job["save-cache"] == true)
        .map(|job| job["name"].as_str().unwrap())
        .collect();
    assert_eq!(saving, ["gold-diagnostics-java-1-of-1"]);
    write(root, "crates/new/tests/it.rs", "// edit\n");
    commit(root);
    let changed = plan(root, "changed");
    assert_eq!(changed["mode"], "changed");
    assert_eq!(
        changed["jobs"].as_array().unwrap().len(),
        1,
        "no gold on a pull request"
    );
    assert_eq!(unit_packages(&changed), BTreeSet::from(["new".to_owned()]));
    for file in ["Cargo.toml", "Cargo.lock"] {
        let source = fs::read_to_string(root.join(file)).unwrap();
        write(root, file, &format!("{source}\n# root dependency edit\n"));
        commit(root);
        assert_eq!(
            unit_packages(&plan(root, "changed")),
            BTreeSet::from(["new".to_owned(), "tools".to_owned(), "vlie".to_owned()])
        );
    }
}

#[test]
fn many_crates_are_divided_among_a_few_jobs() {
    for (count, jobs) in [(0_usize, 0), (4, 1), (5, 2), (33, 9), (100, 12)] {
        let checkout = tempfile::tempdir().unwrap();
        let root = checkout.path();
        let expected: Vec<_> = (0..count).map(|n| format!("c{n:02}")).collect();
        let members: Vec<_> = expected
            .iter()
            .skip(1)
            .map(|name| format!("crates/{name}"))
            .collect();
        let root_name = expected.first().map_or("empty", String::as_str);
        write(
            root,
            "Cargo.toml",
            &format!(
                "[package]\nname = {root_name:?}\n[workspace]\nmembers = {}\n",
                json!(members)
            ),
        );
        for name in expected.iter().skip(1) {
            write(
                root,
                &format!("crates/{name}/Cargo.toml"),
                &format!("[package]\nname = {name:?}\n"),
            );
        }
        for tree in ["tests/diagnostics", "tests/pipeline", "tests/layers"] {
            fs::create_dir_all(root.join(tree)).unwrap();
        }
        git(root, &["init", "-q"]);
        commit(root);
        let planned = if count == 0 {
            commit(root);
            plan(root, "changed")
        } else {
            plan(root, "full")
        };
        let parts = planned["jobs"].as_array().unwrap();
        assert_eq!(parts.len(), jobs, "{count} crates");
        let mut measured = Vec::new();
        for part in parts {
            assert_eq!(part["kind"], "unit");
            let crates = part["crates"].as_array().unwrap();
            assert!(crates.len() <= count.div_ceil(jobs), "{}", part["name"]);
            measured.extend(crates.iter().map(|name| name.as_str().unwrap().to_owned()));
        }
        measured.sort();
        assert_eq!(measured, expected, "each crate once");
    }
}

#[test]
fn coverage_jobs_balance_dependency_weight_instead_of_crate_count() {
    let checkout = tempfile::tempdir().unwrap();
    let root = checkout.path();
    let names = ["a", "b", "c", "d", "e"];
    let lower: Vec<_> = (0..10).map(|n| format!("dep{n}")).collect();
    let members: Vec<_> = names
        .iter()
        .map(|name| format!("crates/{name}"))
        .chain(lower.iter().map(|name| format!("crates/{name}")))
        .collect();
    write(
        root,
        "Cargo.toml",
        &format!(
            "[package]\nname = \"root\"\n[workspace]\nmembers = {}\n",
            json!(members)
        ),
    );
    for name in &lower {
        write(
            root,
            &format!("crates/{name}/Cargo.toml"),
            &format!("[package]\nname = {name:?}\n"),
        );
    }
    // The dependency closure includes the measured crate, and the planner adds
    // one for the measurement itself. These are weights 12, 8, 5, 3 and 2.
    for (name, count) in names.into_iter().zip([10, 6, 3, 1, 0]) {
        let mut manifest = format!("[package]\nname = {name:?}\n[dependencies]\n");
        for dep in &lower[..count] {
            manifest.push_str(&format!("{dep} = {{ path = \"../{dep}\" }}\n"));
        }
        write(root, &format!("crates/{name}/Cargo.toml"), &manifest);
        write(
            root,
            &format!("crates/{name}/src/lib.rs"),
            "fn initial() {}\n",
        );
    }
    git(root, &["init", "-q"]);
    commit(root);
    for name in names {
        write(
            root,
            &format!("crates/{name}/src/lib.rs"),
            "fn changed() {}\n",
        );
    }
    commit(root);
    let planned = plan(root, "changed");
    let parts: Vec<_> = planned["jobs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|job| job["crates"].clone())
        .collect();
    assert_eq!(parts, [json!(["a", "d"]), json!(["b", "c", "e"])]);
}

#[test]
fn the_repository_is_planned_whole() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()
        .unwrap();
    let graph = WorkspaceGraph::load(&root).expect("the manifests");
    let full = plan(&root, "full");
    let kinds: BTreeSet<_> = full["jobs"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|job| job["kind"] == "gold")
        .map(|job| {
            (
                job["suite"].as_str().unwrap(),
                job["language"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(unit_packages(&full), graph.all_packages);
    assert_eq!(kinds.len(), 6, "{kinds:?}");
    for tools in ["vlie-gold", "vlie-testsuite", "vlie-test-support"] {
        assert_eq!(full["crates"][tools]["test_crate"], true, "{tools}");
    }
    assert_eq!(full["crates"]["vlie-inference-bodies"]["analysis"], true);
    assert_eq!(full["crates"]["vlie-xtask"]["analysis"], false);
}
