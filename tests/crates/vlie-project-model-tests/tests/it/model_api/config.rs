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

#[test]
fn extract_local_options_apply_each_override_independently() {
    let defaults = Config::default().refactor.extract_local_variable.options();
    assert!(!defaults.replace_all_occurrences);
    assert!(defaults.declare_final);
    assert!(defaults.use_var);
    for (setting, expected) in [
        ("replace_all_occurrences = true", (true, true, true)),
        ("declare_final = false", (false, false, true)),
        ("use_var = false", (false, true, false)),
    ] {
        let config = parse_str(&format!("[refactor.extract_local_variable]\n{setting}")).unwrap();
        let options = config.refactor.extract_local_variable.options();
        assert_eq!(
            (
                options.replace_all_occurrences,
                options.declare_final,
                options.use_var
            ),
            expected
        );
    }
    for key in ["replace_all_occurrences", "declare_final", "use_var"] {
        assert!(parse_str(&format!("[refactor.extract_local_variable]\n{key} = 1")).is_err());
    }
}

#[test]
fn configuration_discovery_uses_scope_and_ordered_workspace_then_user_candidates() {
    use vlie_project_model::config::{
        config_candidates_from, find_config_file_from, inherited_config_files_from,
    };
    use vlie_test_mocks::MemoryWorkspaceSource;

    let parent = std::path::absolute("virtual-config-parent").unwrap();
    let root = parent.join("work");
    let child = root.join("module/src");
    let user = parent.join("user.toml");
    let mut source = MemoryWorkspaceSource::new(root.clone());
    source.directory(&child);
    source.file(parent.join(".vlie.toml"), "[sync]\noffline = true");
    source.user_config(&user);
    source.file(&user, "[sync]\noffline = false");
    source.directory(child.join(".vlie.toml"));
    assert_eq!(
        config_candidates_from(&source, &child, Some(user.clone())).collect::<Vec<_>>(),
        vec![
            child.join(".vlie.toml"),
            root.join("module/.vlie.toml"),
            root.join(".vlie.toml"),
            user.clone()
        ]
    );
    assert_eq!(
        find_config_file_from(&source, &child, Some(user.clone())),
        Some(user.clone())
    );

    let inherited = root.join("module/.vlie.toml");
    source.file(&inherited, "[sync]\noffline = true");
    assert_eq!(
        find_config_file_from(&source, &child, Some(user.clone())),
        Some(inherited.clone())
    );
    assert_eq!(
        inherited_config_files_from(&source, &child, Some(user.clone())),
        vec![inherited, root.join(".vlie.toml"), user.clone()]
    );
    source.file(child.join(".vlie.toml"), "");
    assert!(inherited_config_files_from(&source, &child, Some(user)).is_empty());
}

#[test]
fn configuration_sync_reads_only_bounded_utf8_and_valid_sync_settings() {
    use vlie_project_model::config::{SyncSection, load_sync_with};
    use vlie_test_mocks::MemoryWorkspaceSource;

    let root = std::path::absolute("virtual-sync-settings").unwrap();
    let path = root.join(".vlie.toml");
    let mut source = MemoryWorkspaceSource::new(root);
    assert!(matches!(
        load_sync_with(&source, &path),
        Err(ConfigError::Io { .. })
    ));
    source.file(&path, [0xff]);
    assert!(matches!(
        load_sync_with(&source, &path),
        Err(ConfigError::Io { .. })
    ));
    source.file(&path, vec![b' '; 4 * 1024 * 1024 + 1]);
    assert!(matches!(
        load_sync_with(&source, &path),
        Err(ConfigError::Io { .. })
    ));
    source.file(&path, "[analysis]\nmemory_limit = 'nonsense'");
    assert_eq!(
        load_sync_with(&source, &path).unwrap(),
        SyncSection::default()
    );
    source.file(&path, "[sync]\ntimeout_secs = 0");
    assert!(load_sync_with(&source, &path).is_err());
    source.file(
        &path,
        "[sync]\noffline = true\n[analysis]\nmemory_limit = 'nonsense'",
    );
    assert_eq!(load_sync_with(&source, &path).unwrap().offline, Some(true));
}

#[test]
fn config_load_and_release_policy_distinguish_user_workspace_and_read_errors() {
    use vlie_project_model::config::{
        CONFIG_FILE_NAME, ConfigError, load_from_source, load_nearest_from, release_online_from,
    };
    use vlie_test_mocks::MemoryWorkspaceSource;
    let base = std::path::absolute("virtual-config-load").unwrap();
    let root = base.join("project");
    let user = base.join("user.toml");
    let mut source = MemoryWorkspaceSource::new(&base);
    source.directory(root.join("child"));
    source.file(&user, "[sync]\noffline = true");
    let config = load_nearest_from(&source, &source, &root, Some(&user)).unwrap();
    assert!(config.folder.is_none());
    assert_eq!(config.sync.offline, Some(true));
    assert!(!release_online_from(
        &source,
        &source,
        &root,
        None,
        Some(&user)
    ));
    let local = root.join(CONFIG_FILE_NAME);
    source.file(&local, "[sync]\noffline = false");
    let config = load_nearest_from(&source, &source, &root.join("child"), Some(&user)).unwrap();
    assert_eq!(config.folder.as_deref(), Some(root.as_path()));
    assert!(release_online_from(
        &source,
        &source,
        &root,
        None,
        Some(&user)
    ));
    assert!(!release_online_from(
        &source,
        &source,
        &root,
        Some(&user),
        Some(&user)
    ));
    source.file(&local, [0xff]);
    assert!(matches!(
        load_nearest_from(&source, &source, &root, Some(&user)),
        Err(ConfigError::Io { .. })
    ));
    source.file(&local, "invalid [");
    assert!(!release_online_from(
        &source,
        &source,
        &root,
        None,
        Some(&user)
    ));
    source.link(root.join("user-alias"), &user);
    let config = load_from_source(&source, &source, &root.join("user-alias"), Some(&user)).unwrap();
    assert!(config.folder.is_none());
    assert!(!release_online_from(
        &source,
        &source,
        &base.with_file_name("outside"),
        None,
        None
    ));
}

#[test]
fn configuration_candidates_use_source_cwd_and_filter_inherited_user_fallback() {
    use vlie_project_model::config::{
        config_candidates_from, find_config_file_from, inherited_config_files_from,
    };
    use vlie_test_mocks::MemoryWorkspaceSource;

    let parent = std::path::absolute("virtual-config-relative").unwrap();
    let root = parent.join("work");
    let user = parent.join("user.toml");
    let mut source = MemoryWorkspaceSource::new(&root);
    source.directory(root.join("child"));
    source.file(root.join(".vlie.toml"), "[sync]\noffline = true");
    source.file(&user, "[sync]\noffline = false");
    assert_eq!(
        find_config_file_from(&source, Path::new("child"), Some(user.clone())),
        Some(root.join(".vlie.toml"))
    );
    assert_eq!(
        config_candidates_from(&source, Path::new("child"), Some(user.clone())).collect::<Vec<_>>(),
        [root.join("child/.vlie.toml"), root.join(".vlie.toml")]
    );
    assert_eq!(
        inherited_config_files_from(&source, Path::new("child"), Some(user.clone())),
        [root.join(".vlie.toml")]
    );
    // An empty starting path denotes the source's working directory. With
    // no local configuration, it inherits only an authorized user file.
    let mut empty = MemoryWorkspaceSource::new(&root);
    empty.file(&user, "");
    assert!(inherited_config_files_from(&empty, Path::new(""), Some(user.clone())).is_empty());
    empty.user_config(&user);
    assert_eq!(
        inherited_config_files_from(&empty, Path::new(""), Some(user.clone())),
        [user]
    );
}
