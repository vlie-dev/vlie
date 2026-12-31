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

/// The most a peer may make the listener buffer before it is admitted.
const MAX_HELLO: usize = 4 * 1024;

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
    fn common(self, other: Self) -> Option<u32> {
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
pub(crate) struct Hello {
    build_id: String,
    versions: VersionRange,
    /// Empty where the transport authenticates the peer.
    token: String,
}

impl Hello {
    pub(crate) fn new(build_id: &str, versions: VersionRange, token: &str) -> Self {
        Self {
            build_id: build_id.to_owned(),
            versions,
            token: token.to_owned(),
        }
    }
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Handshake {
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
pub(crate) struct Expected<'a> {
    pub(crate) build_id: Option<&'a str>,
    pub(crate) token: Option<&'a Token>,
    pub(crate) versions: VersionRange,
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
    pub(crate) async fn connect(stream: Box<dyn Io>, hello: &Hello) -> Result<Self, Error> {
        let mut frames = framed(stream);
        send(&mut frames, hello).await?;
        match receive(&mut frames).await? {
            Some(Handshake::Accept(version)) if hello.versions.contains(version) => {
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

    pub(crate) async fn accept(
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
        frames.codec_mut().set_max_frame_length(MAX_FRAME);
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

    #[test]
    fn version_ranges_share_their_highest_common_version() {
        let range = |min, max| VersionRange { min, max };
        for (a, b, common) in [
            (range(2, 2), range(2, 2), Some(2)),
            (range(2, 4), range(3, 9), Some(4)),
            (range(3, 9), range(2, 4), Some(4)),
            (range(2, 3), range(4, 5), None),
            (range(4, 5), range(2, 3), None),
        ] {
            assert_eq!(a.common(b), common, "{a} and {b}");
        }
    }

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

    /// Any local process may connect, so any bytes at all are messages, then
    /// the end or an error: never a panic, before the handshake or after it.
    #[tokio::test]
    async fn any_bytes_are_messages_or_an_error() {
        // A linear congruential generator, seeded so that a failure repeats.
        let mut state = 9441_u64;
        let mut random = |below: usize| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            usize::try_from(state >> 33).unwrap() % below
        };
        let versions = VersionRange { min: 1, max: 3 };
        let expected = Expected {
            build_id: Some("build"),
            token: None,
            versions,
        };
        let messages = [
            Message::Request {
                id: 1,
                method: "check".into(),
                payload: vec![1, 2, 3],
            },
            Message::Stream {
                id: 1,
                kind: StreamKind::Stdin,
                bytes: b"class A {}".to_vec(),
            },
            Message::StreamEnd {
                id: 1,
                kind: StreamKind::Stdin,
            },
        ];
        let frame = |body: Vec<u8>| {
            let length = u32::try_from(body.len()).unwrap().to_be_bytes();
            [&length[..], &body].concat()
        };
        let hello = frame(postcard::to_allocvec(&Hello::new("build", versions, "")).unwrap());
        let stream: Vec<u8> = messages
            .iter()
            .flat_map(|message| frame(postcard::to_allocvec(message).unwrap()))
            .collect();
        for _ in 0..2000 {
            let mut bytes = if random(2) == 0 {
                [&hello[..], &stream].concat()
            } else {
                stream.clone()
            };
            for _ in 0..random(4) {
                let at = random(bytes.len());
                match random(3) {
                    0 => bytes[at] = u8::try_from(random(256)).unwrap(),
                    1 => bytes[at] = [0, 0x7F, 0x80, 0xFF][random(4)],
                    _ => bytes.truncate(at + 1),
                }
            }
            for admitted in [false, true] {
                let (local, mut peer) = duplex(1024);
                peer.write_all(&bytes).await.unwrap();
                drop(peer);
                if admitted {
                    let mut frames = framed(local);
                    while let Ok(Some(_)) = receive::<Message, _>(&mut frames).await {}
                } else if let Ok(mut channel) = Channel::accept(Box::new(local), &expected).await {
                    while let Ok(Some(_)) = channel.receive().await {}
                }
            }
        }
    }
}
