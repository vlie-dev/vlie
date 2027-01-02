// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsString;
use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;

use proptest::prelude::*;
use vlie_config::{
    ConfigError, DEFAULT_IDLE_TIMEOUT_SECS, DaemonConfig, LogLevel, PROJECT_CONFIG_KEYS,
    USER_CONFIG_FILE_NAME, UserConfig, load, load_from,
};
use vlie_test_mocks::MemoryConfigSource;

const IDLE: &str = "VLIE_DAEMON_IDLE_TIMEOUT_SECS";
const IDLE_ALIAS: &str = "VLIE_DAEMON_IDLE_SECS";
const MEMORY: &str = "VLIE_DAEMON_MAX_MEMORY_MB";
const ENABLED: &str = "VLIE_DAEMON_ENABLED";
const ADDRESS: &str = "VLIE_DAEMON_ADDRESS";
const ADDRESS_ALIAS: &str = "VLIE_DAEMON_ADDR";
const LOG_LEVEL: &str = "VLIE_DAEMON_LOG_LEVEL";
const OPT_OUT: &str = "VLIE_NO_DAEMON";

const LEVELS: [(&str, LogLevel); 6] = [
    ("trace", LogLevel::Trace),
    ("debug", LogLevel::Debug),
    ("info", LogLevel::Info),
    ("warn", LogLevel::Warn),
    ("error", LogLevel::Error),
    ("off", LogLevel::Off),
];

/// A user's configuration source and the environment that leads to it.
/// Parsing and precedence cases require neither a disk nor process state.
struct Home {
    root: PathBuf,
    source: MemoryConfigSource,
    variables: Vec<(&'static str, OsString)>,
}

impl Home {
    /// A home without a configuration file.
    fn empty() -> Self {
        let root = if cfg!(windows) {
            PathBuf::from(r"C:\users\vlie-test")
        } else {
            PathBuf::from("/users/vlie-test")
        };
        Self {
            root,
            source: MemoryConfigSource::default(),
            variables: Vec::new(),
        }
    }

    /// A home whose configuration file holds `text`.
    fn with_file(text: impl AsRef<[u8]>) -> Self {
        let mut home = Self::empty();
        let file = home.file();
        home.source.insert(file, text.as_ref());
        home
    }

    fn set(mut self, key: &'static str, value: impl Into<OsString>) -> Self {
        self.variables.push((key, value.into()));
        self
    }

    fn set_all(self, variables: &[(&'static str, &str)]) -> Self {
        variables
            .iter()
            .fold(self, |home, &(key, value)| home.set(key, value))
    }

    fn file(&self) -> PathBuf {
        self.root.join("vlie").join(USER_CONFIG_FILE_NAME)
    }

    fn var(&self, key: &str) -> Option<OsString> {
        if key == "XDG_CONFIG_HOME" {
            return Some(self.root.as_os_str().into());
        }
        let (_, value) = self.variables.iter().find(|(name, _)| *name == key)?;
        Some(value.clone())
    }

    fn load(&self) -> Result<UserConfig, ConfigError> {
        load_from(|key| self.var(key), &self.source)
    }

    /// The daemon's settings, and what the reader warns about.
    fn effective(&self) -> (DaemonConfig, Vec<String>) {
        let mut warnings = Vec::new();
        let config =
            DaemonConfig::effective_from(|key| self.var(key), &self.source, |w| warnings.push(w));
        (config, warnings)
    }

    /// The daemon's settings, which nothing is wrong with.
    fn effective_silently(&self) -> DaemonConfig {
        let (config, warnings) = self.effective();
        assert_eq!(warnings, [""; 0]);
        config
    }
}

/// Text that is no Unicode, which an environment can hold on each platform.
fn not_unicode() -> OsString {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt as _;
        OsString::from_vec(vec![b'1', 0xff])
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt as _;
        OsString::from_wide(&[0x31, 0xd800])
    }
}

#[test]
fn all_daemon_log_levels_load_and_override() {
    for (word, level) in LEVELS {
        assert_eq!(level.as_str(), word);
        let file = Home::with_file(format!("[daemon]\nlog_level = '{word}'\n"));
        assert_eq!(file.load().unwrap().daemon.log_level, Some(level));
        assert_eq!(file.effective_silently().log_level, Some(level));
        let variable = Home::empty().set(LOG_LEVEL, word);
        assert_eq!(variable.effective_silently().log_level, Some(level));
    }
    for word in ["", "Trace", "WARN", "warning", " info", "none"] {
        let home = Home::with_file("[daemon]\nlog_level = 'error'\n").set(LOG_LEVEL, word);
        let (config, warnings) = home.effective();
        assert_eq!(config.log_level, Some(LogLevel::Error), "{word:?}");
        assert_eq!(
            warnings,
            ["ignoring VLIE_DAEMON_LOG_LEVEL: invalid log level"]
        );
    }
}

#[test]
fn a_parse_error_names_the_position_and_never_a_property_value() {
    let text = "[sync.gradle.properties]\ntoken = \"hunter2\n";
    let error = Home::with_file(text).load().unwrap_err();
    let shown = format!("{error} {error:?}");
    assert!(shown.contains("at line 2, column "), "{shown}");
    assert!(!shown.contains("hunter2"), "{shown}");
}

/// The line and the column count from 1, the column in characters, also where
/// the error is the end of the file.
#[test]
fn a_parse_error_counts_lines_and_characters() {
    for (text, position) in [
        ("=", "line 1, column 1"),
        ("a = 1\n\u{e9} = 2", "line 2, column 1"),
        ("\n\n  'k' = 1 x", "line 3, column 9"),
        ("# \u{1F600}\na = '\u{e9}\u{e9}' x", "line 2, column 10"),
        ("a =", "line 1, column 4"),
    ] {
        let error = Home::with_file(text).load().unwrap_err().to_string();
        assert!(
            error.contains(&format!("TOML parse error at {position}: ")),
            "{text:?}: {error}"
        );
        assert!(!error.contains('\n'), "{error:?} is one line");
    }
}

#[test]
fn wrong_user_key_types_identify_the_configured_key() {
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
        ("daemon = 1", "daemon"),
    ] {
        let error = Home::with_file(text).load().unwrap_err().to_string();
        assert!(error.contains(USER_CONFIG_FILE_NAME), "{error}");
        assert!(error.contains(key), "{key}: {error}");
    }
}

#[test]
fn unreadable_user_files_report_the_input_path() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("vlie");
    let file = dir.join(USER_CONFIG_FILE_NAME);
    fs::create_dir(&dir).unwrap();
    fs::write(&file, [0xff]).unwrap();
    let var = |key: &str| (key == "XDG_CONFIG_HOME").then(|| root.path().into());
    assert!(matches!(
        load(var),
        Err(ConfigError::Io { path, source })
            if path == file && source.kind() == ErrorKind::InvalidData
    ));
    fs::remove_file(&file).unwrap();
    fs::create_dir(&file).unwrap();
    assert!(matches!(
        load(var),
        Err(ConfigError::Io { path, .. }) if path == file
    ));
}

#[test]
fn a_refused_user_file_reports_the_path_and_io_error() {
    let mut home = Home::empty();
    let file = home.file();
    home.source.refuse(file, ErrorKind::PermissionDenied);
    assert!(matches!(
        home.load(),
        Err(ConfigError::Io { path, source })
            if path == home.file() && source.kind() == ErrorKind::PermissionDenied
    ));
    let (config, warnings) = home.set(MEMORY, "512").effective();
    assert_eq!(config.max_memory_mb, Some(512));
    assert_eq!(warnings.len(), 1);
}

/// The daemon runs although the file is unusable, by the defaults and the
/// environment, and the warning gives the file and the reason.
#[test]
fn an_unusable_user_file_leaves_the_defaults_and_warns_once() {
    for (text, reason) in [
        (&b"[daemon]\nidle = 5\n"[..], "unknown field `idle`"),
        (b"[daemon\n", "TOML parse error at line 1"),
        (b"\xff", "valid UTF-8"),
    ] {
        let home = Home::with_file(text).set(MEMORY, "512");
        let (config, warnings) = home.effective();
        assert_eq!(
            config,
            DaemonConfig {
                enabled: Some(true),
                idle_timeout_secs: Some(DEFAULT_IDLE_TIMEOUT_SECS),
                max_memory_mb: Some(512),
                ..DaemonConfig::default()
            }
        );
        let [warning] = &warnings[..] else {
            panic!("one warning, not {warnings:?}");
        };
        assert!(
            warning.starts_with("ignoring the user configuration: failed to "),
            "{warning}"
        );
        assert!(
            warning.contains(&home.file().display().to_string()),
            "{warning}"
        );
        assert!(warning.contains(reason), "{warning}");
    }
}

/// A user without a home, such as a service account, has the defaults.
#[test]
fn a_user_without_a_configuration_directory_has_the_defaults() {
    let source = MemoryConfigSource::default();
    assert_eq!(load_from(|_| None, &source).unwrap(), UserConfig::default());
    let config = DaemonConfig::effective_from(
        |key| (key == IDLE).then(|| "7".into()),
        &source,
        |warning| panic!("{warning}"),
    );
    assert_eq!(config.idle_timeout_secs, Some(7));
    assert_eq!(config.enabled, Some(true));
}

#[test]
fn invalid_environment_values_keep_the_file_settings() {
    let file = "[daemon]\nenabled = false\nidle_timeout_secs = 20\nmax_memory_mb = 1024\n\
                address = 'unix:///file'\nlog_level = 'warn'\n";
    let text = [
        (ENABLED, "yes"),
        (IDLE, "18446744073709551616"),
        (MEMORY, "-1"),
        (LOG_LEVEL, "warning"),
    ];
    let numbers = Home::with_file(file).set_all(&text);
    let bytes = text.iter().fold(Home::with_file(file), |home, (key, _)| {
        home.set(key, not_unicode())
    });
    for home in [numbers, bytes] {
        let (effective, warnings) = home.effective();
        assert_eq!(
            effective,
            DaemonConfig {
                enabled: Some(false),
                idle_timeout_secs: Some(20),
                max_memory_mb: Some(1024),
                address: Some("unix:///file".into()),
                log_level: Some(LogLevel::Warn),
            }
        );
        assert_eq!(
            warnings,
            [
                "ignoring VLIE_DAEMON_IDLE_TIMEOUT_SECS: expected a whole number",
                "ignoring VLIE_DAEMON_MAX_MEMORY_MB: expected a whole number",
                "ignoring VLIE_DAEMON_ENABLED: expected true or false",
                "ignoring VLIE_DAEMON_LOG_LEVEL: invalid log level",
            ]
        );
    }
}

#[test]
fn invalid_address_overrides_keep_the_lower_layer() {
    for key in [ADDRESS, ADDRESS_ALIAS] {
        for (file, lower) in [
            ("", None),
            ("[daemon]\naddress = 'unix:///file'\n", Some("unix:///file")),
        ] {
            let (effective, warnings) = Home::with_file(file).set(key, not_unicode()).effective();
            assert_eq!(effective.address.as_deref(), lower);
            assert_eq!(warnings, [format!("ignoring {key}: expected UTF-8")]);
        }
    }
}

#[test]
fn daemon_keys_load_and_environment_overrides_each() {
    let home = Home::with_file(
        r#"[daemon]
enabled = false
idle_timeout_secs = 30
max_memory_mb = 512
address = "unix:///file"
log_level = "warn"
"#,
    );
    let from_file = DaemonConfig {
        enabled: Some(false),
        idle_timeout_secs: Some(30),
        max_memory_mb: Some(512),
        address: Some("unix:///file".into()),
        log_level: Some(LogLevel::Warn),
    };
    assert_eq!(home.load().unwrap().daemon, from_file);
    assert_eq!(home.effective_silently(), from_file);
    let home = home.set_all(&[
        (ENABLED, "true"),
        (IDLE, "45"),
        (IDLE_ALIAS, "90"),
        (MEMORY, "1024"),
        (ADDRESS, "unix:///env"),
        (ADDRESS_ALIAS, "unix:///alias"),
        (LOG_LEVEL, "debug"),
    ]);
    assert_eq!(
        home.effective_silently(),
        DaemonConfig {
            enabled: Some(true),
            idle_timeout_secs: Some(45),
            max_memory_mb: Some(1024),
            address: Some("unix:///env".into()),
            log_level: Some(LogLevel::Debug),
        }
    );
}

#[test]
fn daemon_defaults_aliases_and_invalid_overrides() {
    let defaults = Home::empty().effective_silently();
    assert_eq!(
        defaults,
        DaemonConfig {
            enabled: Some(true),
            idle_timeout_secs: Some(600),
            ..DaemonConfig::default()
        }
    );
    let (effective, warnings) = Home::empty()
        .set_all(&[
            (OPT_OUT, "1"),
            (ENABLED, "true"),
            (IDLE_ALIAS, "0"),
            (ADDRESS_ALIAS, ""),
            (MEMORY, "-1"),
            (LOG_LEVEL, "invalid"),
        ])
        .effective();
    assert_eq!(
        effective,
        DaemonConfig {
            enabled: Some(false),
            idle_timeout_secs: Some(0),
            address: Some(String::new()),
            ..DaemonConfig::default()
        }
    );
    assert_eq!(warnings.len(), 2);
}

/// Both spellings of a truth value are read, and no other word.
#[test]
fn the_enabled_variable_reads_two_spellings_of_each_value() {
    for (value, enabled) in [
        ("true", Some(true)),
        ("1", Some(true)),
        ("false", Some(false)),
        ("0", Some(false)),
        ("", None),
        ("True", None),
        ("2", None),
        (" 1", None),
    ] {
        for lower in [true, false] {
            let file = format!("[daemon]\nenabled = {lower}\n");
            let (config, warnings) = Home::with_file(file).set(ENABLED, value).effective();
            assert_eq!(config.enabled, Some(enabled.unwrap_or(lower)), "{value:?}");
            assert_eq!(warnings.is_empty(), enabled.is_some(), "{value:?}");
        }
    }
}

#[test]
fn memory_budget_environment_overrides_file() {
    for (variable, file, effective, warns) in [
        (None, None, None, false),
        (None, Some(2048), Some(2048), false),
        (Some("512"), Some(2048), Some(512), false),
        (Some(" 512 "), None, Some(512), false),
        (Some("0"), Some(2048), Some(0), false),
        (Some(""), Some(2048), Some(2048), false),
        (Some("2G"), Some(2048), Some(2048), true),
        (Some("-1"), None, None, true),
        (Some(" "), Some(2048), Some(2048), true),
        (Some("18446744073709551615"), None, Some(u64::MAX), false),
    ] {
        let mut home = Home::with_file(file.map_or_else(String::new, |value| {
            format!("[daemon]\nmax_memory_mb = {value}\n")
        }));
        if let Some(value) = variable {
            home = home.set(MEMORY, value);
        }
        let (config, warnings) = home.effective();
        assert_eq!(config.max_memory_mb, effective, "{variable:?} {file:?}");
        assert_eq!(!warnings.is_empty(), warns, "{variable:?} {file:?}");
    }
}

#[test]
fn legacy_idle_and_opt_out_values_keep_their_meaning() {
    for (variable, file, expected, warned) in [
        (None, None, 600, false),
        (None, Some(30), 30, false),
        (Some("5"), Some(30), 5, false),
        (Some("0"), None, 0, false),
        (Some(""), Some(30), 30, false),
        (Some("ten"), Some(30), 30, true),
        (Some("-1"), None, 600, true),
    ] {
        let mut home = Home::with_file(file.map_or_else(String::new, |value| {
            format!("[daemon]\nidle_timeout_secs = {value}\n")
        }));
        if let Some(value) = variable {
            home = home.set(IDLE_ALIAS, value);
        }
        let (effective, warnings) = home.effective();
        assert_eq!(effective.idle_timeout_secs, Some(expected), "{variable:?}");
        assert_eq!(!warnings.is_empty(), warned, "{variable:?}");
        for warning in warnings {
            assert!(warning.contains(IDLE_ALIAS), "{warning}");
        }
    }
    for (value, enabled) in [
        (None, true),
        (Some(""), true),
        (Some("0"), true),
        (Some("1"), false),
        (Some("true"), false),
    ] {
        let mut home = Home::empty();
        if let Some(value) = value {
            home = home.set(OPT_OUT, value);
        }
        assert_eq!(home.effective_silently().enabled, Some(enabled));
    }
}

#[test]
fn the_file_is_optional_and_a_misspelled_key_is_an_error() {
    assert_eq!(Home::empty().load().unwrap(), UserConfig::default());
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
        let found = Home::with_file(text).load().ok();
        let found = found.map(|config| config.daemon.idle_timeout_secs);
        assert_eq!(found, idle, "{text:?}");
    }
}

/// The file also holds defaults for projects, whose owner reads them: any
/// value passes here, and only as a key of the top level.
#[test]
fn a_project_default_is_left_to_the_project_configuration() {
    for key in PROJECT_CONFIG_KEYS {
        let text = format!("{key} = 'anything'\nrelease_check = false\n");
        let config = Home::with_file(text).load().unwrap();
        assert_eq!(config.release_check, Some(false), "{key}");
        let error = Home::with_file(format!("[daemon]\n{key} = 1\n")).load();
        assert!(error.is_err(), "{key}");
    }
}

#[test]
fn the_release_check_setting_is_read_as_it_is_written() {
    for (text, expected) in [
        ("", None),
        ("release_check = true", Some(true)),
        ("release_check = false", Some(false)),
    ] {
        let config = Home::with_file(text).load().unwrap();
        assert_eq!(config.release_check, expected, "{text:?}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        failure_persistence: None,
        rng_seed: proptest::test_runner::RngSeed::Fixed(204),
        ..ProptestConfig::with_cases(256)
    })]

    /// Generated valid configurations preserve every user setting and ignore
    /// project-default tables without involving a filesystem.
    #[test]
    fn generated_user_configs_preserve_their_settings(
        enabled in any::<bool>(),
        release_check in any::<bool>(),
        idle in 0_u64..=i64::MAX as u64,
        memory in 0_u64..=i64::MAX as u64,
        address in "[a-zA-Z0-9._:/-]{0,80}",
        level_index in 0..LEVELS.len(),
        project_index in 0..PROJECT_CONFIG_KEYS.len(),
    ) {
        let (word, level) = LEVELS[level_index];
        let project_key = PROJECT_CONFIG_KEYS[project_index];
        let text = format!(
            "{project_key} = 'delegated'\nrelease_check = {release_check}\n\
            [daemon]\nenabled = {enabled}\nidle_timeout_secs = {idle}\n\
            max_memory_mb = {memory}\naddress = '{address}'\nlog_level = '{word}'\n"
        );
        let config = Home::with_file(text).load().unwrap();
        prop_assert_eq!(config, UserConfig {
            release_check: Some(release_check),
            daemon: DaemonConfig {
                enabled: Some(enabled),
                idle_timeout_secs: Some(idle),
                max_memory_mb: Some(memory),
                address: Some(address),
                log_level: Some(level),
            },
        });
    }

    /// Unknown keys fail in either user table, even beside valid settings.
    #[test]
    fn generated_unknown_user_keys_are_rejected(suffix in "[a-z0-9]{1,20}") {
        let key = format!("unknown_{suffix}");
        for text in [
            format!("release_check = true\n{key} = false\n"),
            format!("[daemon]\nenabled = true\n{key} = false\n"),
        ] {
            let result = Home::with_file(text).load();
            let error = result.unwrap_err();
            prop_assert!(matches!(&error, ConfigError::Toml { .. }), "{error}");
            prop_assert!(error.to_string().contains(&key));
        }
    }
}
