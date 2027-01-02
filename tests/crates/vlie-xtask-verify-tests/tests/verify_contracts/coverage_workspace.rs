// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Output;
use vlie_test_mocks::xtask_effects::MemoryFileSystem;
use vlie_test_mocks::xtask_external::{ScriptedCalls, exit_status};
use vlie_xtask_core::filesystem::{OsFiles, ReadFileSystem, effects::FileSystem};
use vlie_xtask_verify::verify::{
    coverage_plan::{self, Mode},
    graph::WorkspaceGraph,
};

fn write(fs: &mut MemoryFileSystem, root: &Path, path: &str, text: &str) {
    fs.put_file(root.join(path), text);
}

fn output(text: &str) -> std::io::Result<Output> {
    Ok(Output {
        status: exit_status(0),
        stdout: text.as_bytes().to_vec(),
        stderr: Vec::new(),
    })
}

fn plan(root: &Path, fs: &impl FileSystem, mode: Mode, changes: &str) -> Value {
    let mut responses = Vec::new();
    if mode == Mode::Changed {
        responses.extend([output(""), output(changes)]);
        if !matches!(changes, "Cargo.toml\0" | "Cargo.lock\0") {
            responses.extend([output("base\n"), output(""), output("")]);
        }
    }
    responses.push(output("commit\ntree\n"));
    let mut script = ScriptedCalls::new(responses);
    let planned = coverage_plan::from_workspace_with(root, mode, fs, "", |args| {
        script
            .call(args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>())
            .unwrap()
    })
    .unwrap();
    serde_json::to_value(planned).unwrap()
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
    let root = Path::new("workspace");
    let mut fs = MemoryFileSystem::default();
    write(
        &mut fs,
        root,
        "Cargo.toml",
        "[package]\nname = \"vlie\"\n[workspace]\nmembers = [\"crates/new\", \"crates/tools\"]\n",
    );
    write(&mut fs, root, "Cargo.lock", "# fixture\n");
    write(
        &mut fs,
        root,
        "crates/new/Cargo.toml",
        "[package]\nname = \"new\"\n",
    );
    write(&mut fs, root, "crates/new/tests/it.rs", "");
    write(
        &mut fs,
        root,
        "crates/tools/Cargo.toml",
        "[package]\nname = \"tools\"\n[package.metadata.vlie]\ntest-crate = true\ntest-tools = [\"maven\"]\n",
    );
    for tree in ["diagnostics", "pipeline"] {
        write(&mut fs, root, &format!("tests/{tree}/java/01-a/A.java"), "");
        write(&mut fs, root, &format!("tests/{tree}/kotlin/01-a/A.kt"), "");
    }
    write(&mut fs, root, "tests/layers/cst/java/A.java", "");
    write(&mut fs, root, "tests/layers/cst/java/A.java.cst.gold", "");
    write(&mut fs, root, "tests/layers/cst/kotlin/A.kt", "");
    write(&mut fs, root, "tests/layers/cst/kotlin/A.kt.cst.gold", "");
    write(
        &mut fs,
        root,
        ".config/test-jobs.toml",
        "[[group]]\nname = 'New language contracts'\npackages = ['new', 'vlie']\n[[group]]\nname = 'Tool contracts'\npackages = ['tools']\n[[gold]]\nname = 'lexical rules'\ndiagnostics = [1]\n",
    );
    let full = plan(root, &fs, Mode::Full, "");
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
            "New language contracts",
            "Tool contracts",
            "Gold diagnostics / Java: lexical rules",
            "Gold diagnostics / Kotlin: lexical rules",
            "Gold layers / Java",
            "Gold layers / Kotlin",
            "Gold pipeline / Java",
            "Gold pipeline / Kotlin"
        ]
    );
    assert_eq!(jobs[0]["kind"], "unit");
    assert_eq!(jobs[0]["crates"], json!(["new", "vlie"]));
    write(&mut fs, root, "crates/new/tests/it.rs", "// edit\n");
    let changed = plan(root, &fs, Mode::Changed, "crates/new/tests/it.rs\0");
    assert_eq!(changed["mode"], "changed");
    assert_eq!(unit_packages(&changed), BTreeSet::from(["new".to_owned()]));
    for file in ["Cargo.toml", "Cargo.lock"] {
        let source = fs.read_text(&root.join(file)).unwrap();
        write(
            &mut fs,
            root,
            file,
            &format!("{source}\n# root dependency edit\n"),
        );
        assert_eq!(
            unit_packages(&plan(root, &fs, Mode::Changed, &format!("{file}\0"))),
            BTreeSet::from(["new".to_owned(), "tools".to_owned(), "vlie".to_owned()])
        );
    }
}

#[test]
fn many_crates_keep_their_named_subjects() {
    let root = Path::new("workspace");
    let mut fs = MemoryFileSystem::default();
    write(
        &mut fs,
        root,
        "Cargo.toml",
        "[package]\nname = 'root'\n[workspace]\nmembers = ['crates/a', 'crates/b']\n",
    );
    for name in ["a", "b"] {
        write(
            &mut fs,
            root,
            &format!("crates/{name}/Cargo.toml"),
            &format!("[package]\nname = '{name}'\n"),
        );
    }
    write(
        &mut fs,
        root,
        ".config/test-jobs.toml",
        "gold = []\n[[group]]\nname = 'Language'\npackages = ['a', 'b']\n[[group]]\nname = 'Root'\npackages = ['root']\n",
    );
    for tree in ["tests/diagnostics", "tests/pipeline", "tests/layers"] {
        fs.put_directory(root.join(tree));
    }
    let full = plan(root, &fs, Mode::Full, "");
    assert_eq!(
        unit_packages(&full),
        ["a", "b", "root"].map(str::to_owned).into()
    );
    assert_eq!(full["jobs"][0]["name"], "Language");
    assert_eq!(full["jobs"][0]["crates"], json!(["a", "b"]));
}

#[test]
fn the_repository_is_planned_whole() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()
        .unwrap();
    let graph = WorkspaceGraph::load(&root).expect("the manifests");
    let full = plan(&root, &OsFiles, Mode::Full, "");
    assert_eq!(
        full["crates"]
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect::<BTreeSet<_>>(),
        graph.all_packages
    );
    for tools in ["vlie-gold", "vlie-testsuite", "vlie-test-support"] {
        assert_eq!(full["crates"][tools]["test_crate"], true, "{tools}");
    }
    assert_eq!(full["crates"]["vlie-inference-bodies"]["analysis"], true);
    assert_eq!(full["crates"]["vlie-xtask"]["analysis"], false);
}

#[test]
fn coverage_rejects_unavailable_git_and_unowned_fixture_topics() {
    let root = Path::new("workspace");
    let mut fs = MemoryFileSystem::default();
    write(
        &mut fs,
        root,
        "Cargo.toml",
        "[package]\nname = 'root'\n[workspace]\nmembers = []\n",
    );
    write(
        &mut fs,
        root,
        ".config/test-jobs.toml",
        "gold = []\n[[group]]\nname = 'Root'\npackages = ['root']\n",
    );
    for tree in ["tests/diagnostics", "tests/pipeline", "tests/layers"] {
        fs.put_directory(root.join(tree));
    }
    let error = coverage_plan::from_workspace_with(root, Mode::Changed, &fs, "", |_| {
        Err(std::io::Error::other("git unavailable"))
    })
    .unwrap_err();
    assert!(error.to_string().contains("git cannot tell what changed"));
    let error =
        coverage_plan::from_workspace_with(root, Mode::Full, &fs, "", |_| output("only-commit\n"))
            .unwrap_err();
    assert!(error.to_string().contains("git can't name the commit"));
    fs.put_file(root.join("tests/diagnostics/java/99-unknown/A.java"), b"");
    let error =
        coverage_plan::from_workspace_with(root, Mode::Full, &fs, "", |_| output("commit\ntree\n"))
            .unwrap_err();
    assert!(error.to_string().contains("has no gold subject"));
}

#[test]
fn command_gold_fixture_changes_have_one_separate_coverage_subject() {
    let root = Path::new("workspace");
    let mut fs = MemoryFileSystem::default();
    write(
        &mut fs,
        root,
        "Cargo.toml",
        "[package]\nname = 'vlie'\n[workspace]\nmembers = ['tests/crates/vlie-tests', 'tests/crates/vlie-testsuite']\n",
    );
    write(
        &mut fs,
        root,
        "tests/crates/vlie-tests/Cargo.toml",
        "[package]\nname = 'vlie-tests'\n",
    );
    write(
        &mut fs,
        root,
        "tests/crates/vlie-testsuite/Cargo.toml",
        "[package]\nname = 'vlie-testsuite'\n[[test]]\nname = 'commands'\nharness = false\n",
    );
    write(
        &mut fs,
        root,
        ".config/test-jobs.toml",
        "command_gold = 'Gold commands'\ngold = []\n[[group]]\nname = 'Client'\npackages = ['vlie', 'vlie-tests', 'vlie-testsuite']\n",
    );
    for tree in ["tests/diagnostics", "tests/pipeline", "tests/layers"] {
        fs.put_directory(root.join(tree));
    }
    let fixture = "tests/commands/exit_codes/example.json";
    write(&mut fs, root, fixture, "{}");
    write(
        &mut fs,
        root,
        "tests/commands/exit_codes/readme.txt",
        "not a fixture",
    );
    let identities = BTreeSet::from([format!("commands:independent:{fixture}")]);
    let inventory = coverage_plan::gold_inventory_with(root, &fs).unwrap();
    assert_eq!(inventory["kind:commands"], identities);
    assert_eq!(inventory["language:independent"], identities);
    for mode in [Mode::Full, Mode::Changed] {
        let planned = plan(root, &fs, mode, &format!("{fixture}\0"));
        let gold: Vec<_> = planned["jobs"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|job| job["kind"] == "gold")
            .collect();
        assert_eq!(gold.len(), 1);
        assert_eq!(gold[0]["name"], "Gold commands");
        assert_eq!(gold[0]["suite"], "commands");
        assert_eq!(gold[0]["language"], "independent");
        assert_eq!(gold[0]["gold_fixtures"], json!([fixture]));
        assert_eq!(gold[0]["tools"], json!(["jdk"]));
        if mode == Mode::Changed {
            assert!(unit_packages(&planned).is_empty());
        }
        assert_eq!(
            planned["crates"]["vlie-testsuite"]["integration_targets"],
            json!([])
        );
    }
    write(&mut fs, root, "src/lib.rs", "// client changed");
    let changed = plan(root, &fs, Mode::Changed, "src/lib.rs\0");
    assert!(unit_packages(&changed).contains("vlie"));
    assert!(
        changed["jobs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|job| job["name"] == "Gold commands")
    );
    write(&mut fs, root, "README.md", "Unrelated prose");
    let changed = plan(root, &fs, Mode::Changed, "README.md\0");
    assert!(
        changed["jobs"]
            .as_array()
            .unwrap()
            .iter()
            .all(|job| job["name"] != "Gold commands")
    );
    let config = fs.read_text(&root.join(".config/test-jobs.toml")).unwrap();
    write(
        &mut fs,
        root,
        ".config/test-jobs.toml",
        &config.replace("Gold commands", "Client"),
    );
    let error = coverage_plan::from_workspace_with(root, Mode::Full, &fs, "", |_| {
        panic!("a duplicate subject must fail before reading Git")
    })
    .unwrap_err();
    assert!(error.to_string().contains("duplicate job name Client"));
}
