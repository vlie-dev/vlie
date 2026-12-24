// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use bytes::Bytes;
use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{Sink, SinkExt as _, Stream, StreamExt as _};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_util::codec::{Framed, LengthDelimitedCodec};

use crate::{Error, IPC_PROTOCOL_VERSION, sys};

/// Bound per-frame buffering while allowing large messages and chunks of stdio.
const MAX_FRAME: usize = 8 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
pub(crate) struct Hello<'a> {
    pub(crate) build_id: &'a str,
    pub(crate) ipc_protocol_version: u32,
}

#[derive(Serialize, Deserialize)]
struct OwnedHello {
    build_id: String,
    ipc_protocol_version: u32,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Handshake {
    Accept,
    Refuse(Refusal),
}

/// The reason a peer's handshake was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Refusal {
    /// The client supplied a different build ID.
    Build,
    /// The client supplied a different IPC protocol version.
    Protocol,
}

/// The direction or destination of a bridged byte stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StreamKind {
    /// Input to the remote request.
    Stdin,
    /// Standard output from the remote request.
    Stdout,
    /// Standard error from the remote request.
    Stderr,
}

/// A message after the local handshake. IDs correlate messages with a request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Message {
    /// Start a call with a service method and method-specific payload.
    Request {
        /// Caller-assigned correlation ID.
        id: u64,
        /// Service method name.
        method: String,
        /// Method-specific input.
        payload: Vec<u8>,
    },
    /// Complete a call.
    Response {
        /// ID of the request.
        id: u64,
        /// Method-specific result.
        payload: Vec<u8>,
    },
    /// Ask the peer to cancel a call in progress.
    Cancel {
        /// ID of the request to cancel.
        id: u64,
    },
    /// Report interim progress for a call.
    Progress {
        /// ID of the request.
        id: u64,
        /// Method-specific progress data.
        payload: Vec<u8>,
    },
    /// Deliver a chunk of opaque stream bytes.
    Stream {
        /// ID of the request.
        id: u64,
        /// Stream carrying the chunk.
        kind: StreamKind,
        /// The unchanged bytes.
        bytes: Vec<u8>,
    },
    /// End one stream without ending the request or the connection.
    StreamEnd {
        /// ID of the request.
        id: u64,
        /// Stream to end.
        kind: StreamKind,
    },
}

type Frames = Framed<sys::Stream, LengthDelimitedCodec>;

/// An authenticated, build-matched local channel.
pub struct Channel(Frames);

impl Channel {
    pub(crate) async fn connect(stream: sys::Stream, hello: &Hello<'_>) -> Result<Self, Error> {
        let mut frames = framed(stream);
        send(&mut frames, hello).await?;
        match receive(&mut frames).await? {
            Some(Handshake::Accept) => Ok(Self(frames)),
            Some(Handshake::Refuse(reason)) => Err(Error::Refused(reason)),
            None => Err(Error::InvalidFrame),
        }
    }

    pub(crate) async fn accept(stream: sys::Stream, build_id: &str) -> Result<Self, Error> {
        let mut frames = framed(stream);
        let hello: OwnedHello = receive(&mut frames).await?.ok_or(Error::InvalidFrame)?;
        if hello.build_id != build_id {
            return refuse(&mut frames, Refusal::Build).await;
        }
        if hello.ipc_protocol_version != IPC_PROTOCOL_VERSION {
            return refuse(&mut frames, Refusal::Protocol).await;
        }
        send(&mut frames, &Handshake::Accept).await?;
        Ok(Self(frames))
    }

    /// Write a message. If interrupted, the frame may already have been queued or sent.
    ///
    /// # Errors
    ///
    /// Returns an error if serialization or writing fails, or the encoded payload exceeds 8 MiB.
    pub async fn send(&mut self, message: &Message) -> Result<(), Error> {
        send(&mut self.0, message).await
    }

    /// Read the next message, or return `None` at a frame boundary on disconnect.
    ///
    /// # Errors
    ///
    /// Returns an error if reading fails or the frame is truncated, oversized, or invalid.
    pub async fn receive(&mut self) -> Result<Option<Message>, Error> {
        receive(&mut self.0).await
    }

    /// Separate writing and reading so both directions can run concurrently.
    pub fn split(self) -> (Sender, Receiver) {
        let (sink, stream) = self.0.split();
        (Sender(sink), Receiver(stream))
    }
}

/// The sending half of a channel.
pub struct Sender(SplitSink<Frames, Bytes>);

impl Sender {
    /// Write a message. If interrupted, the frame may already have been queued or sent.
    ///
    /// # Errors
    ///
    /// Returns an error if serialization or writing fails, or the encoded payload exceeds 8 MiB.
    pub async fn send(&mut self, message: &Message) -> Result<(), Error> {
        send(&mut self.0, message).await
    }
}

/// The receiving half of a channel.
pub struct Receiver(SplitStream<Frames>);

impl Receiver {
    /// Read the next message, or return `None` at a frame boundary on disconnect.
    ///
    /// # Errors
    ///
    /// Returns an error if reading fails or the frame is truncated, oversized, or invalid.
    pub async fn receive(&mut self) -> Result<Option<Message>, Error> {
        receive(&mut self.0).await
    }
}

async fn refuse(frames: &mut Frames, reason: Refusal) -> Result<Channel, Error> {
    send(frames, &Handshake::Refuse(reason)).await?;
    Err(Error::Refused(reason))
}

pub(crate) fn framed<T: AsyncRead + AsyncWrite>(stream: T) -> Framed<T, LengthDelimitedCodec> {
    LengthDelimitedCodec::builder()
        .max_frame_length(MAX_FRAME)
        .new_framed(stream)
}

pub(crate) async fn send<T: Serialize, S: Sink<Bytes, Error = std::io::Error> + Unpin>(
    sink: &mut S,
    message: &T,
) -> Result<(), Error> {
    sink.send(Bytes::from(postcard::to_allocvec(message)?))
        .await?;
    Ok(())
}

pub(crate) async fn receive<
    T: DeserializeOwned,
    S: Stream<Item = std::io::Result<bytes::BytesMut>> + Unpin,
>(
    stream: &mut S,
) -> Result<Option<T>, Error> {
    let Some(frame) = stream.next().await.transpose()? else {
        return Ok(None);
    };
    let (message, remainder) = postcard::take_from_bytes(&frame)?;
    if !remainder.is_empty() {
        return Err(Error::InvalidFrame);
    }
    Ok(Some(message))
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt, AsyncWriteExt, duplex};

    use super::*;

    #[tokio::test]
    async fn cancellation_has_a_big_endian_length_prefix() {
        let (local, mut peer) = duplex(16);
        let mut frames = framed(local);
        send(&mut frames, &Message::Cancel { id: 8 }).await.unwrap();
        let mut bytes = [0; 6];
        peer.read_exact(&mut bytes).await.unwrap();
        assert_eq!(bytes, [0, 0, 0, 2, 2, 8]);
    }

    #[tokio::test]
    async fn rejects_oversized_truncated_and_trailing_frames() {
        let cases: &[(&str, &[u8])] = &[
            ("oversized", &[0, 128, 0, 1]),
            ("truncated", &[0, 0, 0, 2, 2]),
            ("trailing", &[0, 0, 0, 3, 2, 8, 0]),
        ];
        for (case, input) in cases {
            let (local, mut peer) = duplex(16);
            peer.write_all(input).await.unwrap();
            drop(peer);
            let result = receive::<Message, _>(&mut framed(local)).await;
            match *case {
                "trailing" => assert!(matches!(result, Err(Error::InvalidFrame)), "{case}"),
                _ => assert!(matches!(result, Err(Error::Io(_))), "{case}"),
            }
        }
    }
}
