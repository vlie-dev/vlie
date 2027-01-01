// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Project schema compatibility and Kotlin refinement validation.

use vlie_sync_dispatch::load_project_config;

fn model(json: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("temporary project");
    std::fs::create_dir(dir.path().join(".vlie")).expect("model directory");
    std::fs::write(dir.path().join(".vlie/project.json"), json).expect("write project model");
    dir
}

#[test]
fn v2_release_survives_kotlin_schema_upgrade() {
    let root = model(
        r#"{"version":2,"modules":[{"id":"app","source_roots":[],
        "compiler":{"java_release":17}}],"working_set":["app"]}"#,
    );
    let config = load_project_config(root.path()).unwrap().unwrap();
    let compiler = config.modules[0].compiler.as_ref().unwrap();
    assert_eq!(compiler.java_release, Some(17));
    assert_eq!(compiler.java_source, None);
    assert_eq!(
        config.version,
        vlie_sync_dispatch::sync::PROJECT_CONFIG_VERSION
    );
    assert_eq!(config.working_set, ["app"]);
}

#[test]
fn legacy_dangling_edges_are_pruned_and_root_paths_stay_local() {
    let root = model(
        r#"{"version":2,"modules":[{"id":"app","source_roots":[{"path":"","kind":"source"}],"compilations":[{"name":"test","source_roots":[""],"scopes":["test"],"depends_on":["main"]}]}]}"#,
    );
    let config = load_project_config(root.path()).unwrap().unwrap();
    assert!(config.modules[0].compilations[0].depends_on.is_empty());
    for path in [
        "/tmp/outside",
        "../sibling",
        "src/../../outside",
        "C:/other",
    ] {
        let root = model(&format!(
            r#"{{"version":3,"modules":[{{"id":"app","source_roots":[{{"path":"{path}","kind":"source"}}]}}]}}"#
        ));
        assert!(load_project_config(root.path()).is_err(), "{path}");
    }
}

#[test]
fn rejects_invalid_refinements() {
    for parent in ["missing", "common", "jvm"] {
        let root = model(&format!(
            r#"{{"version":3,"modules":[{{"id":"app","source_roots":[],
            "compilations":[{{"name":"common","source_roots":[],"scopes":[],
              "target_platform":"common","kmp_depends_on":["{parent}"]}},
              {{"name":"jvm","source_roots":[],"scopes":[],"kmp_depends_on":["common"]}}]}}]}}"#
        ));
        assert!(load_project_config(root.path()).is_err(), "{parent}");
    }
}

/// A recorded variant names its library as `group:module` and itself by a
/// non-empty name; a record that breaks either is rejected.
#[test]
fn kotlin_variant_records_name_their_library_and_variant() {
    let with = |variants: &str| {
        model(&format!(
            r#"{{"version":3,"modules":[{{"id":"app","source_roots":[],
            "compilations":[{{"name":"jvmMain","source_roots":[],"scopes":[],
              "kmp_variants":{variants}}}]}}]}}"#
        ))
    };
    let root = with(r#"{"fixture:kmplib":["jvmApiElements-published"]}"#);
    let config = load_project_config(root.path()).unwrap().unwrap();
    let recorded = config.modules[0].compilations[0].kmp_variants.as_ref();
    assert_eq!(
        recorded
            .and_then(|v| v.get("fixture:kmplib"))
            .map(Vec::as_slice),
        Some(&["jvmApiElements-published".to_owned()][..])
    );
    for variants in [
        r#"{"kmplib":["jvmApiElements"]}"#,
        r#"{":kmplib":["jvmApiElements"]}"#,
        r#"{"fixture:":["jvmApiElements"]}"#,
        r#"{"fixture:kmplib":[""]}"#,
    ] {
        assert!(
            load_project_config(with(variants).path()).is_err(),
            "{variants}"
        );
    }
}

/// Both visibility rules survive model round trips; older models retain
/// all-platform visibility and invalid policy names are rejected.
#[test]
fn metadata_visibility_policy_is_an_optional_enum() {
    use vlie_core::KmpMetadataVisibility;
    for (field, expected) in [
        ("", None),
        (
            r#", "kmp_metadata_visibility":"resolved-platforms""#,
            Some(KmpMetadataVisibility::ResolvedPlatforms),
        ),
        (
            r#", "kmp_metadata_visibility":"all-platforms""#,
            Some(KmpMetadataVisibility::AllPlatforms),
        ),
    ] {
        let root = model(&format!(
            r#"{{"version":4,"modules":[{{"id":"app","source_roots":[],"compilations":[{{"name":"commonMain","target_platform":"common","source_roots":[],"scopes":[]{field}}}]}}]}}"#
        ));
        let config = load_project_config(root.path()).unwrap().unwrap();
        let compilation = &config.modules[0].compilations[0];
        assert_eq!(compilation.kmp_metadata_visibility, expected);
        let json = serde_json::to_string(&config).unwrap();
        let round_trip: vlie_sync_dispatch::ProjectConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(
            round_trip.modules[0].compilations[0].kmp_metadata_visibility,
            expected
        );
    }
    let invalid = model(
        r#"{"version":4,"modules":[{"id":"app","source_roots":[],"compilations":[{"name":"commonMain","target_platform":"common","source_roots":[],"scopes":[],"kmp_metadata_visibility":"invented"}]}]}"#,
    );
    assert!(load_project_config(invalid.path()).is_err());
}
