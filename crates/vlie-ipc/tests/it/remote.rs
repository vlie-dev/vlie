// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Addresses other than the default local endpoint: TCP with a token, and a named socket.

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpStream;
use vlie_ipc::{Address, Error, IPC_PROTOCOL_VERSION, Listener, Message, Token, connect_at};

fn loopback() -> Address {
    "tcp://127.0.0.1:0".parse().expect("a TCP address")
}

async fn serve_one(listener: &Listener) -> Result<(), Error> {
    let mut channel = listener.accept().await?.handshake().await?;
    assert_eq!(channel.version(), IPC_PROTOCOL_VERSION);
    while let Some(message) = channel.receive().await? {
        channel.send(&message).await?;
    }
    Ok(())
}

async fn listening(token: &str) -> (Listener, Address) {
    let listener = Listener::bind_at(&loopback(), Token::new(token))
        .await
        .expect("a loopback listener");
    let port = listener.port().expect("a TCP listener has a port");
    let address = format!("tcp://127.0.0.1:{port}")
        .parse()
        .expect("a TCP address");
    (listener, address)
}

#[tokio::test]
async fn a_connection_with_the_token_exchanges_messages() {
    let (listener, address) = listening("secret").await;
    let client = async {
        let token = Token::new("secret").unwrap();
        let mut channel = connect_at(&address, "another build", Some(&token))
            .await
            .unwrap();
        channel.send(&Message::Cancel { id: 3 }).await.unwrap();
        assert_eq!(
            channel.receive().await.unwrap(),
            Some(Message::Cancel { id: 3 })
        );
    };
    let (served, ()) = tokio::join!(serve_one(&listener), client);
    served.unwrap();
}

#[tokio::test]
async fn a_connection_without_the_token_gets_no_answer() {
    let (listener, address) = listening("secret").await;
    let port = listener.port().unwrap();
    let wrong = Token::new("guess").unwrap();
    let (served, client) = tokio::join!(
        serve_one(&listener),
        connect_at(&address, "build", Some(&wrong)),
    );
    assert!(matches!(served, Err(Error::Unauthenticated)), "{served:?}");
    assert!(matches!(client, Err(Error::Closed)));

    // A peer that sends no Hello of this protocol reads nothing either.
    let raw = async {
        let mut raw = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        raw.write_all(&[0, 0, 0, 1, 0]).await.unwrap();
        let mut answer = Vec::new();
        raw.read_to_end(&mut answer).await.map(|_| answer)
    };
    let (served, answer) = tokio::join!(serve_one(&listener), raw);
    assert!(served.is_err());
    assert_eq!(answer.unwrap_or_default(), Vec::<u8>::new());
    assert!(matches!(
        connect_at(&address, "build", None).await,
        Err(Error::NoToken)
    ));
}

#[tokio::test]
async fn tcp_is_never_bound_without_a_token() {
    for address in ["tcp://0.0.0.0:0", "tcp://127.0.0.1:0"] {
        let error = Listener::bind_at(&address.parse().unwrap(), None)
            .await
            .err()
            .unwrap();
        assert!(error.to_string().contains("needs a token"), "{error}");
    }
}

#[cfg(unix)]
#[tokio::test]
async fn an_address_admits_a_client_of_another_build() {
    use std::os::unix::fs::PermissionsExt as _;

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("vlied.sock");
    let address = Address::Unix(path.clone());
    let listener = Listener::bind_at(&address, None).await.unwrap();
    assert_eq!(
        std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let client = async {
        drop(connect_at(&address, "another build", None).await.unwrap());
    };
    let (served, ()) = tokio::join!(serve_one(&listener), client);
    served.unwrap();
    // A live socket is not taken over.
    assert!(Listener::bind_at(&address, None).await.is_err());
    drop(listener);
    // The socket left behind is replaced, and another file is not.
    let listener = Listener::bind_at(&address, None).await.unwrap();
    listener.close().unwrap();
    assert!(!path.exists());
    std::fs::write(&path, "kept").unwrap();
    assert!(Listener::bind_at(&address, None).await.is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "kept");
}

/// The pipe counterpart of the socket test: another build is admitted, a
/// served name is not taken over, and a closed one can be bound again.
#[cfg(windows)]
#[tokio::test]
async fn a_named_pipe_address_admits_a_client_of_another_build() {
    let name = format!(r"\\.\pipe\vlie-ipc-test-{}", std::process::id());
    let address = Address::Pipe(name);
    let listener = Listener::bind_at(&address, None).await.unwrap();
    let client = async {
        drop(connect_at(&address, "another build", None).await.unwrap());
    };
    let (served, ()) = tokio::join!(serve_one(&listener), client);
    served.unwrap();
    assert!(Listener::bind_at(&address, None).await.is_err());
    listener.close().unwrap();
    assert!(connect_at(&address, "build", None).await.is_err());
    Listener::bind_at(&address, None).await.unwrap();
}
