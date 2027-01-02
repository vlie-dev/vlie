// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The bytes of one call: its input from the client and its output to it.

use std::time::Duration;

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::sync::{mpsc, watch};
use vlie::daemon::{CHUNK, input_credit};
use vlie_ipc::{Message, StreamKind};

use crate::path_stream::{DisplayStream, LspStream, Translated};
use crate::pipes::{Input, Output};

/// Messages that wait for a slow client. A full queue stops the call's
/// output, as a full pipe would.
pub const OUTBOX: usize = 4;

/// How long a call that ended may leave its output silent before the client
/// hears of its end. A process it left behind, such as a build tool's daemon,
/// can hold the stream open for hours.
pub const SILENCE: Duration = Duration::from_secs(1);

/// Error responses that wait for the client's stream while it is written.
pub const ANSWERS: usize = 4;

/// Writes the client's input to the call, and tells the client of each chunk
/// that left the queue. The client can be behind with its output, so what it is
/// told waits here rather than hold up its input: a cancellation may be next.
///
/// # Errors
/// Returns an error if the input cannot cross the configured path policy.
pub async fn feed(
    input: Input,
    mut queue: mpsc::Receiver<Vec<u8>>,
    messages: mpsc::Sender<Message>,
    translator: Option<(LspStream, mpsc::Sender<Vec<u8>>)>,
) -> std::io::Result<()> {
    let mut call = CallInput {
        input: Some(input),
        translator,
    };
    let mut owed = 0;
    loop {
        tokio::select! {
            chunk = queue.recv() => {
                let Some(bytes) = chunk else { break };
                call.write(bytes).await?;
                // The client sends no more than its window, so this is bounded.
                owed += 1;
            }
            room = messages.reserve(), if owed > 0 => {
                let (Ok(room), Ok(credit)) = (room, input_credit(owed)) else {
                    return Ok(());
                };
                room.send(credit);
                owed = 0;
            }
        }
    }
    if let Some((translator, _)) = call.translator {
        translator.finish()?;
    }
    Ok(())
}

/// A call's standard input.
struct CallInput {
    /// `None` once the call has closed it. A call may do so early, and the
    /// client doesn't learn of it, as a writer into its pipe would only on the
    /// next write.
    input: Option<Input>,
    /// Translates the messages of a language server's client, and takes the
    /// answers to its invalid ones.
    translator: Option<(LspStream, mpsc::Sender<Vec<u8>>)>,
}

impl CallInput {
    async fn write(&mut self, bytes: Vec<u8>) -> std::io::Result<()> {
        if self.input.is_none() {
            return Ok(());
        }
        let Some((translator, answers)) = &mut self.translator else {
            self.write_all(&bytes).await;
            return Ok(());
        };
        let answers = answers.clone();
        for message in translator.push(&bytes)? {
            match message {
                Translated::Forward(frame) => self.write_all(&frame).await,
                // The stream of the answers ends with the call.
                Translated::Answer(frame) => drop(answers.send(frame).await),
            }
        }
        Ok(())
    }

    async fn write_all(&mut self, bytes: &[u8]) {
        if let Some(input) = &mut self.input
            && (input.write_all(bytes).await.is_err() || input.flush().await.is_err())
        {
            self.input = None;
            self.translator = None;
        }
    }
}

/// What makes a stream of the call one the client can read.
pub enum OutputTranslation {
    /// Framed language server messages.
    Lsp(LspStream),
    /// CLI display records.
    Display(DisplayStream),
}

impl OutputTranslation {
    fn push(&mut self, bytes: &[u8]) -> std::io::Result<Vec<Vec<u8>>> {
        match self {
            Self::Lsp(stream) => Ok(stream
                .push(bytes)?
                .into_iter()
                .map(|message| match message {
                    Translated::Forward(frame) | Translated::Answer(frame) => frame,
                })
                .collect()),
            Self::Display(stream) => stream.push(bytes),
        }
    }

    fn finish(self) -> std::io::Result<Vec<u8>> {
        match self {
            Self::Lsp(stream) => {
                stream.finish()?;
                Ok(Vec::new())
            }
            Self::Display(stream) => stream.finish(),
        }
    }
}

/// One of the client's output streams.
pub struct ClientStream {
    /// Queue for outgoing IPC messages.
    pub messages: mpsc::Sender<Message>,
    /// The client call identifier.
    pub id: u64,
    /// Which of its output streams this is.
    pub kind: StreamKind,
}

/// The client left.
struct Gone;

impl ClientStream {
    async fn send(&self, bytes: &[u8]) -> Result<(), Gone> {
        for chunk in bytes.chunks(CHUNK) {
            let message = Message::Stream {
                id: self.id,
                kind: self.kind,
                bytes: chunk.to_vec(),
            };
            self.messages.send(message).await.map_err(|_| Gone)?;
        }
        Ok(())
    }
}

/// Sends `output` to the client until it ends, or stays silent after the call
/// has `ended`, and what is `answered` for the call between its messages.
///
/// # Errors
/// Returns output read errors or path-policy translation errors.
pub async fn pump(
    mut output: Output,
    client: ClientStream,
    ended: watch::Receiver<bool>,
    mut translator: Option<OutputTranslation>,
    mut answered: Option<mpsc::Receiver<Vec<u8>>>,
) -> std::io::Result<()> {
    let mut buffer = vec![0; CHUNK];
    loop {
        let read = tokio::select! {
            read = output.read(&mut buffer) => read,
            answer = next_answer(&mut answered), if answered.is_some() => {
                match answer {
                    Some(answer) if client.send(&answer).await.is_err() => return Ok(()),
                    Some(_) => {}
                    None => answered = None,
                }
                continue;
            }
            () = silence(ended.clone()) => break,
        };
        // A read failure is a failed call; only EOF ends the stream normally.
        let read = read?;
        if read == 0 {
            break;
        }
        let frames = match &mut translator {
            Some(translator) => translator.push(&buffer[..read])?,
            None => vec![buffer[..read].to_vec()],
        };
        for frame in frames {
            if client.send(&frame).await.is_err() {
                return Ok(());
            }
        }
    }
    if let Some(translator) = translator {
        drop(client.send(&translator.finish()?).await);
    }
    Ok(())
}

async fn next_answer(answered: &mut Option<mpsc::Receiver<Vec<u8>>>) -> Option<Vec<u8>> {
    answered.as_mut()?.recv().await
}

async fn silence(mut ended: watch::Receiver<bool>) {
    // The sender outlives every pump.
    drop(ended.wait_for(|ended| *ended).await);
    tokio::time::sleep(SILENCE).await;
}
