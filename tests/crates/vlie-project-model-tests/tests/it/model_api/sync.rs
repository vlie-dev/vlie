// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};
use vlie_project_model::config::{ConfigError, InvalidSetting, SyncSection, load_sync};

fn parse_str(content: &str) -> Result<vlie_project_model::config::Config, ConfigError> {
    vlie_project_model::config::parse(content, Path::new(".vlie.toml"))
}

#[test]
fn sync_loads_its_table_without_validating_unrelated_settings() {
    let path = Path::new(".vlie.toml");
    let content = "[project]\njava_version = '17'\n[sync]\noffline = true\n";
    assert_eq!(read_sync(content, path).unwrap().offline, Some(true));
    assert!(vlie_project_model::parse(content, path).is_err());
    assert!(matches!(
        read_sync("[sync]\ntimeout_secs = 0", path),
        Err(ConfigError::Invalid {
            setting: InvalidSetting::InvalidSync {
                key: "timeout_secs",
                ..
            },
            ..
        })
    ));
    assert!(matches!(
        read_sync("[sync]\noffline = 'yes'", path),
        Err(ConfigError::Toml { .. })
    ));
    assert!(matches!(
        read_sync("schema_version = 999\n[sync]\noffline = true", path),
        Err(ConfigError::Invalid {
            setting: InvalidSetting::UnsupportedSchemaVersion { .. },
            ..
        })
    ));
    assert!(matches!(
        read_sync("[sync", path),
        Err(ConfigError::Toml { .. })
    ));
}

/// A build property may hold a password, so no error quotes its value
/// or the line it stands on, whichever parse of the file fails.
#[test]
fn a_parse_error_names_the_position_and_never_a_property_value() {
    let path = Path::new(".vlie.toml");
    for (content, line) in [
        ("[sync.maven]\nproperties = 'token=hunter2'\n", 2),
        ("[sync.gradle.properties]\ntoken = ['hunter2']\n", 1),
        ("[sync.maven.properties]\npin = 7734\n", 1),
        ("[sync.maven.properties]\ntoken = 'hunter2' x\n", 2),
        ("[sync.maven.properties]\ntoken = hunter2\n", 2),
    ] {
        for error in [
            read_sync(content, path).unwrap_err(),
            vlie_project_model::parse(content, path).unwrap_err(),
        ] {
            let shown = format!("{error} {error:?}");
            assert!(!shown.contains("hunter2"), "{shown}");
            assert!(!shown.contains("7734"), "{shown}");
            assert!(shown.contains("TOML parse error at line"), "{shown}");
            assert!(
                matches!(error, ConfigError::Toml { line: at, .. } if at == line),
                "{shown}"
            );
        }
    }
    let error = read_sync("[sync.maven]\nproperties = 'token=hunter2'\n", path).unwrap_err();
    assert!(
        matches!(error, ConfigError::Toml { column: 14, .. }),
        "{error}"
    );
}

/// The debug form of the settings, which a log line may hold, names the
/// properties without their values.
#[test]
fn debug_output_leaves_out_property_values() {
    let settings = read_sync(
        "[sync.maven.properties]\ntoken = 'hunter2'\n[sync.gradle.properties]\nkey = 'hunter3'\n",
        Path::new(".vlie.toml"),
    )
    .unwrap();
    let shown = format!("{settings:?}");
    assert!(shown.contains("token") && shown.contains("key"), "{shown}");
    assert!(!shown.contains("hunter"), "{shown}");
}

#[test]
fn sync_settings_parse_and_validate() {
    let config = parse_str(
        r#"
        [sync]
        timeout_secs = 42
        offline = true
        [sync.maven]
        daemon = true
        profiles = ["extra"]
        properties = { feature = "enabled" }
        [sync.gradle]
        properties = { feature = "enabled" }
        init_scripts = ["gradle/setup.gradle"]
        [sync.bazel]
        targets = ["//services/...", "-//services/legacy/..."]
    "#,
    )
    .unwrap();
    assert_eq!(config.sync.timeout_secs, Some(42));
    assert_eq!(config.sync.offline, Some(true));
    assert_eq!(config.sync.maven.daemon, Some(true));
    assert_eq!(config.sync.maven.profiles, ["extra"]);
    assert_eq!(config.sync.maven.properties["feature"], "enabled");
    assert_eq!(config.sync.gradle.properties["feature"], "enabled");
    assert_eq!(
        config.sync.gradle.init_scripts,
        [PathBuf::from("gradle/setup.gradle")]
    );
    assert_eq!(
        config.sync.bazel.targets,
        ["//services/...", "-//services/legacy/..."]
    );
    assert!(parse_str("[sync.maven]\ndaemon = 'yes'").is_err());
    assert_eq!(parse_str("").unwrap().sync.maven.daemon, None);
    let err = parse_str("[sync.bazel]\ntargets = ['//bad/*']").unwrap_err();
    assert!(
        matches!(err, ConfigError::Invalid { setting: InvalidSetting::InvalidBazelTarget { ref pattern, .. }, .. } if pattern == "//bad/*"),
        "{err:?}"
    );
    assert!(err.to_string().contains("//bad/*"), "{err}");
    for path in [
        "C:/setup.gradle",
        "\\setup.gradle",
        "..\\setup.gradle",
        "/setup.gradle",
        "gradle/",
        "gradle\\",
    ] {
        let text = format!("[sync.gradle]\ninit_scripts = [{path:?}]");
        assert!(matches!(
            parse_str(&text),
            Err(ConfigError::Invalid {
                setting: InvalidSetting::InvalidSync {
                    key: "gradle.init_scripts",
                    ..
                },
                ..
            })
        ));
    }
    for (text, key) in [
        ("[sync]\ntimeout_secs = 0", "timeout_secs"),
        ("[sync]\ntimeout_secs = 9223372036854775807", "timeout_secs"),
        ("[sync.maven]\nprofiles = ['']", "maven.profiles"),
        (
            "[sync.gradle]\nproperties = { '' = 'value' }",
            "gradle.properties",
        ),
        (
            "[sync.gradle]\ninit_scripts = ['../setup.gradle']",
            "gradle.init_scripts",
        ),
    ] {
        assert!(
            matches!(parse_str(text), Err(ConfigError::Invalid { setting: InvalidSetting::InvalidSync { key: actual, .. }, .. }) if actual == key)
        );
    }
}
fn read_sync(content: &str, path: &Path) -> Result<SyncSection, ConfigError> {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join(path.file_name().unwrap());
    std::fs::write(&file, content).unwrap();
    load_sync(&file)
}
