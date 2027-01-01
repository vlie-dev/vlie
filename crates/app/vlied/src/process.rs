// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Engine process exit policy and client-terminal settings.

use vlie::handoff::Handoff;
use vlie::terminal::TerminalState;
use vlied_output::project_cli;

/// Whether a panic on any thread ends the process with exit code 2. Every
/// command but `vlie lsp` sets it; the language server recovers from the
/// panics of its request handlers and keeps the protocol's exit codes.
pub(crate) static EXIT_ON_PANIC: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Whether an unhandled panic should end the process.
pub fn exit_on_panic() -> bool {
    EXIT_ON_PANIC.load(std::sync::atomic::Ordering::Relaxed)
}

/// The process exit code once the worker thread has finished. A panic is an
/// internal failure, which exits 2 like every other failed run (REQ-3227);
/// the panic hook has already printed the panic message.
pub fn worker_exit_code(result: &std::thread::Result<i32>) -> i32 {
    worker_exit_code_with(result, &mut std::io::stderr())
}

pub fn worker_exit_code_with(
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
pub fn check_failure_exit(error: &vlied_check::CheckError, stderr: &mut dyn std::io::Write) -> i32 {
    if matches!(error, vlied_check::CheckError::Baseline(_)) {
        let _ = writeln!(stderr, "Error: {}", project_cli::format_error_chain(error));
    } else {
        let _ = writeln!(stderr, "Error: {error}");
    }
    2
}

pub fn run_watch_command(
    project_dir: &std::path::Path,
    options: &vlied_watch::WatchOptions<'_>,
    stdout: &mut dyn std::io::Write,
    stderr: &mut dyn std::io::Write,
) -> i32 {
    if let Err(e) = vlied_watch::run_check_watch(project_dir, options, stdout, stderr) {
        if matches!(e, vlied_watch::WatchError::Baseline(_)) {
            let _ = writeln!(stderr, "Error: {}", project_cli::format_error_chain(&e));
        } else {
            let _ = writeln!(stderr, "Error: {e}");
        }
        return 2;
    }
    0
}

/// The terminal the command's streams end up on: the client's for a daemon's
/// worker, which itself writes to pipes.
pub fn terminal_state(handoff: &Handoff) -> TerminalState {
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
