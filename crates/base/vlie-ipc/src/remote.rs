// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Listening on and connecting to an [`Address`]: a socket, a pipe or a TCP port that a
//! client of another build or another container may reach.

use std::io::{self, ErrorKind};

use tokio::net::{TcpListener, TcpStream, lookup_host};
use tokio::time::timeout;

use crate::wire::{self, Hello};
use crate::{Address, Channel, Error, HANDSHAKE_TIMEOUT, Listener, SUPPORTED_VERSIONS, Socket};
use crate::{Stream, Token, sys};

impl Listener {
    /// Listen at `address` under the current Tokio runtime. A client needs no equal build ID
    /// here; over TCP it needs `token`, and over a socket or pipe it must be the same user.
    /// A socket no process listens on is replaced.
    ///
    /// # Errors
    ///
    /// Returns an error if a TCP address has no token, the address is of another platform, is
    /// reserved for a build's local endpoint, already served or cannot be bound.
    pub async fn bind_at(address: &Address, token: Option<Token>) -> io::Result<Self> {
        address.validate()?;
        address.validate_listener_namespace()?;
        let (socket, token) = match address {
            Address::Tcp { host, port } => {
                let token = token.ok_or_else(|| {
                    io::Error::new(ErrorKind::InvalidInput, "a tcp:// listener needs a token")
                })?;
                token.validate_length()?;
                let socket = TcpListener::bind((host.as_str(), *port)).await?;
                (Socket::Tcp(socket), Some(token))
            }
            Address::Unix(path) => {
                let socket = sys::listen_at_path(path).await?;
                (Socket::Local(Box::new(socket)), None)
            }
            Address::Pipe(pipe) => (Socket::Local(Box::new(sys::listen_at_pipe(pipe)?)), None),
        };
        Ok(Self {
            socket,
            build_id: None,
            token,
        })
    }

    /// The port of a TCP listener, which tells which one `tcp://host:0` took.
    #[must_use]
    pub fn port(&self) -> Option<u16> {
        match &self.socket {
            Socket::Tcp(socket) => socket.local_addr().ok().map(|address| address.port()),
            Socket::Local(_) => None,
        }
    }
}

/// Open a channel to the daemon listening at `address`, and agree on a protocol version.
/// `build_id` only names the caller; the daemon doesn't compare it. `token` is sent over TCP
/// alone.
///
/// # Errors
///
/// Returns an error if the transport or credential check fails, a TCP address has no token, the
/// handshake fails or is refused, or it does not complete before the deadline. A daemon answers
/// a wrong token by closing, which is [`Error::Closed`].
pub async fn connect_at(
    address: &Address,
    build_id: &str,
    token: Option<&Token>,
) -> Result<Channel, Error> {
    address.validate()?;
    let token = match (address, token) {
        (Address::Tcp { .. }, None) => return Err(Error::NoToken),
        (Address::Tcp { .. }, Some(token)) => {
            token.validate_length()?;
            token.text()
        }
        (Address::Unix(_) | Address::Pipe(_), _) => "",
    };
    timeout(HANDSHAKE_TIMEOUT, async {
        let stream: Box<dyn Stream> = match address {
            Address::Tcp { host, port } => Box::new(connect_tcp(host, *port).await?),
            Address::Unix(path) => Box::new(sys::connect_to_path(path).await?),
            Address::Pipe(pipe) => Box::new(sys::connect_to_pipe(pipe).await?),
        };
        let hello = Hello::new(build_id, SUPPORTED_VERSIONS, token);
        wire::Channel::connect(stream, &hello).await
    })
    .await
    .map_err(|_| Error::Timeout)?
}

async fn connect_tcp(host: &str, port: u16) -> io::Result<TcpStream> {
    let mut failure = io::Error::new(ErrorKind::NotFound, "the host name has no address");
    for address in lookup_host((host, port)).await? {
        match TcpStream::connect(address).await {
            Ok(stream) => {
                stream.set_nodelay(true)?;
                return Ok(stream);
            }
            Err(error) => failure = error,
        }
    }
    Err(failure)
}
