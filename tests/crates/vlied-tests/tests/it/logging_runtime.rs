// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io::Write as _;

use tracing::level_filters::LevelFilter;
use vlie::cli::LogFormat;
use vlie_lsp_protocol::logging::RECORD_TARGET;
use vlied_logging::logging::{LogMode, LogSettings, WorkerLog, init_daemon, record_stop};

#[test]
fn json_records_carry_span_context() {
    const CHILD: &str = "VLIE_TEST_JSON_LOG";
    if std::env::var_os(CHILD).is_some() {
        let _notice = vlied_logging::logging::install(
            LogSettings {
                mode: LogMode::Cli,
                verbose: false,
                format: LogFormat::Json,
                level: None,
            },
            None,
        );
        let file = tracing::info_span!("file", path = "A.java");
        let _file = file.enter();
        let body = tracing::debug_span!("body", function = "method");
        let _body = body.enter();
        tracing::debug!(work = 2, "analyzed");
        return;
    }
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "logging_runtime::json_records_carry_span_context",
            "--nocapture",
        ])
        .env(CHILD, "1")
        .env("VLIE_LOG", "debug")
        .env_remove("VLIE_PHASES")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let record: serde_json::Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(record["level"], "DEBUG");
    assert_eq!(record["fields"]["work"], 2);
    assert_eq!(record["span"]["name"], "body");
    assert_eq!(record["spans"][0]["path"], "A.java");
    assert_eq!(record["spans"][1]["name"], "body");
}

#[test]
fn disabled_events_respect_process_log_level() {
    const CHILD: &str = "VLIE_TEST_LOG_LEVEL";
    if let Ok(mode) = std::env::var(CHILD) {
        let mode = match mode.as_str() {
            "cli" => LogMode::Cli,
            "lsp" => LogMode::Lsp,
            "daemon" => LogMode::Daemon,
            _ => panic!("unknown log mode {mode}"),
        };
        let _notice = vlied_logging::logging::install(
            LogSettings {
                mode,
                verbose: false,
                format: LogFormat::Human,
                level: None,
            },
            None,
        );
        assert_eq!(LevelFilter::current(), LevelFilter::WARN);
        return;
    }
    for mode in ["cli", "lsp", "daemon"] {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "logging_runtime::disabled_events_respect_process_log_level",
                "--nocapture",
            ])
            .env(CHILD, mode)
            .env("VLIE_LOG", "warn")
            .env_remove("VLIE_PHASES")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{mode}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn check_logs_panics_with_and_without_phases() {
    // A fresh process exercises the global subscriber used by pool workers
    // and lets us assert on stderr without changing other tests' logging.
    const CHILD: &str = "VLIE_TEST_CHECK_LOG";
    if let Ok(format) = std::env::var(CHILD) {
        let format = if format == "json" {
            LogFormat::Json
        } else {
            LogFormat::Human
        };
        let _notice = vlied_logging::logging::install(
            LogSettings {
                mode: LogMode::Cli,
                verbose: false,
                format,
                level: None,
            },
            None,
        );
        let stage = "forcing";
        let message = "body failed";
        tracing::error!(target: "vlie_analysis::driver::unit", file = "C.kt", stage, message, "analysis panicked");
        tracing::info!(target: vlie_analysis::PHASE_TARGET, "[phase] estimate");
        tracing::warn!("ordinary warning");
        tracing::info!("ordinary info");
        drop(tracing::info_span!("ordinary_span"));
        drop(tracing::info_span!("startup_stage", stage = "test"));
        return;
    }
    for (filter, warn, info) in [
        ("off", false, false),
        ("warn", true, false),
        ("[", true, false),
        ("info", true, true),
    ] {
        for phases in [false, true] {
            for format in ["human", "json"] {
                let mut child = std::process::Command::new(std::env::current_exe().unwrap());
                child
                    .args([
                        "--exact",
                        "logging_runtime::check_logs_panics_with_and_without_phases",
                        "--nocapture",
                    ])
                    .env(CHILD, format)
                    .env_remove("VLIE_PHASES")
                    .env("VLIE_LOG", filter);
                if phases {
                    child.env("VLIE_PHASES", "1");
                }
                let output = child.output().unwrap();
                let stderr = String::from_utf8(output.stderr).unwrap();
                assert!(output.status.success(), "{stderr}");
                for detail in ["analysis panicked", "C.kt", "forcing", "body failed"] {
                    assert_eq!(stderr.matches(detail).count(), 1, "{stderr}");
                }
                assert_eq!(
                    stderr.matches("[phase] estimate").count(),
                    usize::from(phases),
                    "{stderr}"
                );
                assert_eq!(stderr.contains("ordinary warning"), warn, "{stderr}");
                assert_eq!(stderr.contains("ordinary info"), info, "{stderr}");
                assert!(!stderr.contains("ordinary_span"), "{stderr}");
                if format == "json" {
                    let stage_closed = stderr
                        .lines()
                        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
                        .any(|record| {
                            record["span"]["name"] == "startup_stage"
                                && record["span"]["stage"] == "test"
                                && record["fields"]["message"] == "close"
                                && record["fields"]["time.busy"].is_string()
                                && record["fields"]["time.idle"].is_string()
                        });
                    assert_eq!(stage_closed, info, "{stderr}");
                    let driver = stderr
                        .lines()
                        .find(|line| line.contains("analysis panicked"))
                        .unwrap();
                    let driver: serde_json::Value = serde_json::from_str(driver).unwrap();
                    assert_eq!(driver["level"], "ERROR");
                    assert_eq!(driver["fields"]["file"], "C.kt");
                    if phases {
                        assert!(stderr.lines().any(|line| line == "[phase] estimate"));
                    }
                } else {
                    assert_eq!(
                        stderr.contains("startup_stage{stage=\"test\"}: close"),
                        info,
                        "{stderr}"
                    );
                }
            }
        }
    }
}

/// A daemon keeps its records whatever the filter says, and no panic's
/// message, whether the panic is a session's or nobody's.
#[test]
fn records_pass_every_filter_without_a_panic_message() {
    const CHILD: &str = "VLIE_TEST_RECORDS";
    if let Ok(format) = std::env::var(CHILD) {
        let format = if format == "json" {
            LogFormat::Json
        } else {
            LogFormat::Human
        };
        let _notice = init_daemon(false, format, None);
        let panics = || {
            let _ = vlie_runtime::isolation::catch(|| panic!("class SecretSource"));
            tracing::error!(
                target: "vlie_analysis::driver::unit",
                message = "SecretSource",
                "analysis panicked"
            );
        };
        panics();
        {
            let scope = vlie_lsp_protocol::logging::Scope::new(std::io::sink());
            let _entered = scope.context().enter();
            panics();
        }
        vlie_lsp_protocol::logging::set_process_origin("check", "/work/space".into());
        panics();
        record_stop("the system reports memory pressure", "/work/space");
        return;
    }
    for format in ["human", "json"] {
        for filter in ["off", "trace"] {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "logging_runtime::records_pass_every_filter_without_a_panic_message",
                    "--nocapture",
                ])
                .env(CHILD, format)
                .env("VLIE_LOG", filter)
                .env_remove("VLIE_PHASES")
                .output()
                .unwrap();
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(output.status.success(), "{stderr}");
            assert_eq!(stderr.matches("a panic").count(), 3, "{filter}: {stderr}");
            let stop = stderr
                .lines()
                .find(|line| line.contains("stopped, as the system reports memory pressure"))
                .expect("the stop is recorded");
            if format == "json" {
                let records: Vec<serde_json::Value> = stderr
                    .lines()
                    .map(|line| {
                        serde_json::from_str(line).unwrap_or_else(|e| panic!("{e}: {line}"))
                    })
                    .collect();
                let stop: serde_json::Value = serde_json::from_str(stop).unwrap();
                assert_eq!(stop["fields"]["workspace"], "/work/space");
                assert_eq!(stop["fields"]["request"], "none");
                assert!(
                    records
                        .iter()
                        .filter(|record| record["target"] == RECORD_TARGET)
                        .all(|record| record.get("span").is_none()
                            && record.get("spans").is_none()),
                    "{stderr}"
                );
            } else {
                for part in ["workspace=/work/space", "request=\"none\""] {
                    assert!(stop.contains(part), "{part}: {stop}");
                }
            }
            for part in ["/work/space", "check", "lsp", "logging_runtime.rs:"] {
                assert!(stderr.contains(part), "{part}: {stderr}");
            }
            assert!(!stderr.contains("SecretSource"), "{filter}: {stderr}");
        }
    }
}

#[test]
fn a_worker_without_the_daemon_log_reports_it() {
    let dir = tempfile::tempdir().unwrap();
    // A directory can't be opened as the log.
    assert!(WorkerLog::open(dir.path()).is_fallback());
    let path = dir.path().join("vlied.log");
    WorkerLog::open(&path).write_all(b"record\n").unwrap();
    assert_eq!(std::fs::read(path).unwrap(), b"record\n");
}
