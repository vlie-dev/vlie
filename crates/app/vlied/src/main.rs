// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlied::{
    allocator,
    command::run_command,
    daemon,
    invocation::{self, Invocation},
    process::{exit_on_panic, terminal_state, worker_exit_code},
};

#[global_allocator]
static GLOBAL: allocator::CountingAlloc = allocator::CountingAlloc::new();
use vlied_logging::logging;
use vlied_output::{project_cli, streams};

use std::ffi::OsString;
#[cfg(not(all(windows, feature = "pgo-train")))]
use std::process::exit;

use vlie::BUILD_ID;
use vlie::cli::Commands;

use streams::{emit, report};

/// Serves as the daemon, and returns the process's exit code.
fn be_daemon(
    foreground: bool,
    verbose: bool,
    log_format: vlie::cli::LogFormat,
    listen: Option<&vlied_transport::listen::Listen>,
) -> i32 {
    vlie_runtime::memory::set_purge(allocator::purge);
    let config = vlie_sync_dispatch::config::DaemonConfig::effective(
        |key| std::env::var_os(key),
        |warning| report(format_args!("{warning}")),
    );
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
        if exit_on_panic() && !vlie_runtime::isolation::is_isolated() {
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
