// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Deadlines of the handshake over the transports of the operating system. Where a deadline has
//! passed, a test polls once, because a clock that stands still jumps to any later deadline when a
//! test waits.

use std::pin::pin;
use std::task::Poll;
use std::time::Duration;

use futures_util::poll;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use vlie_ipc::{Address, Error, IPC_PROTOCOL_VERSION, Token, connect_at};

use super::loopback::listening;
use super::wire_fixture::{accepted, hello, range};

/// The time either side has for the handshake.
const DEADLINE: Duration = Duration::from_secs(5);

/// More than what a timer rounds its deadline up by, which is a part of a millisecond.
const ROUNDING: Duration = Duration::from_millis(2);

async fn raw_connect(address: &Address) -> TcpStream {
    let Address::Tcp { host, port } = address else {
        panic!("{address} is no TCP address");
    };
    TcpStream::connect((host.as_str(), *port)).await.unwrap()
}

fn this_build() -> Vec<u8> {
    let versions = range(IPC_PROTOCOL_VERSION, IPC_PROTOCOL_VERSION);
    hello("build", versions, "secret")
}

#[tokio::test]
async fn silent_client_does_not_delay_a_second_handshake() {
    let (listener, address) = listening("secret").await;
    let _silent = raw_connect(&address).await;
    let incoming = listener.accept().await.unwrap();
    let mut stalled = pin!(incoming.handshake());
    assert!(poll!(stalled.as_mut()).is_pending());

    let mut second = raw_connect(&address).await;
    second.write_all(&this_build()).await.unwrap();
    let admitted = listener.accept().await.unwrap().handshake().await;
    assert!(admitted.is_ok());
    let mut answer = [0; 6];
    second.read_exact(&mut answer).await.unwrap();
    assert_eq!(answer[..], accepted(IPC_PROTOCOL_VERSION));

    assert!(poll!(stalled.as_mut()).is_pending());
    tokio::time::pause();
    tokio::time::advance(DEADLINE + ROUNDING).await;
    assert!(matches!(
        poll!(stalled.as_mut()),
        Poll::Ready(Err(Error::Timeout))
    ));
}

/// A connection that waits for its turn uses up its time, so many silent peers hold a place no
/// longer than one.
#[tokio::test]
async fn the_time_of_a_handshake_starts_when_the_peer_is_accepted() {
    tokio::time::pause();
    let (listener, address) = listening("secret").await;
    let _silent = raw_connect(&address).await;
    let waiting = listener.accept().await.unwrap();
    tokio::time::advance(DEADLINE - Duration::from_millis(1)).await;
    let mut handshake = pin!(waiting.handshake());
    assert!(poll!(handshake.as_mut()).is_pending());
    tokio::time::advance(ROUNDING).await;
    assert!(matches!(
        poll!(handshake.as_mut()),
        Poll::Ready(Err(Error::Timeout))
    ));
}

#[tokio::test]
async fn a_client_waits_five_seconds_for_an_answer() {
    let silent = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let address: Address = format!("tcp://{}", silent.local_addr().unwrap())
        .parse()
        .unwrap();
    let token = Token::new("secret").unwrap();
    let mut client = pin!(connect_at(&address, "build", Some(&token)));
    let daemon = async {
        let (mut socket, _) = silent.accept().await.unwrap();
        let mut said = vec![0; this_build().len()];
        socket.read_exact(&mut said).await.unwrap();
        assert_eq!(said, this_build());
        socket
    };
    let _open = tokio::select! {
        _ = client.as_mut() => panic!("nothing was answered"),
        socket = daemon => socket,
    };
    assert!(poll!(client.as_mut()).is_pending());
    tokio::time::pause();
    tokio::time::advance(DEADLINE / 2).await;
    assert!(poll!(client.as_mut()).is_pending());
    tokio::time::advance(DEADLINE / 2 + ROUNDING).await;
    assert!(matches!(
        poll!(client.as_mut()),
        Poll::Ready(Err(Error::Timeout))
    ));
}
