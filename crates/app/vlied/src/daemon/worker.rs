// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A call in a process of its own: the engine beside the client, run as
//! `--oneshot` with everything the client's process would have given it.
//!
//! Calls that need their own process read the client’s environment, working
//! directory and signals there, including calls that invoke build tools.

use std::io;
use std::path::Path;
use std::process::ExitStatus;

use tokio::process::{Child, Command};
use vlie::daemon::{Call, Outcome};
use vlie::handoff::Handoff;
#[cfg(windows)]
use vlie::handoff::console::WorkerLink;
use vlie_ipc::StreamKind;

use super::call::{Body, Running};
use vlied_transport::pipes;

/// A running engine process.
pub(super) struct Worker {
    child: Child,
    #[cfg(windows)]
    link: WorkerLink,
}

impl Worker {
    pub(super) fn start(call: &Call, log: Option<&Path>) -> io::Result<Running> {
        #[cfg(windows)]
        let link = WorkerLink::new()?;
        #[cfg(windows)]
        let linked = link.handoff();
        #[cfg(unix)]
        let linked = Handoff::default();
        let handoff = worker_handoff(call, log, &linked);
        if !Path::new(&call.engine).is_absolute() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let mut command = Command::new(&call.engine);
        command
            .arg("--oneshot")
            .args(handoff.to_args())
            .args(&call.args)
            .current_dir(&call.directory)
            .env_clear()
            .envs(call.environment.iter().map(|(name, value)| (name, value)))
            .kill_on_drop(true);
        if call.no_release_check {
            command.env("VLIE_NO_RELEASE_CHECK", "1");
        }
        separate(&mut command);
        let (input, stdin) = pipes::input()?;
        let (stdout, writer) = pipes::output()?;
        let mut outputs = vec![(StreamKind::Stdout, stdout)];
        if call.one_stream {
            command.stderr(writer.try_clone()?);
        } else {
            let (stderr, writer) = pipes::output()?;
            command.stderr(writer);
            outputs.push((StreamKind::Stderr, stderr));
        }
        // The command holds the call's ends of the pipes and drops them here.
        let child = command.stdin(stdin).stdout(writer).spawn()?;
        Ok(Running {
            body: Body::Worker(Box::new(Worker {
                child,
                #[cfg(windows)]
                link,
            })),
            input,
            outputs,
        })
    }

    /// The ID of the process, for the log.
    pub(super) fn process(&self) -> Option<u32> {
        self.child.id()
    }

    pub(super) async fn wait(&mut self) -> Outcome {
        match self.child.wait().await {
            Ok(status) => outcome(status),
            Err(_) => Outcome::Exited(2),
        }
    }

    pub(super) fn interrupt(&mut self) {
        #[cfg(unix)]
        self.signal(rustix::process::Signal::INT);
        #[cfg(windows)]
        self.link.interrupt();
    }

    pub(super) fn terminate(&mut self) {
        #[cfg(unix)]
        self.signal(rustix::process::Signal::TERM);
        // What a terminal's end does to the processes in it.
        #[cfg(windows)]
        self.link.interrupt();
    }

    pub(super) fn kill(&mut self) {
        #[cfg(unix)]
        self.signal(rustix::process::Signal::KILL);
        // It fails only for a process that has ended.
        #[cfg(windows)]
        drop(self.child.start_kill());
    }

    /// Signals the worker and the build tools it runs, as a terminal signals
    /// everything in its foreground.
    #[cfg(unix)]
    fn signal(&self, signal: rustix::process::Signal) {
        // The ID is there until the process has been waited for, so it names
        // no other group.
        let group = self
            .child
            .id()
            .and_then(|id| i32::try_from(id).ok())
            .and_then(rustix::process::Pid::from_raw);
        if let Some(group) = group {
            // It fails only for a group that has ended.
            let _ = rustix::process::kill_process_group(group, signal);
        }
    }
}

/// Puts the worker and what it runs apart from the daemon and other workers: in
/// a process group of its own on Unix, which a signal reaches, and on a console
/// of its own on Windows, whose processes the worker interrupts itself.
fn separate(command: &mut Command) {
    #[cfg(unix)]
    command.process_group(0);
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

        // A process group of its own would leave Ctrl+C ignored in it.
        command.creation_flags(CREATE_NO_WINDOW);
    }
}

fn worker_handoff(call: &Call, log: Option<&Path>, linked: &Handoff) -> Handoff {
    Handoff {
        client_build_id: Some(crate::BUILD_ID.to_owned()),
        client_process: linked.client_process,
        interrupt_event: linked.interrupt_event,
        umask: call.umask,
        stdout_terminal: Some(call.stdout_terminal),
        stderr_terminal: Some(call.stderr_terminal),
        daemon_process: Some(std::process::id()),
        daemon_log: log.map(Path::to_path_buf),
        request_id: Some(call.request_id.clone()),
    }
}

fn outcome(status: ExitStatus) -> Outcome {
    #[cfg(unix)]
    if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&status) {
        return Outcome::Signaled(signal);
    }
    Outcome::Exited(status.code().unwrap_or(2))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worker_handoff_forwards_stdout_and_stderr_terminal_state() {
        for (stdout_terminal, stderr_terminal) in [(true, true), (true, false), (false, true)] {
            let call = Call {
                request_id: vlie::daemon::RequestId::generate(),
                client_pid: std::process::id(),
                engine: "/bin/vlied".into(),
                args: vec!["check".into()],
                path_map: Vec::new(),
                directory: ".".into(),
                environment: Vec::new(),
                umask: Some(0o022),
                stdout_terminal,
                stderr_terminal,
                one_stream: false,
                no_release_check: false,
            };
            let handoff = worker_handoff(&call, None, &Handoff::default());
            assert_eq!(handoff.stdout_terminal, Some(stdout_terminal));
            assert_eq!(handoff.stderr_terminal, Some(stderr_terminal));
        }
    }
}
