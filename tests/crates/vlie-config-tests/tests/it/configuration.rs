// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsString;
use std::fs;
use std::io::ErrorKind;
use std::process::Command;
use vlie_config::{ConfigError, DaemonConfig, LogLevel, UserConfig, USER_CONFIG_FILE_NAME, load_in};

const ENVIRONMENT_KEYS: &[&str] = &[
    "VLIE_DAEMON_IDLE_TIMEOUT_SECS",
    "VLIE_DAEMON_IDLE_SECS",
    "VLIE_DAEMON_MAX_MEMORY_MB",
    "VLIE_DAEMON_ENABLED",
    "VLIE_DAEMON_ADDRESS",
    "VLIE_DAEMON_ADDR",
    "VLIE_DAEMON_LOG_LEVEL",
    "VLIE_NO_DAEMON",
];

/// The fixture's lower settings go into a real config file and its overrides
/// go into a child process's environment. No concurrent test changes the
/// parent process's environment or its config root.
trait ApplyEnvironment {
    fn apply_environment(
        self,
        var: impl Fn(&str) -> Option<OsString>,
        warn: impl FnMut(String),
    ) -> DaemonConfig;
}

impl ApplyEnvironment for DaemonConfig {
    fn apply_environment(
        self,
        var: impl Fn(&str) -> Option<OsString>,
        warn: impl FnMut(String),
    ) -> DaemonConfig {
        let root = tempfile::tempdir().unwrap();
        let home = std::path::absolute(root.path()).unwrap();
        let config_dir = home.join("vlie");
        fs::create_dir(&config_dir).unwrap();
        let config = UserConfig { daemon: self, ..UserConfig::default() };
        fs::write(config_dir.join(USER_CONFIG_FILE_NAME), toml::to_string(&config).unwrap()).unwrap();
        let answer = home.join("effective.json");
        let mut command = Command::new(std::env::current_exe().unwrap());
        command.args(["--exact", "configuration::read_effective_configuration"])
            .env("XDG_CONFIG_HOME", &home)
            .env(vlie_test_support::TEST_CONFIG_HOME_ENV, &home)
            .env("VLIE_CONFIG_TEST_ANSWER", &answer);
        for &key in ENVIRONMENT_KEYS {
            command.env_remove(key);
            if let Some(value) = var(key) {
                command.env(key, value);
            }
        }
        let output = command.output().unwrap();
        assert!(output.status.success(), "{}\n{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
        let (effective, warnings): (DaemonConfig, Vec<String>) = serde_json::from_slice(&fs::read(answer).unwrap()).unwrap();
        warnings.into_iter().for_each(warn);
        effective
    }
}

/// The child that evaluates the actual production entry point.
#[test]
fn read_effective_configuration() {
    let Some(answer) = std::env::var_os("VLIE_CONFIG_TEST_ANSWER") else { return; };
    let mut warnings = Vec::new();
    let effective = DaemonConfig::effective(|warning| warnings.push(warning));
    fs::write(answer, serde_json::to_vec(&(effective, warnings)).unwrap()).unwrap();
}

    
    #[test]
    fn all_daemon_log_levels_load_and_override() {
        let dir = tempfile::tempdir().unwrap();
        for level in [
            LogLevel::Trace,
            LogLevel::Debug,
            LogLevel::Info,
            LogLevel::Warn,
            LogLevel::Error,
            LogLevel::Off,
        ] {
            let text = format!("[daemon]\nlog_level = '{}'\n", level.as_str());
            fs::write(dir.path().join(USER_CONFIG_FILE_NAME), text).unwrap();
            assert_eq!(load_in(dir.path()).unwrap().daemon.log_level, Some(level));
            let effective = DaemonConfig::default().apply_environment(
                |name| (name == "VLIE_DAEMON_LOG_LEVEL").then(|| level.as_str().into()),
                |warning| panic!("{warning}"),
            );
            assert_eq!(effective.log_level, Some(level));
        }
    }

    #[test]
    fn a_parse_error_names_the_position_and_never_a_property_value() {
        let dir = tempfile::tempdir().unwrap();
        let text = "[sync.gradle.properties]\ntoken = \"hunter2\n";
        fs::write(dir.path().join(USER_CONFIG_FILE_NAME), text).unwrap();
        let error = load_in(dir.path()).unwrap_err();
        let shown = format!("{error} {error:?}");
        assert!(shown.contains("at line 2, column "), "{shown}");
        assert!(!shown.contains("hunter2"), "{shown}");
    }

    #[test]
    fn wrong_user_key_types_identify_the_configured_key() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(USER_CONFIG_FILE_NAME);
        for (text, key) in [
            ("[daemon]\nenabled = 12", "daemon.enabled"),
            (
                "[daemon]\nidle_timeout_secs = -1",
                "daemon.idle_timeout_secs",
            ),
            ("[daemon]\nmax_memory_mb = 'large'", "daemon.max_memory_mb"),
            ("[daemon]\naddress = false", "daemon.address"),
            ("[daemon]\nlog_level = 'verbose'", "daemon.log_level"),
            ("release_check = 1", "release_check"),
        ] {
            fs::write(&path, text).unwrap();
            let error = load_in(dir.path()).unwrap_err().to_string();
            assert!(error.contains(USER_CONFIG_FILE_NAME), "{error}");
            assert!(error.contains(key), "{key}: {error}");
        }
    }

    #[test]
    fn unreadable_user_files_report_the_input_path() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(USER_CONFIG_FILE_NAME);
        fs::write(&path, [0xff]).unwrap();
        assert!(matches!(
            load_in(dir.path()),
            Err(ConfigError::Io { path: failed, source })
                if failed == path && source.kind() == ErrorKind::InvalidData
        ));
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(
            matches!(load_in(dir.path()), Err(ConfigError::Io { path: failed, .. }) if failed == path)
        );
    }

    #[test]
    fn invalid_environment_values_keep_the_file_settings() {
        let lower = DaemonConfig {
            enabled: Some(false),
            idle_timeout_secs: Some(20),
            max_memory_mb: Some(1024),
            address: Some("unix:///file".into()),
            log_level: Some(LogLevel::Warn),
        };
        let mut warnings = Vec::new();
        let effective = lower.clone().apply_environment(
            |key| match key {
                "VLIE_DAEMON_ENABLED" => Some("yes".into()),
                "VLIE_DAEMON_IDLE_TIMEOUT_SECS" => Some("18446744073709551616".into()),
                "VLIE_DAEMON_MAX_MEMORY_MB" => Some("-1".into()),
                "VLIE_DAEMON_LOG_LEVEL" => Some("warning".into()),
                _ => None,
            },
            |warning| warnings.push(warning),
        );
        assert_eq!(effective, lower);
        for key in [
            "VLIE_DAEMON_ENABLED",
            "VLIE_DAEMON_IDLE_TIMEOUT_SECS",
            "VLIE_DAEMON_MAX_MEMORY_MB",
            "VLIE_DAEMON_LOG_LEVEL",
        ] {
            assert_eq!(
                warnings
                    .iter()
                    .filter(|warning| warning.contains(key))
                    .count(),
                1
            );
        }
        assert_eq!(warnings.len(), 4);
    }

    #[test]
    fn invalid_address_overrides_keep_the_lower_layer() {
        // OsString can contain non-Unicode data on every supported platform.
        #[cfg(unix)]
        let invalid = {
            use std::os::unix::ffi::OsStringExt as _;
            OsString::from_vec(vec![0xff])
        };
        #[cfg(windows)]
        let invalid = {
            use std::os::windows::ffi::OsStringExt as _;
            OsString::from_wide(&[0xd800])
        };
        for key in ["VLIE_DAEMON_ADDRESS", "VLIE_DAEMON_ADDR"] {
            for lower in [None, Some("unix:///file".to_owned())] {
                let mut warnings = Vec::new();
                let config = DaemonConfig {
                    address: lower.clone(),
                    ..DaemonConfig::default()
                };
                let effective = config.apply_environment(
                    |name| (name == key).then(|| invalid.clone()),
                    |warning| warnings.push(warning),
                );
                assert_eq!(effective.address, lower);
                assert_eq!(warnings, [format!("ignoring {key}: expected UTF-8")]);
            }
        }
    }

    #[test]
    fn daemon_keys_load_and_environment_overrides_each() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join(USER_CONFIG_FILE_NAME),
            r#"[daemon]
enabled = false
idle_timeout_secs = 30
max_memory_mb = 512
address = "unix:///file"
log_level = "warn"
"#,
        )
        .unwrap();
        let config = load_in(dir.path()).unwrap().daemon;
        assert_eq!(config.enabled, Some(false));
        assert_eq!(config.idle_timeout_secs, Some(30));
        assert_eq!(config.max_memory_mb, Some(512));
        assert_eq!(config.address.as_deref(), Some("unix:///file"));
        assert_eq!(config.log_level, Some(LogLevel::Warn));
        let effective = config.apply_environment(
            |key| match key {
                "VLIE_DAEMON_ENABLED" => Some("true".into()),
                "VLIE_DAEMON_IDLE_TIMEOUT_SECS" => Some("45".into()),
                "VLIE_DAEMON_IDLE_SECS" => Some("90".into()),
                "VLIE_DAEMON_MAX_MEMORY_MB" => Some("1024".into()),
                "VLIE_DAEMON_ADDRESS" => Some("unix:///env".into()),
                "VLIE_DAEMON_ADDR" => Some("unix:///alias".into()),
                "VLIE_DAEMON_LOG_LEVEL" => Some("debug".into()),
                _ => None,
            },
            |warning| panic!("{warning}"),
        );
        assert_eq!(effective.enabled, Some(true));
        assert_eq!(effective.idle_timeout_secs, Some(45));
        assert_eq!(effective.max_memory_mb, Some(1024));
        assert_eq!(effective.address.as_deref(), Some("unix:///env"));
        assert_eq!(effective.log_level, Some(LogLevel::Debug));
    }

    #[test]
    fn daemon_defaults_aliases_and_invalid_overrides() {
        let defaults =
            DaemonConfig::default().apply_environment(|_| None, |warning| panic!("{warning}"));
        assert_eq!(defaults.enabled, Some(true));
        assert_eq!(defaults.idle_timeout_secs, Some(600));
        let mut warnings = Vec::new();
        let effective = defaults.apply_environment(
            |key| match key {
                "VLIE_NO_DAEMON" => Some("1".into()),
                "VLIE_DAEMON_ENABLED" => Some("true".into()),
                "VLIE_DAEMON_IDLE_SECS" => Some("0".into()),
                "VLIE_DAEMON_ADDR" => Some("".into()),
                "VLIE_DAEMON_MAX_MEMORY_MB" => Some("-1".into()),
                "VLIE_DAEMON_LOG_LEVEL" => Some("invalid".into()),
                _ => None,
            },
            |warning| warnings.push(warning),
        );
        assert_eq!(effective.enabled, Some(false));
        assert_eq!(effective.idle_timeout_secs, Some(0));
        assert_eq!(effective.address.as_deref(), Some(""));
        assert_eq!(effective.max_memory_mb, None);
        assert_eq!(effective.log_level, None);
        assert_eq!(warnings.len(), 2);
    }

    #[test]
    fn memory_budget_environment_overrides_file() {
        for (variable, configured, effective, warns) in [
            (None, None, None, false),
            (None, Some(2048), Some(2048), false),
            (Some("512"), Some(2048), Some(512), false),
            (Some(" 512 "), None, Some(512), false),
            (Some("0"), Some(2048), Some(0), false),
            (Some(""), Some(2048), Some(2048), false),
            (Some("2G"), Some(2048), Some(2048), true),
            (Some("-1"), None, None, true),
        ] {
            let config = DaemonConfig {
                max_memory_mb: configured,
                ..DaemonConfig::default()
            };
            let mut warnings = Vec::new();
            let result = config.apply_environment(
                |key| {
                    if key == "VLIE_DAEMON_MAX_MEMORY_MB" {
                        variable.map(OsString::from)
                    } else {
                        None
                    }
                },
                |warning| warnings.push(warning),
            );
            assert_eq!(result.max_memory_mb, effective);
            assert_eq!(!warnings.is_empty(), warns);
        }
    }

    #[test]
    fn legacy_idle_and_opt_out_values_keep_their_meaning() {
        for (variable, configured, expected, warned) in [
            (None, None, 600, false),
            (None, Some(30), 30, false),
            (Some("5"), Some(30), 5, false),
            (Some("0"), None, 0, false),
            (Some(""), Some(30), 30, false),
            (Some("ten"), Some(30), 30, true),
            (Some("-1"), None, 600, true),
        ] {
            let config = DaemonConfig {
                idle_timeout_secs: configured,
                ..DaemonConfig::default()
            };
            let mut warnings = Vec::new();
            let effective = config.apply_environment(
                |key| {
                    (key == "VLIE_DAEMON_IDLE_SECS")
                        .then(|| variable.map(OsString::from))
                        .flatten()
                },
                |warning| warnings.push(warning),
            );
            assert_eq!(effective.idle_timeout_secs, Some(expected));
            assert_eq!(!warnings.is_empty(), warned);
        }
        for (value, enabled) in [
            (None, true),
            (Some(""), true),
            (Some("0"), true),
            (Some("1"), false),
            (Some("true"), false),
        ] {
            let effective = DaemonConfig::default().apply_environment(
                |key| {
                    (key == "VLIE_NO_DAEMON")
                        .then(|| value.map(OsString::from))
                        .flatten()
                },
                |warning| panic!("{warning}"),
            );
            assert_eq!(effective.enabled, Some(enabled));
        }
    }

    #[test]
    fn the_file_is_optional_and_a_misspelled_key_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load_in(dir.path()).unwrap(), UserConfig::default());
        for (text, idle) in [
            ("", Some(None)),
            ("[daemon]\n", Some(None)),
            ("[daemon]\nidle_timeout_secs = 30\n", Some(Some(30))),
            (
                "[format]\nindent_width = 2\n[daemon]\nidle_timeout_secs = 30\n",
                Some(Some(30)),
            ),
            ("[daemon]\nidle_timeout = 30\n", None),
            ("[deamon]\nidle_timeout_secs = 30\n", None),
            ("[daemon]\nidle_timeout_secs = -1\n", None),
        ] {
            fs::write(dir.path().join(USER_CONFIG_FILE_NAME), text).unwrap();
            let loaded = load_in(dir.path()).ok();
            let found = loaded.map(|config| config.daemon.idle_timeout_secs);
            assert_eq!(found, idle, "{text:?}");
        }
    }
