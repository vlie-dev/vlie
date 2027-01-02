// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public log filtering, daemon credential selection and release launch.

use std::ffi::{OsStr, OsString};
use std::path::Path;

use vlie::daemon::resolve_token;
use vlie::logging::resolve_filter;
use vlie_ipc::{TOKEN_FILE_VAR, TOKEN_VAR, Token};

#[test]
fn verbose_raises_below_info_and_keeps_more_detailed_levels() {
    for (directive, verbose, expected) in [
        ("", true, "info"),
        ("error", true, "info"),
        ("warn", true, "info"),
        ("info", true, "info"),
        ("debug", true, "debug"),
        ("trace", true, "trace"),
        ("error", false, "error"),
    ] {
        let (filter, notice) = resolve_filter("warn", verbose, None, |key| {
            (key == "VLIE_LOG").then(|| OsString::from(directive))
        });
        assert!(notice.is_none(), "{directive}");
        assert_eq!(filter.to_string(), expected, "{directive}");
    }
}

#[test]
fn invalid_or_non_unicode_directives_fall_back_with_a_notice() {
    let check = |directive: &OsStr| {
        let (filter, notice) = resolve_filter("warn", false, None, |key| {
            (key == "VLIE_LOG").then(|| directive.to_owned())
        });
        assert_eq!(filter.to_string(), "warn");
        notice.expect("invalid filter has a notice")
    };
    assert!(check(OsStr::new("not=a=valid[")).contains("doesn't parse"));
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt as _;
        assert!(check(OsStr::from_bytes(&[0xff, 0xfe])).contains("Unicode"));
    }
}

#[test]
fn log_filter_respects_config_then_vlie_log_then_rust_log() {
    use vlie_config::LogLevel;
    let var = |key: &str| match key {
        "VLIE_LOG" => Some(OsString::from("debug")),
        "RUST_LOG" => Some(OsString::from("trace")),
        _ => None,
    };
    let (filter, notice) = resolve_filter("warn", false, Some(LogLevel::Error), |_| {
        panic!("a configured log level must not consult environment variables")
    });
    assert_eq!(filter.to_string(), "error");
    assert!(notice.is_none());
    assert_eq!(
        resolve_filter("warn", false, None, var).0.to_string(),
        "debug"
    );
    assert_eq!(
        resolve_filter("warn", false, None, |key| {
            if key == "VLIE_LOG" { None } else { var(key) }
        })
        .0
        .to_string(),
        "trace"
    );
    assert_eq!(
        resolve_filter("warn", false, None, |_| None).0.to_string(),
        "warn"
    );
    assert_eq!(
        resolve_filter("warn", false, None, |key| {
            if key == "VLIE_LOG" {
                Some(OsString::new())
            } else {
                var(key)
            }
        })
        .0
        .to_string(),
        "warn"
    );
}

#[test]
fn token_precedence_prefers_flag_then_token_file_var_then_token_var() {
    use std::io;
    let valid = Path::new("valid.token");
    let missing = Path::new("missing.token");
    let read = |path: &Path| {
        if path == valid {
            Ok(Token::new("from-file").unwrap())
        } else {
            assert_eq!(path, missing);
            Err(io::Error::from(io::ErrorKind::NotFound))
        }
    };
    let env = |key: &str| match key {
        TOKEN_FILE_VAR => Some(valid.as_os_str().to_owned()),
        TOKEN_VAR => Some(OsString::from("from-environment")),
        _ => None,
    };
    assert_eq!(
        resolve_token(Some(missing), env, read).unwrap_err().kind(),
        io::ErrorKind::NotFound
    );
    assert!(
        resolve_token(Some(valid), |_| panic!("explicit file wins"), read)
            .unwrap()
            .is_some()
    );
    assert!(
        resolve_token(
            None,
            |key| {
                if key == TOKEN_FILE_VAR {
                    Some(missing.as_os_str().to_owned())
                } else {
                    env(key)
                }
            },
            read
        )
        .is_err()
    );
    assert!(
        resolve_token(
            None,
            |key| {
                assert_eq!(key, TOKEN_FILE_VAR);
                Some(valid.as_os_str().to_owned())
            },
            read
        )
        .unwrap()
        .is_some()
    );
    for file in [None, Some(OsString::new())] {
        assert!(
            resolve_token(
                None,
                |key| if key == TOKEN_FILE_VAR {
                    file.clone()
                } else {
                    env(key)
                },
                |_| panic!("empty file variable must not open a file")
            )
            .unwrap()
            .is_some()
        );
    }
    assert!(
        resolve_token(None, |_| None, |_| panic!("no token file"))
            .unwrap()
            .is_none()
    );
    assert!(
        resolve_token(
            None,
            |key| (key == TOKEN_VAR).then(|| OsString::from(" ")),
            |_| panic!("no token file")
        )
        .unwrap()
        .is_none()
    );
}

#[test]
fn release_worker_skips_disabled_output_and_unavailable_executable() {
    use vlie::release_notice::{WorkerLaunch, launch_worker};

    for (terminal, enabled) in [(false, true), (true, false), (false, false)] {
        launch_worker(
            WorkerLaunch {
                root: Path::new("project"),
                config: None,
                terminal,
                enabled,
            },
            || panic!("a disabled release check must not locate the executable"),
            |_| panic!("a disabled release check must not launch a worker"),
        );
    }
    launch_worker(
        WorkerLaunch {
            root: Path::new("project"),
            config: None,
            terminal: true,
            enabled: true,
        },
        || Err(std::io::Error::from(std::io::ErrorKind::NotFound)),
        |_| panic!("without a client path no worker can be launched"),
    );
}

#[test]
fn release_worker_passes_root_and_config_and_tolerates_failed_spawn() {
    use vlie::release_notice::{WorkerLaunch, launch_worker};

    let exe = Path::new("installation/vlie");
    let root = Path::new("workspace root");
    for config in [None, Some(Path::new("my configuration.toml"))] {
        let mut observed = false;
        launch_worker(
            WorkerLaunch {
                root,
                config,
                terminal: true,
                enabled: true,
            },
            || Ok(exe.to_owned()),
            |command| {
                observed = true;
                assert_eq!(
                    Path::new(command.get_program()),
                    exe.with_file_name(format!("vlied{}", std::env::consts::EXE_SUFFIX))
                );
                let mut expected = vec![
                    OsString::from(vlie_release_check::WORKER_ARG),
                    root.as_os_str().to_owned(),
                ];
                expected.extend(config.map(|p| p.as_os_str().to_owned()));
                assert_eq!(
                    command.get_args().map(OsString::from).collect::<Vec<_>>(),
                    expected
                );
                Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied))
            },
        );
        assert!(observed);
    }
}

#[test]
fn native_log_filters_observe_process_environment_and_configured_level() {
    use vlie::logging::{daemon_filter, filter};
    use vlie_config::LogLevel;
    for verbose in [false, true] {
        let expected = resolve_filter("warn", verbose, None, |key| std::env::var_os(key));
        let actual = filter("warn", verbose);
        assert_eq!(actual.0.to_string(), expected.0.to_string());
        assert_eq!(actual.1, expected.1);
        let expected = resolve_filter("warn,vlied::daemon=info", verbose, None, |key| {
            std::env::var_os(key)
        });
        let actual = daemon_filter(None, verbose);
        assert_eq!(actual.0.to_string(), expected.0.to_string());
        assert_eq!(actual.1, expected.1);
        assert_eq!(
            daemon_filter(Some(LogLevel::Debug), verbose).0.to_string(),
            "debug"
        );
    }
}

#[test]
fn native_token_file_is_read_and_errors_are_preserved() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("token");
    assert_eq!(
        vlie::daemon::token(Some(&path)).unwrap_err().kind(),
        std::io::ErrorKind::NotFound
    );
    std::fs::write(&path, "valid-token\n").unwrap();
    assert!(vlie::daemon::token(Some(&path)).unwrap().is_some());
    std::fs::write(&path, " ").unwrap();
    assert!(vlie::daemon::token(Some(&path)).is_err());
}
