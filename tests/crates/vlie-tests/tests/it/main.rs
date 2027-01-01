//! Public client CLI, daemon relay, integration, and workspace command
//! tests.
//!
//! `vlie` runs the `vlied` beside it in the target directory, so both packages
//! should be built together: `cargo test -p vlie -p vlied`, or the whole
//! workspace. A client-only run rebuilds a missing or stale local engine
//! before using the pair.

use vlie_test_support as _;

mod agent_cli;
mod agent_daemon;
mod agent_daemon_status;
mod agent_page;
mod api_change;
mod base_overlay;
mod baseline_cli;
mod build_id;
mod check_cli;
mod check_limit;
mod cli_public;
mod daemon;
mod daemon_e2e;
mod daemon_public;
mod doctor_cli;
mod editor_bridge;
mod editor_replay;
mod engine;
mod engine_fixture;
mod environment_public;
mod exit_codes;
mod fix_cli;
mod handoff_public;
mod init_cli;
mod inspection_cli;
mod ipc_protocol;
mod kmp_metadata;
mod kotlin_source_sets;
mod list_groups;
mod logging;
mod lsp_process;
mod mcp_process;
mod multiplatform;
mod navigation_cli;
#[cfg(unix)]
mod private_network;
mod refactor_cli;
#[cfg(unix)]
mod release_notice;
mod rename_cli;
mod script_cli;
mod script_surfaces;
mod skills_check;
mod smoke;
mod sync_cli;
mod terminal_public;
mod trust_cli;
mod unsaved_buffers;
mod usage_public;
#[cfg(windows)]
mod windows_engine;

/// Path to the `vlie` binary, honoring `NEXTEST_BIN_EXE_vlie` (and runtime
/// `CARGO_BIN_EXE_vlie`) when replaying a `cargo-nextest` archive on another
/// runner, and falling back to the compile-time `CARGO_BIN_EXE_vlie`.
pub(crate) fn vlie_bin() -> String {
    let vlie = vlie_test_support::workspace_bin("vlie", "vlie")
        .to_string_lossy()
        .into_owned();
    let engine = vlied_beside(&vlie);
    engine_fixture::prepare(&vlie, &engine);
    vlie
}

/// The engine `vlie` at `path` runs.
pub(crate) fn vlied_beside(path: &str) -> std::path::PathBuf {
    std::path::Path::new(path).with_file_name(format!("vlied{}", std::env::consts::EXE_SUFFIX))
}

thread_local! {
    static CACHE: tempfile::TempDir = tempfile::tempdir().expect("CLI test cache");
    static CONFIG: tempfile::TempDir = tempfile::tempdir().expect("CLI test config");
}

/// Launch the CLI with a cache and configuration directory scoped to the
/// current test thread and without
/// a daemon, so a test neither shares one with the others nor leaves one
/// behind. `daemon.rs` covers the runs through one.
pub(crate) fn vlie_command() -> std::process::Command {
    without_daemon(vlie_bin())
}

/// [`vlie_command`] for the client at `path`.
pub(crate) fn without_daemon(path: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    let mut command = std::process::Command::new(path);
    command
        .env("VLIE_NO_DAEMON", "1")
        .env("VLIE_NO_RELEASE_CHECK", "1");
    CACHE.with(|cache| {
        command.env("XDG_CACHE_HOME", cache.path());
    });
    CONFIG.with(|config| {
        command.env("XDG_CONFIG_HOME", config.path());
    });
    command
}

mod daemon_log_paths;
mod daemon_os_text;
mod daemon_path_map;
mod engine_installation;
mod hook_events;

mod client_connect;
mod client_forwarding;
mod client_log_reader;
mod client_management;
mod client_relay;
