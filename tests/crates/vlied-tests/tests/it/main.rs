// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The `vlied` binary's own surface. The commands it runs are tested through
//! `vlie`, in the root package's `tests/it`. These tests also make Cargo and
//! nextest build the binary that suite runs.

use vlie_test_support as _;

/// Serialize tests that install the process-wide interrupt handler.
static TEST_INTERRUPT_LOCK: parking_lot::Mutex<()> = parking_lot::Mutex::new(());

/// Serialize tests that start or stop the process-global live trace recorder
/// or observe `tracing` callsites via `with_default`.
pub(crate) static TEST_TRACE_LOCK: parking_lot::Mutex<()> = parking_lot::Mutex::new(());

/// Run `work` under a thread-local subscriber that counts `tracing` events
/// matching `target`, serialized with [`TEST_TRACE_LOCK`] and rebuilding the
/// callsite interest cache so concurrent tests cannot hide trace probes.
pub(crate) fn count_trace_target<R>(target: &'static str, work: impl FnOnce() -> R) -> (R, usize) {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tracing_subscriber::layer::SubscriberExt as _;

    struct TargetCounter {
        target: &'static str,
        count: Arc<AtomicUsize>,
    }

    impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for TargetCounter {
        fn on_event(
            &self,
            event: &tracing::Event<'_>,
            _ctx: tracing_subscriber::layer::Context<'_, S>,
        ) {
            if event.metadata().target() == self.target {
                self.count.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    let _guard = TEST_TRACE_LOCK.lock();
    let count = Arc::new(AtomicUsize::new(0));
    let subscriber = tracing_subscriber::registry().with(TargetCounter {
        target,
        count: Arc::clone(&count),
    });
    let result = tracing::subscriber::with_default(subscriber, || {
        tracing::callsite::rebuild_interest_cache();
        work()
    });
    (result, count.load(Ordering::Relaxed))
}

mod agent_output;
mod baseline_output;
mod body_edit;
mod check_core_contract;
mod check_engine;
mod check_fix_engine;
mod cst_dump_engine;
mod diagnostics_engine;
mod doctor_public;
mod editor_script;
mod fix_edit_commands_contract;
mod fmt_engine;
mod format_cli_options_contract;
mod gitlab_output;
mod init_output;
mod load_engine;
mod load_scope_contract;
mod logging_contract;
mod logging_log_contract;
mod logging_runtime;
mod logging_trace_contract;
mod output_agent_index;
mod output_cli_surface_contract;
mod output_doctor_project_contract;
mod output_fix_lines;
mod output_formats;
mod output_github_property;
mod output_limit;
mod output_limit_property;
mod output_list_groups_contract;
mod output_path_spellings;
mod output_rendering_contract;
mod output_severity_contract;
mod output_streams;
mod overlay_engine;
mod path_translation;
mod project_output;
mod rotating_log;
mod scope_engine;
mod script;
mod single_fix_engine;
mod store_costs;
mod toolchain_engine;
mod transaction_engine;
mod transport_listen;
mod transport_path_stream;
mod transport_paths_contract;
mod transport_pipes;
mod transport_streams;
mod transport_streams_listen_contract;
mod watch_lifecycle_contract;
mod watch_output_engine;
mod watch_session_engine;
mod worker_client_engine;
mod working_set_engine;
mod workspace_bench;
mod workspace_session_engine;
mod worktrees;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn vlied_path() -> PathBuf {
    vlie_test_support::workspace_bin("vlied", "vlied")
}

fn vlied(args: &[&str]) -> Output {
    Command::new(vlied_path())
        .args(args)
        .output()
        .expect("vlied runs")
}

/// The line `vlied --build-id` prints, with nothing on stderr.
fn build_id() -> String {
    let output = vlied(&["--build-id"]);
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).expect("a UTF-8 line");
    let line = stdout.strip_suffix('\n').expect("one line");
    assert!(!line.contains('\n'), "{stdout}");
    line.to_owned()
}

#[test]
fn build_id_names_the_version_commit_profile_and_store_format() {
    let path = vlied_path();
    let profile = path.parent().and_then(Path::file_name).unwrap();

    let actual = build_id();
    assert_eq!(actual, vlie::BUILD_ID);
    assert_eq!(
        actual,
        format!(
            "{}+{}.{}.store{}",
            env!("CARGO_PKG_VERSION"),
            vlie::BUILD_COMMIT,
            profile.to_string_lossy(),
            vlie_store::STORE_FORMAT_VERSION
        )
    );
}

/// The client and engine can parse and render usage from a small caller stack.
#[test]
fn argument_parser_runs_on_a_one_mib_stack() {
    for stack in [1024 * 1024, 768 * 1024] {
        std::thread::Builder::new()
            .stack_size(stack)
            .spawn(|| {
                let terminal = vlie::terminal::TerminalState::new(false, None);
                let args = ["vlie", "check"].map(std::ffi::OsString::from);
                let invocation = vlie::cli::parse(&args, terminal).expect("valid command");
                assert!(matches!(
                    invocation.cli.command,
                    Some(vlie::cli::Commands::Check(_))
                ));
                let args = ["vlie", "check", "--unknown"].map(std::ffi::OsString::from);
                assert!(matches!(vlie::cli::parse(&args, terminal), Err(2)));
                let args = ["vlie", "--path-map", "a:b", "version"];
                let error =
                    vlie::cli::usage_error(&args, "--path-map requires a daemon-forwarded command")
                        .unwrap();
                assert_eq!(
                    error.message,
                    "--path-map requires a daemon-forwarded command"
                );
                assert!(
                    error.usage.starts_with("usage: vlie version"),
                    "{}",
                    error.usage
                );
                let args = ["vlie", "check", "--stdin", "--language", "java"]
                    .map(std::ffi::OsString::from);
                let invocation = vlie::cli::parse(&args, terminal).expect("valid command");
                let error = vlie::cli::terminal_input_error(&args, &invocation.cli, true)
                    .unwrap()
                    .expect("terminal input is refused");
                assert!(
                    error.message.contains("--stdin needs source text"),
                    "{}",
                    error.message
                );
                assert!(
                    error.usage.starts_with("usage: vlie check"),
                    "{}",
                    error.usage
                );
            })
            .unwrap()
            .join()
            .unwrap();
    }
}

#[test]
fn only_the_invocation_forms_run() {
    for args in [
        &[][..],
        &["check"],
        &["--build-id", "check"],
        &["--editor-protocol", "check"],
        &["--oneshot"],
        &["--oneshot", "--verbose"],
        &["--oneshot", "--client-build-id=x"],
        &["--serve", "check"],
        &["--serve", "--verbose"],
        &["--background", "--verbose"],
        &["--foreground", "--verbose", "--verbose"],
        &["--foreground", "--log-format"],
        &["--foreground", "--log-format", "xml"],
        &[
            "--foreground",
            "--log-format",
            "json",
            "--log-format",
            "json",
        ],
        &["--background", "--log-format", "json"],
        &["--serve", "--log-format", "json"],
    ] {
        let output = vlied(args);

        assert_eq!(output.status.code(), Some(2), "{args:?}: {output:?}");
        assert!(output.stdout.is_empty(), "{args:?}: {output:?}");
        assert_eq!(
            String::from_utf8_lossy(&output.stderr),
            concat!(
                "usage: vlied --oneshot <command> ... | ",
                "vlied --background [--listen <addr> [--token-file <path>]] ",
                "[--allow-root <dir>] [--token-root <dir>] [--allow-library-root <dir>] | ",
                "vlied --foreground [--verbose] [--log-format json] ",
                "[--listen <addr> [--token-file <path>]] ",
                "[--allow-root <dir>] [--token-root <dir>] [--allow-library-root <dir>] | ",
                "vlied --build-id | vlied --editor-protocol\n"
            ),
            "{args:?}"
        );
    }
}

/// REQ-3681: the inspection form reports the engine's protocol without serving.
#[test]
fn editor_protocol_is_an_inspection_form() {
    let run_dir = tempfile::tempdir().unwrap();
    let output = Command::new(vlied_path())
        .arg("--editor-protocol")
        .env("VLIE_DAEMON_DIR", run_dir.path())
        .output()
        .expect("vlied runs");
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    let identity: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(identity["build_id"], build_id());
    assert_eq!(
        identity["editor_protocol"],
        vlie_lsp::protocol::EDITOR_PROTOCOL
    );
    assert_eq!(
        identity["editor_features"],
        vlie_lsp::protocol::experimental()["vlie"]
    );
    assert!(!run_dir.path().join("vlie").exists());
}

/// REQ-0768: the engine that runs checks the client's build itself.
#[test]
fn a_client_of_another_build_runs_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join(".vlie.toml");
    let init = |client: &str| {
        Command::new(vlied_path())
            .args(["--oneshot", &format!("--client-build-id={client}"), "init"])
            .current_dir(dir.path())
            .output()
            .expect("vlied runs")
    };

    let output = init("0.0.0+other.debug.store1");
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.starts_with("vlie: broken installation: the engine at "),
        "{stderr}"
    );
    assert!(
        stderr.contains("vlie is build 0.0.0+other.debug.store1"),
        "{stderr}"
    );
    assert!(!config.exists(), "the command ran");

    let output = init(&build_id());
    assert!(output.status.success(), "{output:?}");
    assert!(config.exists());
}

/// REQ-0768: a daemon of another build would listen where its client doesn't
/// look, so none is started.
#[test]
fn a_client_of_another_build_starts_no_daemon() {
    let run_dir = tempfile::tempdir().unwrap();
    for form in ["--background", "--foreground"] {
        let output = Command::new(vlied_path())
            .args([form, "--client-build-id=0.0.0+other.debug.store1"])
            .env("VLIE_DAEMON_DIR", run_dir.path())
            .output()
            .expect("vlied runs");
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("vlie is build 0.0.0+other.debug.store1"),
            "{stderr}"
        );
    }
    assert!(!run_dir.path().join("vlie").exists());
}

/// REQ-0761: a start of the daemon that asks for anything else is a usage
/// error, and starts none.
#[test]
fn a_malformed_daemon_start_is_refused() {
    let run_dir = tempfile::tempdir().unwrap();
    let identity = format!("--client-build-id={}", build_id());
    for extra in [
        &["--bogus"][..],
        &["check"],
        &["--serve"],
        &[&identity, "check"],
        &["--stdout-terminal=true"],
        &["--umask=nonsense"],
        &["--allow-root"],
        &["--token-root"],
        &["--allow-library-root"],
    ] {
        for form in ["--background", "--foreground", "--serve"] {
            let output = Command::new(vlied_path())
                .arg(form)
                .args(extra)
                .env("VLIE_DAEMON_DIR", run_dir.path())
                .output()
                .expect("vlied runs");
            assert_eq!(
                output.status.code(),
                Some(2),
                "{form} {extra:?}: {output:?}"
            );
            assert!(output.stdout.is_empty(), "{form} {extra:?}: {output:?}");
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                stderr.contains("vlied --background"),
                "{form} {extra:?}: {stderr}"
            );
        }
    }
    assert!(!run_dir.path().join("vlie").exists());
}

#[test]
fn oneshot_reports_usage_errors_as_vlie() {
    let output = vlied(&["--oneshot", "check", "--bogus"]);

    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("usage: vlie check"), "{stderr}");
}
mod watch_engine;
mod waves_engine;
mod waves_worker_contract;

mod format_organization;
mod format_selection;
mod trace_recording;
mod transport_listening;

/// Simulate the retained interned data of a large check to cross the real
/// rebuild ceiling with only a few waves of small sources.
pub(crate) fn seed_rebuild_pressure(db: &vlie_salsa::VlieDatabase) {
    for i in 0..=vlied_check::RebuildCeiling::CHECK.structs {
        vlie_salsa::TypeId::new(
            db,
            vlie_salsa::DeclOrigin::Bytecode,
            vlie_salsa::FqName::from_segments("rebuild_test", &[&format!("C{i}")]),
        );
    }
}
mod check_fix_rebuild_contract;
mod check_rebuild_contract;
mod daemon_command_contract;
mod daemon_control_contract;
mod daemon_editors_contract;
mod daemon_host_contract;
mod daemon_invocation_contract;
mod daemon_launch_contract;
mod daemon_lifecycle_contract;
mod daemon_mcp_host_contract;
mod daemon_mcp_stream_contract;
mod daemon_mcp_sync_contract;
mod daemon_pressure_linux_contract;
mod daemon_pressure_macos_contract;
mod daemon_pressure_other_contract;
mod daemon_process_exit_contract;
mod daemon_reclaim_contract;
mod daemon_root_watch_contract;
mod daemon_session_contract;
mod daemon_worker_contract;
mod diagnostic_reporting_parity_contract;
mod editor_buffer_query_contract;
mod editor_transaction_revision_contract;
mod fix_cli_contract;
mod fix_selection_contract;
mod interrupt_handler_contract;
mod load_error_contract;
mod mcp_provenance_contract;
mod navigation_inspection_contract;
mod navigation_listing_contract;
mod navigation_locations_contract;
mod overlay_validation_contract;
mod query_cli_contract;
mod refactor_transaction_contract;
mod rename_cli_contract;
mod scope_lookup_contract;
mod script_cli_contract;
mod script_staged_analysis_contract;
mod script_transaction_contract;
mod session_retry_contract;
mod staged_overlay_contract;
mod strict_structure_contract;
mod timing_output_contract;
mod watch_start_contract;
mod wave_order_contract;
mod worker_request_contract;
mod workspace_recovery_contract;
