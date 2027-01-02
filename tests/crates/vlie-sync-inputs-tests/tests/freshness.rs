// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::path::PathBuf;

use vlie_project_model::{MODEL_FEATURES, ProjectConfig};
use vlie_sync_inputs::freshness::{check_model_from, compare_from, stale_anchors_from};
use vlie_sync_inputs::{Freshness, InputChange, StaleInput};
use vlie_test_mocks::MemoryWorkspaceSource;
use vlie_test_support as _;

fn model(hashes: Option<&BTreeMap<String, String>>, features: u32) -> ProjectConfig {
    serde_json::from_value(serde_json::json!({
        "version": 4, "modules": [], "model_features": features, "build_files": hashes,
    }))
    .unwrap()
}

fn root() -> PathBuf {
    std::path::absolute("virtual-freshness").unwrap()
}

#[test]
fn a_recorded_input_no_longer_discovered_reports_its_actual_read_state() {
    let root = root();
    let mut source = MemoryWorkspaceSource::new(root.clone());
    source.file(root.join("applied.txt"), "previously applied");
    source.unreadable(root.join("denied.txt"));
    source.special(root.join("special.txt"));
    let expected = [
        ("applied.txt", InputChange::Changed),
        ("denied.txt", InputChange::Unreadable),
        ("missing.txt", InputChange::Deleted),
        ("special.txt", InputChange::NotRegular),
    ];
    let recorded = model(
        Some(
            &expected
                .iter()
                .map(|(name, _)| (name.to_string(), "old".into()))
                .collect(),
        ),
        MODEL_FEATURES,
    );
    let actual = compare_from(&source, &root, &recorded, &BTreeMap::new());
    assert_eq!(
        actual.changed(),
        expected.map(|(name, change)| StaleInput {
            path: root.join(name),
            change
        })
    );
}

#[test]
fn freshness_distinguishes_unknown_legacy_and_current_models_before_hash_drift() {
    let root = root();
    let mut source = MemoryWorkspaceSource::new(root.clone());
    source.file(root.join("settings.gradle"), "");
    source.file(root.join(".vlie.toml"), "schema_version = 1");
    let (freshness, inputs) = check_model_from(&source, &root, None);
    assert_eq!(freshness, Freshness::Unknown);
    assert!(inputs.contains_file(&root.join("settings.gradle")));
    assert!(inputs.contains_file(&root.join(".vlie/project.json")));
    let stale_model = [StaleInput {
        path: root.join(".vlie/project.json"),
        change: InputChange::Changed,
    }];
    assert_eq!(
        check_model_from(&source, &root, Some(&model(None, MODEL_FEATURES)))
            .0
            .changed(),
        stale_model
    );
    let (states, _) = vlie_sync_inputs::hashes::build_files_and_inputs_from(&source, &root, None);
    let hashes = vlie_sync_inputs::hashes::digests(&states);
    let current = model(Some(&hashes), MODEL_FEATURES);
    assert_eq!(
        check_model_from(&source, &root, Some(&current)).0,
        Freshness::Current
    );
    let legacy = model(Some(&hashes), MODEL_FEATURES - 1);
    assert_eq!(
        check_model_from(&source, &root, Some(&legacy)).0.changed(),
        stale_model
    );
    source.file(root.join("settings.gradle"), "rootProject.name = 'changed'");
    assert_eq!(
        check_model_from(&source, &root, Some(&legacy)).0.changed(),
        [StaleInput {
            path: root.join("settings.gradle"),
            change: InputChange::Changed
        }]
    );
}

#[test]
fn stale_anchors_keep_read_failures_and_choose_existing_exact_descriptors_for_removals() {
    let root = root();
    let mut source = MemoryWorkspaceSource::new(root.clone());
    source.file(root.join("workspace"), "");
    source.case_alias(root.join("WORKSPACE"), root.join("workspace"));
    source.directory(root.join("pom.xml"));
    let input = |name: &str, change| StaleInput {
        path: root.join(name),
        change,
    };
    assert!(stale_anchors_from(&source, &root, &[]).is_empty());
    let removed = [
        input("old.gradle", InputChange::Deleted),
        input("pom.xml", InputChange::NotRegular),
    ];
    assert_eq!(
        stale_anchors_from(&source, &root, &removed),
        [root.join(".vlie/project.json")]
    );
    source.file(root.join("WORKSPACE.bazel"), "");
    assert_eq!(
        stale_anchors_from(&source, &root, &removed),
        [root.join("WORKSPACE.bazel")]
    );
    source.file(root.join("build.gradle.kts"), "");
    assert_eq!(
        stale_anchors_from(&source, &root, &removed),
        [root.join("build.gradle.kts")]
    );
    let changed = [
        removed[0].clone(),
        input("unreadable.gradle", InputChange::Unreadable),
        input("BUILD", InputChange::Created),
    ];
    assert_eq!(
        stale_anchors_from(&source, &root, &changed),
        [root.join("unreadable.gradle"), root.join("BUILD")]
    );
}
