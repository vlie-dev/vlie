// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Real TCP peers for public transport tests, with the stable, pre-admission
//! Postcard layout as a fixture. The IPC implementation owns actual admission
//! and application-frame handling.

use bytes::Bytes;
use futures_util::{SinkExt as _, StreamExt as _};
use serde::{Deserialize, Serialize};
use tokio::net::{TcpListener, TcpStream};
use tokio_util::codec::{Framed, LengthDelimitedCodec};
use vlie_ipc::{
    Address, Error, IPC_PROTOCOL_VERSION, Listener, MIN_IPC_PROTOCOL_VERSION, Refusal, Token,
    VersionRange,
};

pub(super) const MAX_HELLO: usize = 4 * 1024;
pub(super) const SUPPORTED_VERSIONS: VersionRange = VersionRange {
    min: MIN_IPC_PROTOCOL_VERSION,
    max: IPC_PROTOCOL_VERSION,
};

#[derive(Serialize, Deserialize)]
pub(super) struct Hello {
    pub build_id: String,
    pub versions: VersionRange,
    pub token: String,
}
impl Hello {
    pub(super) fn new(build_id: &str, versions: VersionRange, token: &str) -> Self {
        Self {
            build_id: build_id.to_owned(),
            versions,
            token: token.to_owned(),
        }
    }
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Handshake {
    Accept(u32),
    Refuse(Refusal),
}

pub(super) type Frames = Framed<TcpStream, LengthDelimitedCodec>;
pub(super) fn framed(socket: TcpStream) -> Frames {
    LengthDelimitedCodec::builder()
        .max_frame_length(8 * 1024 * 1024)
        .new_framed(socket)
}

pub(super) async fn send<T: Serialize>(frames: &mut Frames, message: &T) -> std::io::Result<()> {
    frames
        .send(Bytes::from(postcard::to_allocvec(message).unwrap()))
        .await
}

pub(super) async fn receive<T: serde::de::DeserializeOwned>(
    frames: &mut Frames,
) -> Result<Option<T>, Error> {
    let Some(bytes) = frames.next().await.transpose()? else {
        return Ok(None);
    };
    let (message, rest) = postcard::take_from_bytes(&bytes)?;
    assert!(rest.is_empty(), "the test peer received trailing bytes");
    Ok(Some(message))
}

pub(super) fn wire_bytes<T: Serialize>(message: &T) -> Vec<u8> {
    let body = postcard::to_allocvec(message).unwrap();
    let size = u32::try_from(body.len()).unwrap().to_be_bytes();
    [&size[..], &body].concat()
}

pub(super) async fn listening(token: Token) -> Listener {
    let address = "tcp://127.0.0.1:0".parse().unwrap();
    Listener::bind_at(&address, Some(token)).await.unwrap()
}

pub(super) async fn raw_connect(listener: &Listener) -> TcpStream {
    TcpStream::connect(("127.0.0.1", listener.port().unwrap()))
        .await
        .unwrap()
}

pub(super) async fn raw_server() -> (TcpListener, Address) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let address = format!("tcp://{}", listener.local_addr().unwrap())
        .parse()
        .unwrap();
    (listener, address)
}
