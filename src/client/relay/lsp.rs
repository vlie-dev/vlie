// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Attach the editor bridge to the client's process streams and daemon.

use std::path::Path;

use tokio::sync::watch;
use tokio::time::Instant;
use crate::daemon::Call;
use crate::editor_bridge::{Bridge, BridgeEnd, Conversation, Signals};
use vlie_ipc::Channel;

use super::{
    End, Forwarding, INTERRUPT_PATIENCE, daemon_log_hint, end_of, interrupts,
    lost_output, read_input_notifying, until, write_output,
};
use crate::client::connect;

/// The bridge keeps its stdin reader and stdout writer through all daemon calls.
pub(in crate::client) async fn relay(
    channel: Channel,
    engine: &Path,
    call: &Call,
    forwarding: Forwarding,
) -> End {
    let mut interrupts = match interrupts::Interrupts::listen() {
        Ok(interrupts) => interrupts,
        Err(error) => return End::Unstarted(error.to_string()),
    };
    let (output, mut written) = write_output(forwarding);
    let mut bridge = Bridge::default();
    let signals = Signals::new();
    let (interrupt, requested) = watch::channel(false);
    let mut give_up = None;
    let end = {
        let mut context = Conversation {
            call,
            read_input: &read_input_notifying,
            output: &output,
            interrupt: requested,
            signals: &signals,
        };
        let reconnect = || async {
            let engine_path = engine.to_owned();
            let probe =
                tokio::task::spawn_blocking(move || crate::engine::check_build(&engine_path)).await;
            probe
                .map_err(|error| error.to_string())?
                .map_err(|error| error.to_string())?;
            connect::connect(engine).await.map_err(|error| error.0)
        };
        let mut running =
            std::pin::pin!(bridge.run(channel, &mut context, reconnect, daemon_log_hint));
        loop {
            tokio::select! {
                end = &mut running => break match end {
                    BridgeEnd::Outcome(outcome) => end_of(outcome, forwarding),
                    BridgeEnd::Interrupted => interrupts::end(),
                    BridgeEnd::Failed(reason) => End::Failed(reason),
                    BridgeEnd::Unstarted(reason) => End::Unstarted(reason),
                },
                () = signals.editor_gone() => return End::Exited(1),
                () = interrupts.next() => {
                    if give_up.is_some() { return interrupts::end(); }
                    interrupt.send_replace(true);
                    give_up = Some(Instant::now() + INTERRUPT_PATIENCE);
                }
                () = until(give_up), if give_up.is_some() => return interrupts::end(),
                result = &mut written => return match result {
                    Ok(Err((stream, error))) => lost_output(stream, &error, forwarding),
                    _ => End::Failed("vlie: the editor output stopped early".into()),
                },
            }
        }
    };
    drop(output);
    tokio::select! {
        result = written => match result {
            Ok(Err((stream, error))) => lost_output(stream, &error, forwarding),
            _ => end,
        },
        () = interrupts.next() => interrupts::end(),
        () = until(give_up), if give_up.is_some() => interrupts::end(),
        () = signals.editor_gone() => End::Exited(1),
    }
}

