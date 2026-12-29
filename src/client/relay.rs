// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! One call over a connection: this process's standard streams and interrupts
//! on one side, the daemon's on the other.
//!
//! Standard input and output each have a thread, because either can block for
//! as long as the process at its other end likes. The loop between them never
//! blocks, so an interrupt always gets through.

use std::io::{self, Read as _};
use std::time::Duration;

use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::Instant;
use vlie::daemon::{self, CALL_ID, CHUNK, Call, INPUT_WINDOW, Outcome};
use vlie_ipc::{Channel, Message, Receiver, Sender, StreamKind};

use super::Forwarding;

mod lsp;
mod mirror;
pub(super) use lsp::relay as relay_lsp;

/// How many chunks wait for a slow standard output. A full queue stops the
/// client reading from the daemon, which stops the call, as a full pipe would.
const OUTPUT_QUEUE: usize = 16;

/// How long an interrupted call may take to end before the client ends without
/// it. An interrupt ends a command at once, so only a stuck one gets here.
const INTERRUPT_PATIENCE: Duration = Duration::from_secs(5);

/// Says that the call gets no more input.
const INPUT_END: Message = Message::StreamEnd {
    id: CALL_ID,
    kind: StreamKind::Stdin,
};

/// How the client's part in a call ended.
pub(super) enum End {
    /// The call, or an interrupt, ended with this exit code.
    Exited(i32),
    /// This signal ended the call, or ends the client in its place.
    #[cfg(unix)]
    Signaled(i32),
    /// The call was lost, or its output was, with this report.
    Failed(String),
    /// The daemon didn't start the call, for this reason.
    Unstarted(String),
}

/// A piece of output and the stream it belongs to.
type Chunk = (StreamKind, Vec<u8>);

/// What became of all the output.
type Written = Result<(), (StreamKind, io::Error)>;

/// Sends `call` and carries its streams until it ends. `lost` says where to
/// look should the daemon be lost.
pub(super) async fn relay(
    channel: Channel,
    call: &Call,
    forwarding: Forwarding,
    lost: &str,
) -> End {
    match exchange(channel, call, forwarding).await {
        Ok(end) => end,
        Err(e) => End::Failed(format!(
            "vlie: the daemon stopped before the command finished: {e}{lost}"
        )),
    }
}

/// Where to look when the local daemon is lost.
pub(super) fn daemon_log_hint() -> String {
    daemon::endpoint()
        .map(|endpoint| format!("; its log is {}", daemon::log_path(&endpoint).display()))
        .unwrap_or_default()
}

async fn exchange(
    channel: Channel,
    call: &Call,
    forwarding: Forwarding,
) -> Result<End, vlie_ipc::Error> {
    let interrupts = match interrupts::Interrupts::listen() {
        Ok(interrupts) => interrupts,
        Err(e) => return Ok(End::Unstarted(e.to_string())),
    };
    let (mut to_daemon, from_daemon) = channel.split();
    if let Err(error) = to_daemon
        .send(&Message::Request {
            id: CALL_ID,
            method: forwarding.method.name().to_owned(),
            payload: daemon::to_payload(call)?,
        })
        .await
    {
        if error.is_unserved() {
            return Ok(End::Unstarted(error.to_string()));
        }
        return Err(error);
    }
    converse(to_daemon, from_daemon, forwarding, interrupts).await
}

/// Carries a requested call's streams, interrupts and outcome.
async fn converse(
    mut to_daemon: Sender,
    mut from_daemon: Receiver,
    forwarding: Forwarding,
    mut interrupts: interrupts::Interrupts,
) -> Result<End, vlie_ipc::Error> {
    if !forwarding.reads_input {
        // A short command may be done by now, and the daemon's side closed. Its
        // answer is still there to be received, as is the end of a lost daemon.
        drop(to_daemon.send(&INPUT_END).await);
    }
    // Input is read only once the call runs. A call that never starts leaves
    // it whole for the run without the daemon that takes its place.
    let mut started = false;
    let mut input = None;
    let mut window = 0;
    let (output, mut written) = write_output(forwarding);
    let mut output = Some(output);
    let mut waiting: Option<Chunk> = None;
    let mut outcome = None;
    // Set by the first interrupt.
    let mut interrupted = false;
    let mut give_up: Option<Instant> = None;

    loop {
        tokio::select! {
            message = from_daemon.receive(), if waiting.is_none() && outcome.is_none() => {
                let message = match message {
                    Ok(Some(message)) => message,
                    Ok(None) if !started => return Ok(unstarted("the daemon closed before starting the call".into(), false, interrupted)),
                    Err(error) if !started && error.is_unserved() => return Ok(unstarted(error.to_string(), false, interrupted)),
                    other => other?.ok_or(vlie_ipc::Error::Closed)?,
                };
                match message {
                    Message::Stream { kind, bytes, .. } => waiting = Some((kind, bytes)),
                    Message::StreamEnd { .. } => {}
                    // The call runs, or took an input chunk.
                    Message::Progress { payload, .. } => {
                        window += daemon::from_payload::<usize>(&payload)?;
                        if !started && forwarding.reads_input {
                            input = Some(read_input());
                        }
                        started = true;
                    }
                    Message::Response { payload, .. } => {
                        let ended = daemon::from_payload(&payload)?;
                        if let Outcome::Unstarted(reason) = ended {
                            return Ok(unstarted(reason, started, interrupted));
                        }
                        outcome = Some(ended);
                        // The writer ends once it has written what it holds.
                        output = None;
                    }
                    Message::Request { .. } | Message::Cancel { .. } => {
                        return Err(vlie_ipc::Error::InvalidFrame);
                    }
                }
            }
            slot = slot(output.clone()), if waiting.is_some() => {
                // The writer went away only after a failed write, which
                // `written` reports.
                if let (Some(slot), Some(chunk)) = (slot, waiting.take()) {
                    slot.send(chunk);
                }
            }
            chunk = next(&mut input), if window > 0 && input.is_some() && outcome.is_none() => {
                let message = match chunk {
                    Some(bytes) => {
                        window -= 1;
                        Message::Stream { id: CALL_ID, kind: StreamKind::Stdin, bytes }
                    }
                    None => {
                        input = None;
                        INPUT_END
                    }
                };
                // A daemon that no longer listens says so, or is gone, on the
                // receiving side.
                drop(to_daemon.send(&message).await);
            }
            () = interrupts.next() => {
                if interrupted {
                    return Ok(interrupts::end());
                }
                interrupted = true;
                if !forwarding.ends_on_interrupt {
                    give_up = Some(Instant::now() + INTERRUPT_PATIENCE);
                }
                drop(to_daemon.send(&Message::Cancel { id: CALL_ID }).await);
            }
            () = until(give_up), if give_up.is_some() => return Ok(interrupts::end()),
            result = &mut written => {
                return Ok(match (result, outcome) {
                    (Ok(Err((stream, e))), _) => lost_output(stream, &e, forwarding),
                    (_, Some(outcome)) => end_of(outcome, forwarding),
                    // Unreachable in normal execution: the output writer thread
                    // sends `Ok(())` or `Err(...)` before exiting and only
                    // drops `done` without sending if the thread itself panics.
                    (_, None) => End::Failed("vlie: the output stopped early".to_owned()),
                });
            }
        }
    }
}

/// The end of a call that the daemon says never started. One that had started,
/// or that the user has interrupted since, isn't run another way.
fn unstarted(reason: String, started: bool, interrupted: bool) -> End {
    if started {
        End::Failed(format!("vlie: the daemon lost the command: {reason}"))
    } else if interrupted {
        interrupts::end()
    } else {
        End::Unstarted(reason)
    }
}

/// What `outcome` means for this process.
fn end_of(outcome: Outcome, forwarding: Forwarding) -> End {
    match outcome {
        // A watch interrupted before it could catch the interrupt ended as
        // asked all the same (REQ-8265).
        Outcome::Exited(code)
            if forwarding.ends_on_interrupt && interrupts::is_interrupted_exit(code) =>
        {
            End::Exited(0)
        }
        Outcome::Exited(code) => End::Exited(code),
        #[cfg(unix)]
        Outcome::Signaled(signal) => End::Signaled(signal),
        // Only a Unix daemon reports a signal.
        #[cfg(not(unix))]
        Outcome::Signaled(_) => End::Exited(forwarding.failed()),
        Outcome::Unstarted(reason) => End::Failed(reason),
        // The session with a local daemon reconnects before this. One with a
        // daemon at an address doesn't, because nothing here may start one.
        Outcome::ReconnectLsp => {
            End::Failed("vlie: the daemon stopped the language server session".into())
        }
        Outcome::Refused(reason) => {
            End::Failed(format!("vlie: the daemon refused the command: {reason}"))
        }
    }
}

/// What a run without a daemon does when its output has nowhere to go: a
/// closed pipe normally ends it by `SIGPIPE`. MCP reports it as an error.
fn lost_output(stream: StreamKind, error: &io::Error, forwarding: Forwarding) -> End {
    #[cfg(unix)]
    if ends_by_signal(error, forwarding) {
        return End::Signaled(signal_hook::consts::SIGPIPE);
    }
    End::Failed(if forwarding.ends_on_interrupt {
        format!("Error: failed to write the check's output: {error}")
    } else {
        let stream = match stream {
            StreamKind::Stderr => "stderr",
            StreamKind::Stdout | StreamKind::Stdin => "stdout",
        };
        format!("Error: could not write to {stream}: {error}")
    })
}

/// Whether the forwarded command would end by `SIGPIPE` on this write.
fn ends_by_signal(error: &io::Error, forwarding: Forwarding) -> bool {
    cfg!(unix) && !forwarding.reports_broken_pipe && error.kind() == io::ErrorKind::BrokenPipe
}

/// Room for one chunk in the output queue, or `None` once the writer is gone.
async fn slot(output: Option<mpsc::Sender<Chunk>>) -> Option<mpsc::OwnedPermit<Chunk>> {
    output?.reserve_owned().await.ok()
}

async fn next(input: &mut Option<mpsc::Receiver<Vec<u8>>>) -> Option<Vec<u8>> {
    input.as_mut()?.recv().await
}

async fn until(deadline: Option<Instant>) {
    if let Some(deadline) = deadline {
        tokio::time::sleep_until(deadline).await;
    }
}

/// Reads standard input on a thread of its own, up to the window's chunks
/// ahead. The thread may outlive the call, blocked in a read, and ends with
/// the process.
fn read_input() -> mpsc::Receiver<Vec<u8>> {
    read_input_notifying(None)
}

fn read_input_notifying(closed: Option<watch::Sender<Option<Instant>>>) -> mpsc::Receiver<Vec<u8>> {
    let (chunks, input) = mpsc::channel(INPUT_WINDOW);
    std::thread::spawn(move || {
        let mut stdin = io::stdin().lock();
        let mut buffer = vec![0; CHUNK];
        loop {
            match stdin.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => {
                    if chunks.blocking_send(buffer[..read].to_vec()).is_err() {
                        break;
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        if let Some(closed) = closed {
            closed.send_replace(Some(Instant::now()));
        }
    });
    input
}

/// Writes the call's output on a thread of its own, both streams in the order
/// they arrive. The receiver learns that everything is written, or of the
/// first write whose failure ends the client, and its stream.
fn write_output(forwarding: Forwarding) -> (mpsc::Sender<Chunk>, oneshot::Receiver<Written>) {
    let (sender, mut chunks) = mpsc::channel::<Chunk>(OUTPUT_QUEUE);
    let (done, written) = oneshot::channel();
    std::thread::spawn(move || {
        while let Some((kind, bytes)) = chunks.blocking_recv() {
            let result = match kind {
                StreamKind::Stderr => write(&mut io::stderr().lock(), &bytes),
                StreamKind::Stdout | StreamKind::Stdin => write(&mut io::stdout().lock(), &bytes),
            };
            if let Err(e) = result {
                // A status line that can't be written is dropped, except by a
                // watch (REQ-3227).
                if kind == StreamKind::Stderr
                    && !forwarding.ends_on_interrupt
                    && !ends_by_signal(&e, forwarding)
                {
                    continue;
                }
                let _ = done.send(Err((kind, e)));
                return;
            }
        }
        let _ = done.send(Ok(()));
    });
    (sender, written)
}

fn write(stream: &mut dyn io::Write, bytes: &[u8]) -> io::Result<()> {
    stream.write_all(bytes)?;
    stream.flush()
}

#[cfg(unix)]
mod interrupts {
    use tokio::signal::unix::{Signal, SignalKind, signal};

    use super::End;

    /// `SIGINT`, caught from here on for the rest of the process.
    pub(super) struct Interrupts(Signal);

    impl Interrupts {
        pub(super) fn listen() -> std::io::Result<Self> {
            signal(SignalKind::interrupt()).map(Self)
        }

        pub(super) async fn next(&mut self) {
            if self.0.recv().await.is_none() {
                std::future::pending::<()>().await;
            }
        }
    }

    /// Whether `code` is the exit code of an interrupted process, which has
    /// none here: its signal tells.
    pub(super) fn is_interrupted_exit(_code: i32) -> bool {
        false
    }

    /// The end of a client that waits no longer for an interrupted call.
    pub(super) fn end() -> End {
        End::Signaled(signal_hook::consts::SIGINT)
    }
}

#[cfg(windows)]
mod interrupts {
    use tokio::signal::windows::{CtrlBreak, CtrlC, ctrl_break, ctrl_c};
    use vlie::handoff::console::INTERRUPTED_EXIT;

    use super::End;

    /// The console's Ctrl+C and Ctrl+Break, caught from here on for the rest
    /// of the process.
    pub(super) struct Interrupts(CtrlC, CtrlBreak);

    impl Interrupts {
        pub(super) fn listen() -> std::io::Result<Self> {
            Ok(Self(ctrl_c()?, ctrl_break()?))
        }

        pub(super) async fn next(&mut self) {
            let pressed = tokio::select! {
                pressed = self.0.recv() => pressed,
                pressed = self.1.recv() => pressed,
            };
            if pressed.is_none() {
                std::future::pending::<()>().await;
            }
        }
    }

    /// Whether `code` is the exit code of an interrupted process.
    pub(super) fn is_interrupted_exit(code: i32) -> bool {
        code == INTERRUPTED_EXIT
    }

    /// The end of a client that waits no longer for an interrupted call.
    pub(super) fn end() -> End {
        End::Exited(INTERRUPTED_EXIT)
    }
}

#[cfg(test)]
mod tests {
    use vlie::daemon::Method;

    use super::*;

    /// REQ-0722: a command can be done, and the daemon's side of the connection
    /// closed, before the client has said that it sends no input. Its answer
    /// counts all the same.
    #[tokio::test]
    async fn an_answer_counts_when_the_connection_closed_behind_it() {
        let directory = tempfile::tempdir().unwrap();
        // Under a lax umask the directory would be open to others.
        #[cfg(unix)]
        std::fs::set_permissions(
            directory.path(),
            std::os::unix::fs::PermissionsExt::from_mode(0o700),
        )
        .unwrap();
        let endpoint = vlie_ipc::Endpoint::in_directory("relay", directory.path()).unwrap();
        endpoint.create_run_dir().unwrap();
        let listener = endpoint.bind().unwrap();
        let serve = async {
            let incoming = listener.accept().await.unwrap();
            let (mut to_client, _from_client) = incoming.handshake().await.unwrap().split();
            let response = Message::Response {
                id: CALL_ID,
                payload: daemon::to_payload(&Outcome::Exited(7)).unwrap(),
            };
            to_client.send(&response).await.unwrap();
        };
        let (channel, ()) = tokio::join!(endpoint.connect(), serve);
        let (to_daemon, from_daemon) = channel.unwrap().split();

        let forwarding = Forwarding {
            method: Method::Command,
            reads_input: false,
            ends_on_interrupt: false,
            reports_broken_pipe: false,
        };
        let interrupts = interrupts::Interrupts::listen().unwrap();
        let end = converse(to_daemon, from_daemon, forwarding, interrupts).await;
        assert!(matches!(end, Ok(End::Exited(7))), "{:?}", end.err());
    }

    #[tokio::test]
    async fn a_closed_connection_is_unstarted_only_before_progress() {
        for started in [false, true] {
            let directory = tempfile::tempdir().unwrap();
            #[cfg(unix)]
            std::fs::set_permissions(
                directory.path(),
                std::os::unix::fs::PermissionsExt::from_mode(0o700),
            )
            .unwrap();
            let endpoint =
                vlie_ipc::Endpoint::in_directory("relay-close", directory.path()).unwrap();
            endpoint.create_run_dir().unwrap();
            let listener = endpoint.bind().unwrap();
            let serve = async {
                let (mut to_client, _from_client) = listener
                    .accept()
                    .await
                    .unwrap()
                    .handshake()
                    .await
                    .unwrap()
                    .split();
                if started {
                    to_client
                        .send(&daemon::input_credit(INPUT_WINDOW).unwrap())
                        .await
                        .unwrap();
                }
            };
            let (channel, ()) = tokio::join!(endpoint.connect(), serve);
            let (to_daemon, from_daemon) = channel.unwrap().split();
            let forwarding = Forwarding {
                method: Method::Command,
                reads_input: false,
                ends_on_interrupt: false,
                reports_broken_pipe: false,
            };
            let interrupts = interrupts::Interrupts::listen().unwrap();
            let end = converse(to_daemon, from_daemon, forwarding, interrupts).await;
            if started {
                assert!(end.is_err());
            } else {
                assert!(matches!(end, Ok(End::Unstarted(_))));
            }
        }
    }

    #[test]
    fn unstarted_outcome_and_lost_output_classify_every_branch() {
        let started_lost = unstarted("worker crashed".into(), true, false);
        assert!(
            matches!(started_lost, End::Failed(ref msg) if msg.contains("the daemon lost the command: worker crashed"))
        );

        let interrupted_before_start = unstarted("ignored".into(), false, true);
        #[cfg(unix)]
        assert!(matches!(
            interrupted_before_start,
            End::Signaled(sig) if sig == signal_hook::consts::SIGINT
        ));
        #[cfg(windows)]
        assert!(matches!(
            interrupted_before_start,
            End::Exited(code) if code == vlie::handoff::console::INTERRUPTED_EXIT
        ));

        let plain_unstarted = unstarted("busy".into(), false, false);
        assert!(matches!(plain_unstarted, End::Unstarted(ref r) if r == "busy"));

        let cmd = Forwarding {
            method: Method::Command,
            reads_input: false,
            ends_on_interrupt: false,
            reports_broken_pipe: false,
        };
        assert!(matches!(
            end_of(Outcome::ReconnectLsp, cmd),
            End::Failed(ref m) if m.contains("stopped the language server session")
        ));
        assert!(matches!(
            end_of(Outcome::Refused("outside root".into()), cmd),
            End::Failed(ref m) if m.contains("refused the command: outside root")
        ));
        assert!(matches!(
            end_of(Outcome::Unstarted("early".into()), cmd),
            End::Failed(ref m) if m == "early"
        ));

        let broken = io::Error::new(io::ErrorKind::BrokenPipe, "pipe closed");
        #[cfg(unix)]
        assert!(matches!(
            lost_output(StreamKind::Stdout, &broken, cmd),
            End::Signaled(sig) if sig == signal_hook::consts::SIGPIPE
        ));
        let mcp = Forwarding {
            reports_broken_pipe: true,
            ..cmd
        };
        assert!(matches!(
            lost_output(StreamKind::Stdout, &broken, mcp),
            End::Failed(ref m) if m.contains("could not write to stdout")
        ));
        let watch = Forwarding {
            ends_on_interrupt: true,
            reports_broken_pipe: true,
            ..cmd
        };
        assert!(matches!(
            lost_output(StreamKind::Stderr, &broken, watch),
            End::Failed(ref m) if m.contains("failed to write the check's output")
        ));
    }
}
