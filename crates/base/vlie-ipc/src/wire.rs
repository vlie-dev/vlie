// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io::{self, ErrorKind};

use bytes::{Bytes, BytesMut};
use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{Sink, SinkExt as _, Stream, StreamExt as _};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tokio_util::codec::{Decoder, Encoder, Framed, LengthDelimitedCodec};

use crate::{Error, Stream as Io, Token};

/// Bound per-frame buffering while allowing large messages and chunks of stdio.
const MAX_FRAME: usize = 8 * 1024 * 1024;

/// The maximum payload in either direction before admission.
pub(crate) const MAX_HELLO: usize = 4 * 1024;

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

/// The first frame of a connection. Its layout, and that of the answer, never changes, because
/// peers read them before they have agreed on a version.
#[derive(Serialize, Deserialize)]
pub struct Hello {
    build_id: String,
    versions: VersionRange,
    /// Empty where the transport authenticates the peer.
    token: String,
}

impl Hello {
    /// What a client of the build `build_id` that speaks `versions` says. `token` is empty where
    /// the transport authenticates the peer.
    pub fn new(build_id: &str, versions: VersionRange, token: &str) -> Self {
        Self {
            build_id: build_id.to_owned(),
            versions,
            token: token.to_owned(),
        }
    }
}

/// The answer to a [`Hello`].
#[derive(Serialize, Deserialize)]
enum Handshake {
    /// Admitted, at this version.
    Accept(u32),
    /// Not admitted, for this reason.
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
    /// The build the client must be of, or `None` to admit any.
    pub build_id: Option<&'a str>,
    /// The token the client must send, or `None` where the transport authenticates it.
    pub token: Option<&'a Token>,
    /// The versions the listener speaks.
    pub versions: VersionRange,
}

/// Hands over `stream` when `peer`, the user the operating system names at its other end, is the
/// `expected` one. A stream that is refused is closed with nothing read from it or written to it.
///
/// # Errors
///
/// Returns an error of the kind `PermissionDenied` for another user, and the error of the query
/// when the system can't name the peer.
pub fn admit<S, U: PartialEq>(stream: S, peer: io::Result<U>, expected: &U) -> io::Result<S> {
    if peer? == *expected {
        return Ok(stream);
    }
    Err(io::Error::new(
        ErrorKind::PermissionDenied,
        "the IPC peer is another user",
    ))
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

/// Payloads behind their length, which tells a stream that ends between two frames from one that
/// ends inside a frame.
struct Lengths {
    codec: LengthDelimitedCodec,
    /// Whether the length of a frame has been taken and its payload hasn't.
    inside: bool,
}

impl Decoder for Lengths {
    type Item = BytesMut;
    type Error = io::Error;

    fn decode(&mut self, bytes: &mut BytesMut) -> io::Result<Option<BytesMut>> {
        let before = bytes.len();
        let payload = self.codec.decode(bytes)?;
        // Without a payload, the codec takes nothing but a length.
        self.inside = payload.is_none() && (self.inside || bytes.len() < before);
        Ok(payload)
    }

    fn decode_eof(&mut self, bytes: &mut BytesMut) -> io::Result<Option<BytesMut>> {
        // The codec alone forgets a length it has taken, and the frame would be lost silently.
        match self.decode(bytes)? {
            None if self.inside || !bytes.is_empty() => Err(io::Error::new(
                ErrorKind::UnexpectedEof,
                "the IPC stream ended inside a frame",
            )),
            payload => Ok(payload),
        }
    }
}

impl Encoder<Bytes> for Lengths {
    type Error = io::Error;

    fn encode(&mut self, payload: Bytes, bytes: &mut BytesMut) -> io::Result<()> {
        self.codec.encode(payload, bytes)
    }
}

type Frames = Framed<Box<dyn Io>, Lengths>;

/// An admitted channel.
pub struct Channel(Frames);

impl Channel {
    /// Say `hello` on `stream`, whose peer the transport has verified, and wait for the answer.
    ///
    /// # Errors
    ///
    /// Returns an error if the Hello exceeds 4 KiB, the transport fails, the peer closes the
    /// stream, or its answer is a refusal, invalid, or a version the Hello doesn't offer.
    pub async fn connect(stream: Box<dyn Io>, hello: &Hello) -> Result<Self, Error> {
        let mut frames = framed(stream);
        if hello.build_id.len().saturating_add(hello.token.len()) > MAX_HELLO {
            return Err(
                io::Error::new(ErrorKind::InvalidInput, "the IPC Hello exceeds 4 KiB").into(),
            );
        }
        send(&mut frames, hello).await?;
        match receive(&mut frames).await? {
            Some(Handshake::Accept(version)) if hello.versions.contains(version) => {
                frames.codec_mut().codec.set_max_frame_length(MAX_FRAME);
                Ok(Self(frames))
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

    /// Wait for the Hello of a client on `stream` and answer it.
    ///
    /// # Errors
    ///
    /// Returns an error if the transport fails, the peer closes the stream, or its Hello is
    /// invalid or not what is `expected`. A peer without the token gets no answer.
    pub async fn accept(stream: Box<dyn Io>, expected: &Expected<'_>) -> Result<Self, Error> {
        let mut frames = framed(stream);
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
        frames.codec_mut().codec.set_max_frame_length(MAX_FRAME);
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

/// Frames of a stream whose peer isn't admitted yet.
fn framed(stream: Box<dyn Io>) -> Frames {
    let codec = LengthDelimitedCodec::builder()
        .max_frame_length(MAX_HELLO)
        .new_codec();
    Framed::new(
        stream,
        Lengths {
            codec,
            inside: false,
        },
    )
}

async fn send<T: Serialize, S: Sink<Bytes, Error = io::Error> + Unpin>(
    sink: &mut S,
    message: &T,
) -> Result<(), Error> {
    sink.send(Bytes::from(postcard::to_allocvec(message)?))
        .await?;
    Ok(())
}

async fn receive<T: DeserializeOwned, S: Stream<Item = io::Result<BytesMut>> + Unpin>(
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
