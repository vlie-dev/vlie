// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

#[cfg(test)]
use vlie_test_support as _;

mod allocator;
mod bench;
mod command;
mod daemon;
mod fix_cli;
mod invocation;
mod query_cli;
mod rename_cli;
mod script_cli;
mod timings;

use vlied::mcp;
use vlied_logging::logging;
use vlied_output::{doctor, list_groups, project_cli, streams};

use std::ffi::OsString;
#[cfg(not(all(windows, feature = "pgo-train")))]
use std::process::exit;

use vlie::BUILD_ID;
use vlie::cli::Commands;
use vlie::handoff::Handoff;
use vlie::terminal::TerminalState;

use crate::command::run_command;
use crate::invocation::Invocation;
use crate::streams::{emit, report};

/// Whether a panic on any thread ends the process with exit code 2. Every
/// command but `vlie lsp` sets it; the language server recovers from the
/// panics of its request handlers and keeps the protocol's exit codes.
static EXIT_ON_PANIC: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Serves as the daemon, and returns the process's exit code.
fn be_daemon(
    foreground: bool,
    verbose: bool,
    log_format: vlie::cli::LogFormat,
    listen: Option<&vlied_transport::listen::Listen>,
) -> i32 {
    vlie_runtime::memory::set_purge(allocator::purge);
    let config = vlie_sync_dispatch::config::DaemonConfig::effective(|warning| {
        report(format_args!("{warning}"));
    });
    let log_notice = logging::init_daemon(verbose, log_format, config.log_level);
    if std::env::var_os("VLIE_PHASES").is_some() {
        vlie_runtime::phase_spans::enable();
    }
    daemon::serve(&config, log_notice, foreground, listen)
}

fn main() {
    let args: Vec<OsString> = std::env::args_os().collect();
    if args
        .get(1)
        .is_some_and(|arg| arg == vlie_release_check::WORKER_ARG)
    {
        if let Some(root) = args.get(2) {
            use std::io::{IsTerminal as _, Write as _};
            let root = std::path::Path::new(root);
            let config = args.get(3).map(std::path::Path::new);
            if std::io::stderr().is_terminal()
                && vlie_sync_dispatch::config::release_online(root, config)
            {
                vlie_release_check::check_and_notify(|message| {
                    writeln!(std::io::stderr(), "{message}").is_ok()
                });
            }
        }
        return;
    }
    let (args, handoff) = match Invocation::of_this_process() {
        // Answered before anything else starts: `vlie` asks it of its
        // sibling ahead of every command (REQ-0768).
        Ok(Invocation::BuildId) => {
            std::process::exit(match emit(format_args!("{BUILD_ID}\n")) {
                Ok(()) => 0,
                Err(code) => code,
            });
        }
        Ok(Invocation::EditorProtocol) => std::process::exit(invocation::report_editor_protocol()),
        Ok(Invocation::Background(handoff, listen)) => {
            std::process::exit(daemon::launch(&handoff, listen.as_ref()))
        }
        Ok(Invocation::Serve(listen)) => std::process::exit(be_daemon(
            false,
            false,
            vlie::cli::LogFormat::Human,
            listen.as_ref(),
        )),
        Ok(Invocation::Foreground {
            verbose,
            log_format,
            listen,
        }) => std::process::exit(be_daemon(true, verbose, log_format, listen.as_ref())),
        Ok(Invocation::LogRelay(path)) => std::process::exit(vlied_logging::log::relay(&path)),
        Ok(Invocation::Oneshot(args, handoff)) => (args, handoff),
        Err(code) => std::process::exit(code),
    };
    // The default hook prints the panic message; then a panic that no
    // isolation boundary catches ends the process with exit code 2 like every
    // other failed run, never Rust's panic status 101 (REQ-0729). A panic the
    // analysis driver or the fix offers catch stays a diagnostic or a skipped
    // provider (REQ-9888, REQ-1460).
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        default_hook(info);
        if EXIT_ON_PANIC.load(std::sync::atomic::Ordering::Relaxed)
            && !vlie_runtime::isolation::is_isolated()
        {
            std::process::exit(2);
        }
    }));
    reset_sigpipe();
    if let Some(umask) = handoff.umask {
        vlie::daemon::set_umask(umask);
    }
    vlie_runtime::memory::set_purge(allocator::purge);
    let mut invocation = match vlie::cli::parse(&args, terminal_state(&handoff)) {
        Ok(invocation) => invocation,
        Err(code) => std::process::exit(code),
    };
    if invocation.cli.command.is_none() {
        std::process::exit(invocation::refuse());
    }
    let startup_failure = if matches!(invocation.cli.command, Some(Commands::Lsp { .. })) {
        1
    } else {
        2
    };
    // Logging names the workspace from the invocation, so install the
    // worker's scope and translate its paths before initializing the log.
    let session_paths = match vlie_sync_dispatch::path_map::SessionPaths::in_worker() {
        Ok(Some(paths)) => {
            if let Err(error) = paths
                .install()
                .and_then(|()| vlied_transport::paths::translate_cli(&mut invocation.cli, paths))
            {
                project_cli::report_failure(error);
                std::process::exit(startup_failure);
            }
            Some(paths)
        }
        Ok(None) => None,
        Err(error) => {
            project_cli::report_failure(error);
            std::process::exit(startup_failure);
        }
    };
    let mode = if matches!(invocation.cli.command, Some(Commands::Lsp { .. })) {
        logging::LogMode::Lsp
    } else {
        logging::LogMode::Cli
    };
    logging::init_command(mode, &invocation.cli, handoff.daemon_log.as_deref());
    // The work runs on a thread with the analysis stack, which the depth
    // budget is sized against and `VLIE_STACK_SIZE` sets (REQ-9954).
    let stack = vlie_runtime::depth::stack_size();
    logging::stack_warning();
    let notice = (cfg!(unix)
        && handoff.daemon_process.is_none()
        && handoff.client_build_id.is_some()
        && terminal_state(&handoff).stderr_tty)
        .then(|| vlie::cli::release_notice_root(&invocation.cli))
        .flatten()
        .map(|root| (root.to_owned(), invocation.cli.config.clone()));
    let spawned = std::thread::Builder::new()
        .stack_size(stack)
        .spawn(move || {
            if let Some(paths) = session_paths
                && let Err(error) = vlie_sync_dispatch::load_project_config(paths.root())
            {
                project_cli::report_failure(error);
                return startup_failure;
            }
            run_command(&args, &handoff, invocation, None)
        });
    let worker = match spawned {
        Ok(worker) => worker,
        Err(e) => {
            // A failed start is a failed run, which exits 2 (REQ-3227).
            report(format_args!(
                "Error: the analysis thread with a {} MiB stack didn't start: {e}",
                stack / (1024 * 1024)
            ));
            std::process::exit(2);
        }
    };
    let code = worker_exit_code(&worker.join());
    if matches!(code, 0 | 1)
        && let Some((root, config)) = notice
    {
        vlie::release_notice::launch_terminal_worker(&root, config.as_deref());
    }
    exit(code);
}

/// Ends the training run through the C runtime, which writes the profile at
/// exit. On Windows `std::process::exit` ends the process past it.
#[cfg(all(windows, feature = "pgo-train"))]
fn exit(code: i32) -> ! {
    unsafe extern "C" {
        #[link_name = "exit"]
        fn c_exit(status: std::ffi::c_int) -> !;
    }
    // SAFETY: the C runtime every MSVC build links defines `exit` with this
    // signature, and any status is valid.
    unsafe { c_exit(code) }
}

/// The process exit code once the worker thread has finished. A panic is an
/// internal failure, which exits 2 like every other failed run (REQ-3227);
/// the panic hook has already printed the panic message.
fn worker_exit_code(result: &std::thread::Result<i32>) -> i32 {
    worker_exit_code_with(result, &mut std::io::stderr())
}

fn worker_exit_code_with(
    result: &std::thread::Result<i32>,
    stderr: &mut dyn std::io::Write,
) -> i32 {
    match result {
        Ok(code) => *code,
        Err(_) => {
            let _ = writeln!(stderr, "Error: internal failure; the analysis panicked");
            2
        }
    }
}

/// The exit code of a `vlie check` that produced no answer: a configuration
/// error or analysis canceled before every file was checked. Both exit 2
/// (REQ-3227), so a caller can tell a failed run from a clean one.
fn check_failure_exit(error: &vlied::CheckError, stderr: &mut dyn std::io::Write) -> i32 {
    if matches!(error, vlied::CheckError::Baseline(_)) {
        let _ = writeln!(stderr, "Error: {}", project_cli::format_error_chain(error));
    } else {
        let _ = writeln!(stderr, "Error: {error}");
    }
    2
}

fn run_watch_command(
    project_dir: &std::path::Path,
    options: &vlied::WatchOptions<'_>,
    stdout: &mut dyn std::io::Write,
    stderr: &mut dyn std::io::Write,
) -> i32 {
    if let Err(e) = vlied::run_check_watch(project_dir, options, stdout, stderr) {
        if matches!(e, vlied::WatchError::Baseline(_)) {
            let _ = writeln!(stderr, "Error: {}", project_cli::format_error_chain(&e));
        } else {
            let _ = writeln!(stderr, "Error: {e}");
        }
        return 2;
    }
    0
}

/// Restore the default (terminate) disposition for `SIGPIPE`.
///
/// Rust's runtime ignores `SIGPIPE` by default, so a write to a closed pipe
/// (piping `vlie check`'s output into `less`/`head` and quitting early) comes
/// back as an `Err` instead of killing the process — and `println!`/`print!`
/// unconditionally panic on that `Err`. Every well-behaved Unix CLI (`cat`,
/// `grep`, ...) instead lets `SIGPIPE` terminate the process directly, so a
/// closed reader ends the writer silently rather than panicking. A no-op on
/// non-Unix targets, which have no `SIGPIPE` to reset.
#[cfg(unix)]
fn reset_sigpipe() {
    // SAFETY: `signal` with `SIG_DFL` for `SIGPIPE` only restores libc's own
    // default disposition; it has no preconditions beyond running before any
    // I/O that could trigger the signal, which this call, at the very start
    // of `main`, satisfies.
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
}

#[cfg(not(unix))]
fn reset_sigpipe() {}

/// The terminal the command's streams end up on: the client's for a daemon's
/// worker, which itself writes to pipes.
fn terminal_state(handoff: &Handoff) -> TerminalState {
    let detected = (handoff.stdout_terminal.is_none() || handoff.stderr_terminal.is_none())
        .then(TerminalState::detect);
    let stdout_tty = handoff
        .stdout_terminal
        .unwrap_or_else(|| detected.is_some_and(|state| state.stdout_tty));
    let stderr_tty = handoff
        .stderr_terminal
        .unwrap_or_else(|| detected.is_some_and(|state| state.stderr_tty));
    TerminalState::new(stdout_tty, std::env::var_os("NO_COLOR").as_deref())
        .with_stderr_tty(stderr_tty)
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie::cli::OutputFormat;

    #[test]
    fn a_canceled_check_exits_2_with_an_error_line() {
        let mut stderr = Vec::new();
        let error = vlied::CheckError::Analysis(vlie_analysis::DriverError::Cancelled);
        assert_eq!(check_failure_exit(&error, &mut stderr), 2);
        let stderr = String::from_utf8(stderr).unwrap();
        assert!(stderr.starts_with("Error: "), "{stderr}");
    }

    #[test]
    fn strict_check_structural_failure_exits_2() {
        let mut stderr = Vec::new();
        let error = vlied::CheckError::Structural("A.java: broken: ExprId out of range".into());
        assert_eq!(check_failure_exit(&error, &mut stderr), 2);
        let stderr = String::from_utf8(stderr).unwrap();
        assert!(
            stderr.contains("A.java: broken: ExprId out of range"),
            "{stderr}"
        );
    }

    struct FullDevice;

    impl std::io::Write for FullDevice {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::from(std::io::ErrorKind::StorageFull))
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Err(std::io::Error::from(std::io::ErrorKind::StorageFull))
        }
    }

    /// REQ-3227, issue #527: a panic in the worker is an internal failure,
    /// so the process exits 2, never Rust's panic status 101 — even when
    /// stderr itself fails on write.
    #[test]
    fn a_worker_panic_exits_2() {
        let result: std::thread::Result<i32> =
            std::thread::spawn(|| panic!("analysis failed")).join();

        assert_eq!(worker_exit_code(&result), 2);
        assert_eq!(worker_exit_code_with(&result, &mut FullDevice), 2);
    }

    #[test]
    fn a_worker_that_returns_exits_with_its_code() {
        assert_eq!(worker_exit_code(&std::thread::spawn(|| 0).join()), 0);
        assert_eq!(worker_exit_code(&std::thread::spawn(|| 1).join()), 1);
        assert_eq!(worker_exit_code(&std::thread::spawn(|| 2).join()), 2);
    }

    /// REQ-3227: `vlie check --watch` exits 2 without panicking when either
    /// stdout or stderr fails to write (such as `/dev/full`).
    #[test]
    fn watch_exits_2_when_either_output_stream_fails() {
        let tmp = tempfile::TempDir::new().unwrap();
        std::fs::write(tmp.path().join("Bad.java"), "class Bad {").unwrap();

        let options = vlied::WatchOptions {
            strict: false,
            baseline: None,
            daemon_process: None,
            stale_build_files: &[],
            config_path: None,
            format: OutputFormat::Text,
            color: false,
            output_path: None,
            quiet: false,
            jobs: None,
            scope: vlied::WatchScope::All,
            synced: false,
            min_severity: None,
            limit: None,
        };

        let mut stderr = Vec::new();
        assert_eq!(
            run_watch_command(tmp.path(), &options, &mut FullDevice, &mut stderr),
            2
        );
        assert!(
            String::from_utf8(stderr).unwrap().starts_with("Error:"),
            "expected an Error line on healthy stderr when stdout fails"
        );

        let mut stdout = Vec::new();
        assert_eq!(
            run_watch_command(tmp.path(), &options, &mut stdout, &mut FullDevice),
            2
        );
    }

    #[test]
    fn check_failure_exit_prints_baseline_error_chain() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing-baseline.jsonl");
        let baseline_err = vlie_workspace::read_baseline(&missing, dir.path()).unwrap_err();
        let error = vlied::CheckError::Baseline(baseline_err);
        let mut stderr = Vec::new();
        assert_eq!(check_failure_exit(&error, &mut stderr), 2);
        let stderr = String::from_utf8(stderr).unwrap();
        assert!(stderr.starts_with("Error: "), "{stderr}");
        assert!(stderr.contains("missing-baseline.jsonl"), "{stderr}");
    }

    #[test]
    fn terminal_state_applies_handoff_overrides() {
        let handoff = Handoff {
            stdout_terminal: Some(true),
            stderr_terminal: Some(false),
            ..Handoff::default()
        };
        let state = terminal_state(&handoff);
        assert!(state.stdout_tty);
        assert!(!state.stderr_tty);

        let flipped = Handoff {
            stdout_terminal: Some(false),
            stderr_terminal: Some(true),
            ..Handoff::default()
        };
        let state = terminal_state(&flipped);
        assert!(!state.stdout_tty);
        assert!(state.stderr_tty);
    }
}
