// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWriteExt as _, ReadBuf};
use tokio::sync::{mpsc, watch};
use vlie::daemon::{CHUNK, INPUT_WINDOW};
use vlie_ipc::{Message, StreamKind};
use vlie_sync_dispatch::path_map::{PathMap, SessionPaths};
use vlied_transport::path_stream::{Direction, LspStream};
use vlied_transport::streams::{ANSWERS, ClientStream, OUTBOX, OutputTranslation, feed, pump};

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
