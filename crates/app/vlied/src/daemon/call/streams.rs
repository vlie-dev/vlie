// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The bytes of one call: its input from the client and its output to it.

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::sync::{mpsc, watch};
use vlie::daemon::{CHUNK, input_credit};
use vlie_ipc::{Message, StreamKind};

use super::super::path_stream::{DisplayStream, LspStream, Translated};
use super::super::pipes::{Input, Output};
use super::SILENCE;

/// Error responses that wait for the client's stream while it is written.
pub(super) const ANSWERS: usize = 4;

/// Writes the client's input to the call, and tells the client of each chunk
/// that left the queue. The client can be behind with its output, so what it is
/// told waits here rather than hold up its input: a cancellation may be next.
pub(super) async fn feed(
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
        }
    }
}

/// What makes a stream of the call one the client can read.
pub(super) enum OutputTranslation {
    Lsp(LspStream),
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
pub(super) struct ClientStream {
    pub(super) messages: mpsc::Sender<Message>,
    pub(super) id: u64,
    pub(super) kind: StreamKind,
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
pub(super) async fn pump(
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

#[cfg(test)]
mod tests {
    use std::io;
    use std::pin::Pin;
    use std::sync::Arc;
    use std::task::{Context, Poll};

    use tokio::io::{AsyncRead, ReadBuf};
    use vlie::daemon::INPUT_WINDOW;
    use vlie_sync_dispatch::path_map::{PathMap, SessionPaths};

    use super::super::super::path_stream::Direction;
    use super::super::OUTBOX;
    use super::*;

    struct UnreadableOutput;

    impl AsyncRead for UnreadableOutput {
        fn poll_read(
            self: Pin<&mut Self>,
            _cx: &mut Context<'_>,
            _buffer: &mut ReadBuf<'_>,
        ) -> Poll<io::Result<()>> {
            Poll::Ready(Err(io::Error::other("output stream failed")))
        }
    }

    #[tokio::test]
    async fn unreadable_output_is_a_stream_failure() {
        let (messages, _receiver) = mpsc::channel(OUTBOX);
        let (_ended, ended) = watch::channel(false);
        let client = ClientStream {
            messages,
            id: 1,
            kind: StreamKind::Stdout,
        };
        let error = pump(Box::new(UnreadableOutput), client, ended, None, None)
            .await
            .unwrap_err();
        assert_eq!(error.to_string(), "output stream failed");
    }

    /// REQ-9812: a client that doesn't take its output can still send the input
    /// its window allows, and is told of all of it once it reads.
    #[tokio::test]
    async fn input_passes_a_client_that_is_behind_with_its_output() {
        let (messages, mut outbox) = mpsc::channel(1);
        messages.send(Message::Cancel { id: 1 }).await.unwrap();
        let (chunks, queue) = mpsc::channel(INPUT_WINDOW);
        let (input, mut call) = tokio::io::duplex(CHUNK);
        let feeding = tokio::spawn(feed(Box::new(input), queue, messages, None));
        for _ in 0..INPUT_WINDOW {
            chunks.send(b"x".to_vec()).await.unwrap();
        }
        let mut read = vec![0; INPUT_WINDOW];
        call.read_exact(&mut read).await.unwrap();
        let mut told = 0;
        while told < INPUT_WINDOW {
            match outbox.recv().await.unwrap() {
                Message::Progress { payload, .. } => {
                    told += vlie::daemon::from_payload::<usize>(&payload).unwrap();
                }
                message => assert!(matches!(message, Message::Cancel { .. })),
            }
        }
        assert_eq!(told, INPUT_WINDOW);
        drop(chunks);
        feeding.await.unwrap().unwrap();
    }

    /// REQ-9810: the answer to an invalid message goes to the client between
    /// two messages of the server, not inside one.
    #[tokio::test]
    async fn an_answer_goes_between_two_messages_of_the_server() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let map = PathMap::new(&[]).unwrap();
        let paths =
            Arc::new(SessionPaths::attach(map, root, std::path::Path::new("."), &[], &[]).unwrap());
        let (messages, mut outbox) = mpsc::channel(OUTBOX);
        let (_ended, ended) = watch::channel(false);
        let client = ClientStream {
            messages: messages.clone(),
            id: 1,
            kind: StreamKind::Stdout,
        };
        let (output, mut server) = tokio::io::duplex(CHUNK);
        let (answers, answered) = mpsc::channel(ANSWERS);
        let outgoing = OutputTranslation::Lsp(LspStream::new(paths.clone(), Direction::Outgoing));
        let pumping = pump(
            Box::new(output),
            client,
            ended,
            Some(outgoing),
            Some(answered),
        );
        let pumping = tokio::spawn(pumping);
        let (chunks, queue) = mpsc::channel(INPUT_WINDOW);
        let incoming = LspStream::new(paths, Direction::Incoming);
        let (input, _call) = tokio::io::duplex(CHUNK);
        tokio::spawn(feed(
            Box::new(input),
            queue,
            messages,
            Some((incoming, answers)),
        ));

        let message = b"Content-Length: 30\r\n\r\n{\"jsonrpc\":\"2.0\",\"method\":\"m\"}";
        server.write_all(&message[..40]).await.unwrap();
        chunks
            .send(b"Content-Length: 1\r\n\r\n!".to_vec())
            .await
            .unwrap();
        let mut next = async || loop {
            if let Message::Stream { bytes, .. } = outbox.recv().await.unwrap() {
                break String::from_utf8(bytes).unwrap();
            }
        };
        let answer = next().await;
        assert!(answer.contains("-32700"), "{answer}");
        server.write_all(&message[40..]).await.unwrap();
        assert_eq!(next().await.as_bytes(), message);
        drop(server);
        pumping.await.unwrap().unwrap();
    }
}
