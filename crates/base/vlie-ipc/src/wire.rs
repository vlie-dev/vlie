// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use bytes::Bytes;
use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{Sink, SinkExt as _, Stream, StreamExt as _};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_util::codec::{Framed, LengthDelimitedCodec};

use crate::{Error, Stream as Io, Token};

/// Bound per-frame buffering while allowing large messages and chunks of stdio.
const MAX_FRAME: usize = 8 * 1024 * 1024;

/// The maximum payload in either direction before admission.
pub const MAX_HELLO: usize = 4 * 1024;

/// An inclusive range of IPC protocol versions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionRange {
    /// The oldest version.
    pub min: u32,
    /// The newest version.
    pub max: u32,
}

impl VersionRange {
    fn contains(self, version: u32) -> bool {
        (self.min..=self.max).contains(&version)
    }

    /// The highest version both ranges hold.
    pub fn common(self, other: Self) -> Option<u32> {
        let highest = self.max.min(other.max);
        (highest >= self.min.max(other.min)).then_some(highest)
    }
}

impl std::fmt::Display for VersionRange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}..{}", self.min, self.max)
    }
}

/// The first frame of a connection. Its layout, and that of [`Handshake`], never changes, because
/// peers read them before they have agreed on a version.
#[derive(Serialize, Deserialize)]
pub struct Hello {
    build_id: String,
    versions: VersionRange,
    /// Empty where the transport authenticates the peer.
    token: String,
}

impl Hello {
    pub fn new(build_id: &str, versions: VersionRange, token: &str) -> Self {
        Self {
            build_id: build_id.to_owned(),
            versions,
            token: token.to_owned(),
        }
    }
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Handshake {
    /// Admitted, at this version.
    Accept(u32),
    Refuse(Refusal),
}

/// The reason a peer's handshake was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Refusal {
    /// The client supplied a different build ID.
    Build,
    /// No version is common; these are the ones the daemon speaks.
    Protocol(VersionRange),
}

/// What a listener asks of a [`Hello`].
pub struct Expected<'a> {
    pub build_id: Option<&'a str>,
    pub token: Option<&'a Token>,
    pub versions: VersionRange,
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

type Frames = Framed<Box<dyn Io>, LengthDelimitedCodec>;

/// An admitted channel.
pub struct Channel(Frames, u32);

impl Channel {
    pub async fn connect(stream: Box<dyn Io>, hello: &Hello) -> Result<Self, Error> {
        let mut frames = framed(stream);
        frames.codec_mut().set_max_frame_length(MAX_HELLO);
        if hello.build_id.len().saturating_add(hello.token.len()) > MAX_HELLO {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "the IPC Hello exceeds 4 KiB",
            )
            .into());
        }
        send(&mut frames, hello).await?;
        match receive(&mut frames).await? {
            Some(Handshake::Accept(version)) if hello.versions.contains(version) => {
                frames.codec_mut().set_max_frame_length(MAX_FRAME);
                Ok(Self(frames, version))
            }
            Some(Handshake::Accept(accepted)) => Err(Error::Unoffered {
                accepted,
                offered: hello.versions,
            }),
            Some(Handshake::Refuse(Refusal::Protocol(daemon))) => Err(Error::Incompatible {
                client: hello.versions,
                daemon,
            }),
            Some(Handshake::Refuse(reason)) => Err(Error::Refused(reason)),
            None => Err(Error::Closed),
        }
    }

    pub async fn accept(
        stream: Box<dyn Io>,
        expected: &Expected<'_>,
    ) -> Result<Self, Error> {
        let mut frames = framed(stream);
        frames.codec_mut().set_max_frame_length(MAX_HELLO);
        let hello: Hello = receive(&mut frames).await?.ok_or(Error::Closed)?;
        // A peer without the token learns nothing, not even that a daemon listens.
        if expected
            .token
            .is_some_and(|token| !token.matches(&hello.token))
        {
            return Err(Error::Unauthenticated);
        }
        if expected.build_id.is_some_and(|id| id != hello.build_id) {
            send(&mut frames, &Handshake::Refuse(Refusal::Build)).await?;
            return Err(Error::Refused(Refusal::Build));
        }
        let Some(version) = expected.versions.common(hello.versions) else {
            let refusal = Refusal::Protocol(expected.versions);
            send(&mut frames, &Handshake::Refuse(refusal)).await?;
            return Err(Error::Incompatible {
                client: hello.versions,
                daemon: expected.versions,
            });
        };
        send(&mut frames, &Handshake::Accept(version)).await?;
        frames.codec_mut().set_max_frame_length(MAX_FRAME);
        Ok(Self(frames, version))
    }

    /// The protocol version both sides agreed on.
    #[must_use]
    pub fn version(&self) -> u32 {
        self.1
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

pub fn framed<T: AsyncRead + AsyncWrite>(stream: T) -> Framed<T, LengthDelimitedCodec> {
    LengthDelimitedCodec::builder()
        .max_frame_length(MAX_FRAME)
        .new_framed(stream)
}

pub async fn send<T: Serialize, S: Sink<Bytes, Error = std::io::Error> + Unpin>(
    sink: &mut S,
    message: &T,
) -> Result<(), Error> {
    sink.send(Bytes::from(postcard::to_allocvec(message)?))
        .await?;
    Ok(())
}

pub async fn receive<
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
