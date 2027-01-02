// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};

use serde_json::json;
use vlie_xtask_verify::verify::coverage_plan::{CrateInfo, Mode, Plan, Suite, Work};
use vlie_xtask_verify::verify::jobs::{TestTool, subjects};

#[test]
fn coverage_inventory_distinguishes_root_sources_and_companion_packages() {
    assert_eq!(CrateInfo::default().prefix(), "src/");
    let info = CrateInfo {
        dir: "tests/crates/vlie-xtask-verify-tests".to_owned(),
        test_crate: true,
        test_dependencies: BTreeSet::from(["vlie-xtask-verify".to_owned()]),
        ..CrateInfo::default()
    };
    assert_eq!(info.prefix(), "tests/crates/vlie-xtask-verify-tests/");
    let encoded = serde_json::to_value(info).unwrap();
    assert_eq!(encoded["analysis"], false);
    assert_eq!(encoded["test_crate"], true);
    assert_eq!(encoded["test_dependencies"], json!(["vlie-xtask-verify"]));
    let mut encoded = encoded;
    encoded.as_object_mut().unwrap().remove("test_dependencies");
    assert!(
        serde_json::from_value::<CrateInfo>(encoded)
            .unwrap()
            .test_dependencies
            .is_empty()
    );
}

#[test]
fn coverage_plan_round_trips_distinct_unit_and_gold_work() {
    let unit = Work::Unit {
        crates: vec!["owner-tests".to_owned()],
    };
    assert_eq!(
        serde_json::to_value(&unit).unwrap(),
        json!({"kind":"unit", "crates":["owner-tests"]})
    );
    let gold = Work::Gold {
        suite: Suite::Layers,
        language: "java".to_owned(),
        shard: 2,
        shards: 3,
    };
    let value = serde_json::to_value(&gold).unwrap();
    assert_eq!(value["kind"], "gold");
    assert_eq!(value["suite"], "layers");
    assert_eq!(serde_json::from_value::<Work>(value).unwrap(), gold);
    assert_eq!(Suite::Diagnostics.name(), "diagnostics");
    assert_eq!(Suite::Layers.name(), "layers");
    assert_eq!(Suite::Pipeline.name(), "pipeline");
    let plan = Plan {
        commit: "commit".to_owned(),
        tree: "tree".to_owned(),
        mode: Mode::Changed,
        jobs: vec![],
        crates: BTreeMap::new(),
    };
    let value = serde_json::to_value(&plan).unwrap();
    assert_eq!(value["mode"], "changed");
    assert_eq!(
        serde_json::from_value::<Plan>(value).unwrap().mode,
        Mode::Changed
    );
    assert_eq!(serde_json::to_value(Mode::Full).unwrap(), "full");
}

#[test]
fn diagnostic_subjects_use_stable_topic_number_and_report_unknown_topics() {
    let topics = BTreeMap::from([(0, "Lexical".to_owned()), (28, "Documentation".to_owned())]);
    assert_eq!(
        subjects::topic_for(&topics, "tests/diagnostics/java/00-lexical/A.java").unwrap(),
        "Lexical"
    );
    assert_eq!(
        subjects::topic_for(&topics, "tests/diagnostics/kotlin/28-documentation/B.kt").unwrap(),
        "Documentation"
    );
    assert!(
        subjects::topic_for(&topics, "tests/diagnostics/java/99-unknown/C.java")
            .unwrap_err()
            .to_string()
            .contains("no gold subject")
    );
    assert!(subjects::topic_for(&topics, "tests/diagnostics/java").is_err());
    assert!(subjects::topic_for(&topics, "tests/diagnostics/java/words/C.java").is_err());
}

#[test]
fn job_tools_use_the_corresponding_toolchain_names() {
    for (tool, mise, sync) in [
        (TestTool::Android, None, None),
        (TestTool::Bazel, Some("bazel"), None),
        (TestTool::Gold, None, None),
        (TestTool::Gradle, Some("gradle"), None),
        (TestTool::Gradle5, None, Some("gradle")),
        (TestTool::Jdk, None, None),
        (TestTool::Jdk11, None, Some("java")),
        (TestTool::Kotlinc, Some("kotlin"), None),
        (TestTool::Maven, Some("maven"), None),
        (TestTool::Rust, None, None),
    ] {
        assert_eq!(tool.mise(), mise);
        assert_eq!(tool.sync_toolchain(), sync);
    }
}

#[test]
fn gold_inventory_names_every_fixture_once_in_each_applicable_division() {
    use std::path::Path;
    use vlie_test_mocks::xtask_effects::MemoryFileSystem;
    use vlie_xtask_verify::verify::coverage_plan::gold_inventory_with;

    let root = Path::new("repo");
    let mut fs = MemoryFileSystem::default();
    for path in [
        "tests/diagnostics/java/01-syntax/A.java",
        "tests/diagnostics/kotlin/01-syntax/B.kts",
        "tests/pipeline/java/01-expressions/C.java",
        "tests/layers/cst/kotlin/D.kt",
        "tests/layers/parse/java/Nested/E.java",
        "tests/layers/cst/kotlin/D.kt.gold",
        "tests/diagnostics/java/README.md",
        "tests/commands/check/Nested/example.json",
        "tests/commands/check/Nested/README.md",
    ] {
        fs.put_file(root.join(path), b"");
    }
    fs.put_symlink(root.join("tests/layers/cst/kotlin/link.kt"), "D.kt");
    fs.put_symlink(
        root.join("tests/commands/check/Nested/link.json"),
        "example.json",
    );
    let wanted = [
        "diagnostics:java:tests/diagnostics/java/01-syntax/A.java",
        "diagnostics:kotlin:tests/diagnostics/kotlin/01-syntax/B.kts",
        "pipeline:java:tests/pipeline/java/01-expressions/C.java",
        "layers:kotlin:tests/layers/cst/kotlin/D.kt",
        "layers:java:tests/layers/parse/java/Nested/E.java",
        "commands:independent:tests/commands/check/Nested/example.json",
    ];
    let inventory = gold_inventory_with(root, &fs).unwrap();
    assert_eq!(inventory["all"], BTreeSet::from(wanted.map(str::to_owned)));
    assert_eq!(
        inventory["kind:diagnostics"],
        BTreeSet::from([wanted[0], wanted[1]].map(str::to_owned))
    );
    assert_eq!(
        inventory["kind:pipeline"],
        BTreeSet::from([wanted[2]].map(str::to_owned))
    );
    assert_eq!(
        inventory["kind:layers"],
        BTreeSet::from([wanted[3], wanted[4]].map(str::to_owned))
    );
    assert_eq!(
        inventory["language:java"],
        BTreeSet::from([wanted[0], wanted[2], wanted[4]].map(str::to_owned))
    );
    assert_eq!(
        inventory["language:kotlin"],
        BTreeSet::from([wanted[1], wanted[3]].map(str::to_owned))
    );
    assert_eq!(
        inventory["kind:commands"],
        BTreeSet::from([wanted[5]].map(str::to_owned))
    );
    assert_eq!(
        inventory["language:independent"],
        BTreeSet::from([wanted[5]].map(str::to_owned))
    );
    assert_eq!(inventory.len(), 8);
    let mut empty = MemoryFileSystem::default();
    for tree in ["tests/diagnostics", "tests/pipeline", "tests/layers"] {
        empty.put_directory(root.join(tree));
    }
    assert!(gold_inventory_with(root, &empty).unwrap().is_empty());
    empty.set_failure(
        vlie_test_mocks::xtask_effects::FileOperation::Children,
        root.join("tests/layers"),
        std::io::ErrorKind::PermissionDenied,
    );
    assert!(
        gold_inventory_with(root, &empty)
            .unwrap_err()
            .to_string()
            .contains("listing tests/layers")
    );
}
