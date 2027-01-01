// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public log filtering and daemon credential selection in isolated processes.

use std::ffi::OsStr;
use std::path::Path;
use std::process::Command;

use vlie::daemon::token;
use vlie::logging::filter;
use vlie_ipc::{TOKEN_FILE_VAR, TOKEN_VAR};

const CASE: &str = "VLIE_TEST_ENVIRONMENT_CASE";
const MISSING_TOKEN: &str = "VLIE_TEST_ENVIRONMENT_MISSING_TOKEN";

/// Start the current linked test executable with only its named test active.
fn isolated(test: &str, case: &str) -> Command {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args(["--exact", test, "--nocapture"])
        .env(CASE, case);
    command
}

fn assert_child(mut command: Command) {
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn filter_child(test: &str, case: &str, directive: &OsStr) {
    let mut child = isolated(test, case);
    child.env("VLIE_LOG", directive).env_remove("RUST_LOG");
    assert_child(child);
}

#[test]
fn verbose_raises_below_info_and_keeps_more_detailed_levels() {
    let test = "environment_public::verbose_raises_below_info_and_keeps_more_detailed_levels";
    match std::env::var(CASE).as_deref() {
        Ok("default") => {
            let (filter, notice) = filter("warn", true);
            assert!(notice.is_none());
            assert!(filter.to_string().contains("info"), "{filter}");
        }
        Ok("debug") => {
            let (filter, notice) = filter("warn", true);
            assert!(notice.is_none());
            assert_eq!(filter.to_string(), "debug");
        }
        Ok("error") => {
            let (filter, notice) = filter("warn", false);
            assert!(notice.is_none());
            assert_eq!(filter.to_string(), "error");
        }
        Err(std::env::VarError::NotPresent) => {
            for (case, directive) in [("default", ""), ("debug", "debug"), ("error", "error")] {
                filter_child(test, case, OsStr::new(directive));
            }
        }
        other => panic!("unexpected filter test case {other:?}"),
    }
}

#[test]
fn invalid_or_non_unicode_directives_fall_back_with_a_notice() {
    let test = "environment_public::invalid_or_non_unicode_directives_fall_back_with_a_notice";
    match std::env::var(CASE).as_deref() {
        Ok("invalid") => {
            let (filter, notice) = filter("warn", false);
            assert!(notice.is_some());
            assert_eq!(filter.to_string(), "warn");
        }
        #[cfg(unix)]
        Ok("non-unicode") => {
            let (filter, notice) = filter("warn", false);
            assert!(notice.is_some_and(|n| n.contains("Unicode")));
            assert_eq!(filter.to_string(), "warn");
        }
        Err(std::env::VarError::NotPresent) => {
            filter_child(test, "invalid", OsStr::new("not=a=valid["));
            #[cfg(unix)]
            {
                use std::os::unix::ffi::OsStrExt as _;
                filter_child(test, "non-unicode", OsStr::from_bytes(&[0xff, 0xfe]));
            }
        }
        other => panic!("unexpected filter test case {other:?}"),
    }
}

#[test]
fn token_precedence_prefers_flag_then_token_file_var_then_token_var() {
    let test =
        "environment_public::token_precedence_prefers_flag_then_token_file_var_then_token_var";
    match std::env::var(CASE).as_deref() {
        Ok("flag") => {
            let missing = std::env::var_os(MISSING_TOKEN).unwrap();
            assert!(token(Some(Path::new(&missing))).is_err());
        }
        Ok("env-file-missing") => {
            assert!(token(None).is_err());
        }
        Ok("env-file-valid" | "env-var") => {
            assert!(token(None).unwrap().is_some());
        }
        Err(std::env::VarError::NotPresent) => {
            let dir = tempfile::tempdir().unwrap();
            let valid_file = dir.path().join("valid.token");
            let missing_file = dir.path().join("missing.token");
            std::fs::write(&valid_file, "secret-token\n").unwrap();

            // Explicit token file takes precedence over the environment file.
            let mut child = isolated(test, "flag");
            child
                .env(MISSING_TOKEN, &missing_file)
                .env(TOKEN_FILE_VAR, &valid_file)
                .env(TOKEN_VAR, "from-env-var");
            assert_child(child);

            // The environment file takes precedence over the environment token.
            let mut child = isolated(test, "env-file-missing");
            child
                .env(TOKEN_FILE_VAR, &missing_file)
                .env(TOKEN_VAR, "from-env-var");
            assert_child(child);

            // A valid environment file does not require the environment token.
            let mut child = isolated(test, "env-file-valid");
            child.env(TOKEN_FILE_VAR, &valid_file).env_remove(TOKEN_VAR);
            assert_child(child);

            // An empty environment file variable falls back to the token.
            let mut child = isolated(test, "env-var");
            child.env(TOKEN_FILE_VAR, "").env(TOKEN_VAR, "from-env-var");
            assert_child(child);
        }
        other => panic!("unexpected token test case {other:?}"),
    }
}
