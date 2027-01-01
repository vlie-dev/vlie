// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::Path;
use vlie_core::{JavaVersion, KotlinVersion, ParseKotlinVersionError};
use vlie_project_model::config::{
    CONFIG_FILE_NAME, Config, ConfigError, InvalidSetting, find_config_file, load, load_from,
    load_sync, parse, release_online,
};

fn parse_str(content: &str) -> Result<Config, ConfigError> {
    parse(content, Path::new(".vlie.toml"))
}

#[test]
fn rename_options_are_validated_and_defaulted() {
    let defaults = Config::default().refactor.rename.options();
    assert!(defaults.rename_accessors);
    assert!(!defaults.rename_in_strings_and_comments);
    let path = std::path::Path::new(".vlie.toml");
    let parsed = parse(
        "[refactor.rename]\nrename_accessors = false\nrename_in_strings_and_comments = true",
        path,
    )
    .unwrap();
    let options = parsed.refactor.rename.options();
    assert!(!options.rename_accessors);
    assert!(options.rename_in_strings_and_comments);
    assert!(parse("[refactor.rename]\nrename_accessors = 1", path).is_err());
}

#[test]
fn workspace_daemon_settings_are_ignored_even_when_invalid() {
    let config = parse_str("[daemon]\nenabled = false\nidle_timeout_secs = 'bad'").unwrap();
    assert!(config.daemon_ignored);
    assert!(!parse_str("").unwrap().daemon_ignored);
}

#[test]
fn missing_schema_version_and_version_one_are_both_accepted() {
    assert_eq!(parse_str("").unwrap().schema_version, None);
    assert_eq!(
        parse_str("schema_version = 1\n").unwrap().schema_version,
        Some(1)
    );
}

#[test]
fn newer_schema_version_is_rejected() {
    let err = parse_str("schema_version = 2\n[project]\njava_version = 21\n").unwrap_err();
    assert!(matches!(
        err,
        ConfigError::Invalid {
            setting: InvalidSetting::UnsupportedSchemaVersion {
                found: 2,
                supported: 1
            },
            ..
        }
    ));
}

#[test]
fn newer_schema_version_wins_over_a_changed_key_shape() {
    let err =
        parse_str("schema_version = 2\n[lint.rules]\nJ50001 = { level = \"off\" }\n").unwrap_err();
    assert!(matches!(
        err,
        ConfigError::Invalid {
            setting: InvalidSetting::UnsupportedSchemaVersion {
                found: 2,
                supported: 1
            },
            ..
        }
    ));
}

#[test]
fn schema_version_must_be_an_unsigned_integer() {
    assert!(matches!(
        parse_str("schema_version = \"1\"\n").unwrap_err(),
        ConfigError::Toml { .. }
    ));
}

#[test]
fn empty_file_parses_to_default() {
    assert_eq!(parse_str("").unwrap(), Config::default());
}

#[test]
fn analysis_diet_trees_is_read() {
    let config = parse_str("[analysis]\ndiet_trees = 256\n").unwrap();
    assert_eq!(config.analysis.diet_trees, Some(256));
    assert_eq!(parse_str("").unwrap().analysis.diet_trees, None);
}

#[test]
fn parses_project_section() {
    let config = parse_str(
        r#"
        [project]
        java_version = 17
        kotlin_version = "2.0"
        "#,
    )
    .unwrap();
    assert_eq!(config.project.java_version, Some(JavaVersion(17)));
    assert_eq!(
        config.project.kotlin_version,
        Some(KotlinVersion::new(2, 0))
    );
}

#[test]
fn rejects_malformed_kotlin_version() {
    let err = parse_str(
        r#"
        [project]
        kotlin_version = "not-a-version"
        "#,
    )
    .unwrap_err();
    assert!(matches!(
        err,
        ConfigError::Invalid {
            setting: InvalidSetting::InvalidKotlinVersion { .. },
            ..
        }
    ));
}

#[test]
fn unknown_top_level_keys_are_ignored() {
    let config = parse_str(
        r#"
        [format]
        indent_size = 4

        [project]
        java_version = 17
        "#,
    )
    .unwrap();
    assert_eq!(config.project.java_version, Some(JavaVersion(17)));
}

#[test]
fn malformed_toml_is_an_error() {
    let err = parse_str("this is not valid toml [[[").unwrap_err();
    assert!(matches!(err, ConfigError::Toml { .. }));
}

#[test]
fn every_config_error_names_its_file() {
    let path = Path::new("repo/nested-module/.vlie.toml");
    let mut unnamed = Vec::new();
    for content in [
        "schema_version = 2",
        "[project]\nkotlin_version = 'bad'",
        "[lint]\nseverity = 'bad'",
        "[lint.groups]\nstyle = 'bad'",
        "[lint.categories]\nnosuch = 'warning'",
        "[lint.categories]\nnullability = 'bad'",
        "[lint.rules]\n'J50001' = 'bad'",
        "[lint.rules.'J50001']\nlevel = 'bad'",
        "[lint.rules.'J50001']\nunknown = true",
        "[extensions]\nenable = ['Bad Id']",
        "[starlark]\nscript_ticks = 0",
        "[starlark]\nrule_dirs = ['../outside']",
        "[format]\nindent_width = 0",
        "[sync]\ntimeout_secs = 0",
        "[sync.bazel]\ntargets = ['//bad/*']",
    ] {
        let message = parse(content, path).unwrap_err().to_string();
        if !message.contains(&path.display().to_string()) {
            unnamed.push(message);
        }
    }
    assert!(
        unnamed.is_empty(),
        "errors without their file: {unnamed:#?}"
    );
}

#[test]
fn a_rejected_value_keeps_its_source_chain() {
    use std::error::Error as _;

    let error = parse_str("[project]\nkotlin_version = 'bad'").unwrap_err();
    let setting = error.source().unwrap();
    assert!(setting.is::<InvalidSetting>(), "{setting:?}");
    assert!(setting.source().unwrap().is::<ParseKotlinVersionError>());
}

#[test]
fn a_sync_only_load_error_names_its_file() {
    let tmp = tempfile::TempDir::new().unwrap();
    let path = tmp.path().join(CONFIG_FILE_NAME);
    let mut unnamed = Vec::new();
    for content in [
        "schema_version = 2",
        "[sync]\ntimeout_secs = 0",
        "[sync.bazel]\ntargets = ['//bad/*']",
    ] {
        fs::write(&path, content).unwrap();
        let message = load_sync(&path).unwrap_err().to_string();
        if !message.contains(&path.display().to_string()) {
            unnamed.push(message);
        }
    }
    assert!(
        unnamed.is_empty(),
        "errors without their file: {unnamed:#?}"
    );
}

#[test]
fn find_config_file_searches_ancestors() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join(CONFIG_FILE_NAME), "").unwrap();
    let nested = tmp.path().join("a/b/c");
    std::fs::create_dir_all(&nested).unwrap();

    assert_eq!(
        find_config_file(&nested),
        Some(tmp.path().join(CONFIG_FILE_NAME))
    );
}

#[test]
fn relative_configuration_search_reaches_ancestors_of_current_directory() {
    const ROOT: &str = "VLIE_TEST_RELATIVE_CONFIG_ROOT";
    if let Some(root) = std::env::var_os(ROOT) {
        let expected = std::path::PathBuf::from(root).join(CONFIG_FILE_NAME);
        for start in [".", "child"] {
            assert_eq!(
                find_config_file(std::path::Path::new(start)),
                Some(expected.clone())
            );
        }
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let nested = tmp.path().join("nested");
    std::fs::create_dir_all(nested.join("child")).unwrap();
    std::fs::write(tmp.path().join(CONFIG_FILE_NAME), "").unwrap();
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .current_dir(nested)
        .env(ROOT, tmp.path().canonicalize().unwrap())
        .args([
            "--exact",
            "model_api::config::relative_configuration_search_reaches_ancestors_of_current_directory",
        ])
        .status()
        .unwrap();
    assert!(status.success());
}

#[test]
fn release_notice_respects_nearest_offline_configuration() {
    const SCOPE: &str = "VLIE_TEST_RELEASE_SCOPE";
    if let Some(root) = std::env::var_os(SCOPE) {
        let root = std::path::PathBuf::from(root);
        vlie_runtime::filesystem::install(root.clone(), Vec::new()).unwrap();
        assert!(release_online(&root, None));
        let outside = root.parent().unwrap().join(CONFIG_FILE_NAME);
        assert!(!release_online(&root, Some(&outside)));
        return;
    }
    let tmp = tempfile::TempDir::new().unwrap();
    let parent = tmp.path().join(CONFIG_FILE_NAME);
    std::fs::write(&parent, "[sync]\noffline = true").unwrap();
    let nested = tmp.path().join("child");
    std::fs::create_dir(&nested).unwrap();
    assert!(!release_online(&nested, None));
    let child = nested.join(CONFIG_FILE_NAME);
    std::fs::write(&child, "[sync]\noffline = false").unwrap();
    assert!(release_online(&nested, None));
    assert!(!release_online(&nested, Some(&parent)));
    std::fs::write(&child, "[sync]\noffline = 1").unwrap();
    assert!(!release_online(&nested, None));
    std::fs::remove_file(child).unwrap();
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "model_api::config::release_notice_respects_nearest_offline_configuration",
        ])
        .env(SCOPE, nested.canonicalize().unwrap())
        .status()
        .unwrap();
    assert!(status.success());
}

#[test]
fn find_config_file_returns_none_when_absent() {
    let tmp = tempfile::TempDir::new().unwrap();
    assert_eq!(find_config_file(tmp.path()), None);
    assert_eq!(load_from(tmp.path()).unwrap(), Config::default());
}

#[test]
fn load_from_finds_and_parses_nearest_file() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(
        tmp.path().join(CONFIG_FILE_NAME),
        "[project]\njava_version = 21\n",
    )
    .unwrap();
    let nested = tmp.path().join("src/main/java");
    std::fs::create_dir_all(&nested).unwrap();

    let config = load_from(&nested).unwrap();
    assert_eq!(config.project.java_version, Some(JavaVersion(21)));
    assert_eq!(config.folder.as_deref(), Some(tmp.path()));
}

#[test]
fn load_surfaces_io_error_for_missing_file() {
    let tmp = tempfile::TempDir::new().unwrap();
    let err = load(&tmp.path().join(CONFIG_FILE_NAME)).unwrap_err();
    assert!(matches!(err, ConfigError::Io { .. }));
}
