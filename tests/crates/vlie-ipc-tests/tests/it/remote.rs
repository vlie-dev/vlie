// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Addresses other than the default local endpoint: TCP with a token, and a named socket.

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpStream;
use vlie_ipc::{Address, Error, Listener, Message, Token, connect_at};

use super::loopback::listening;

fn loopback() -> Address {
    "tcp://127.0.0.1:0".parse().expect("a TCP address")
}

async fn serve_one(listener: &Listener) -> Result<(), Error> {
    let mut channel = listener.accept().await?.handshake().await?;
    while let Some(message) = channel.receive().await? {
        channel.send(&message).await?;
    }
    Ok(())
}

#[tokio::test]
async fn two_ephemeral_listeners_own_different_ports() {
    let ((first, first_address), (second, second_address)) =
        tokio::join!(listening("first"), listening("second"));
    assert_ne!(first_address, second_address);
    assert_ne!(first.tcp_address().unwrap(), second.tcp_address().unwrap());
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
    let Address::Tcp { host, port } = &address else {
        panic!("{address} is no TCP address");
    };
    let wrong = Token::new("guess").unwrap();
    let (served, client) = tokio::join!(
        serve_one(&listener),
        connect_at(&address, "build", Some(&wrong)),
    );
    assert!(matches!(served, Err(Error::Unauthenticated)), "{served:?}");
    assert!(matches!(client, Err(Error::Closed)));

    // A peer that sends no Hello of this protocol reads nothing either.
    let raw = async {
        let mut raw = TcpStream::connect((host.as_str(), *port)).await.unwrap();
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

    let directory = super::directories::private_directory();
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
    assert!(directory.path().join("vlied.sock.vlied.lock").is_file());
    std::fs::write(&path, "kept").unwrap();
    assert!(Listener::bind_at(&address, None).await.is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "kept");
}

#[cfg(unix)]
#[tokio::test]
async fn explicit_listeners_cannot_claim_a_generated_local_endpoint() {
    use std::os::unix::fs::symlink;
    use vlie_ipc::{Endpoint, EndpointState};

    use super::directories::socket_of;

    let directory = super::directories::private_directory();
    let endpoint = Endpoint::in_directory("local-build", directory.path()).unwrap();
    endpoint.create_run_dir().unwrap();
    let path = socket_of(&endpoint);
    let alias = directory.path().join("alias");
    symlink(endpoint.run_dir(), &alias).unwrap();
    for name in [
        path.clone(),
        alias.join(path.file_name().unwrap()),
        path.with_file_name(
            path.file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .to_ascii_uppercase(),
        ),
        endpoint.lock_path(),
    ] {
        let error = Listener::bind_at(&Address::Unix(name), None)
            .await
            .err()
            .unwrap();
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
    }
    assert_eq!(endpoint.probe().await.unwrap(), EndpointState::Absent);

    let old = endpoint.bind().unwrap();
    drop(old);
    assert_eq!(endpoint.probe().await.unwrap(), EndpointState::Stale);
    let error = Listener::bind_at(&Address::Unix(path.clone()), None)
        .await
        .err()
        .unwrap();
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
    assert_eq!(endpoint.probe().await.unwrap(), EndpointState::Stale);
    endpoint.remove_stale().await.unwrap();
    let replacement = endpoint.bind().unwrap();
    let (incoming, client) = tokio::join!(
        async { replacement.accept().await.unwrap().handshake().await },
        endpoint.connect(),
    );
    incoming.unwrap();
    client.unwrap();
    replacement.close().unwrap();

    let ordinary = Address::Unix(path.with_file_name("vlied-custom.sock"));
    Listener::bind_at(&ordinary, None)
        .await
        .unwrap()
        .close()
        .unwrap();
}

#[tokio::test]
async fn generated_pipe_names_are_reserved_at_the_shared_bind_boundary() {
    let digest = "1234567890abcdef1234567890abcdef";
    for name in [
        format!(r"\\.\pipe\vlied-S-1-5-21-100-{digest}"),
        format!(r"\\.\PIPE\VLIED-s-1-5-21-100-{digest}-0123456789abcdef"),
    ] {
        let error = Listener::bind_at(&Address::Pipe(name), None)
            .await
            .err()
            .unwrap();
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
        assert!(error.to_string().contains("reserved"), "{error}");
    }
}

#[tokio::test]
async fn oversized_tokens_are_rejected_before_io() {
    let secret = "x".repeat(3 * 1024);
    let (listener, address) = listening(&secret).await;
    let token = Token::new(&secret).unwrap();
    let client = async {
        drop(
            connect_at(&address, "a client build", Some(&token))
                .await
                .unwrap(),
        );
    };
    let (served, ()) = tokio::join!(serve_one(&listener), client);
    served.unwrap();

    let oversized = Token::new(&format!("{secret}x")).unwrap();
    let error = Listener::bind_at(&loopback(), Some(oversized.clone()))
        .await
        .err()
        .unwrap();
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
    assert!(error.to_string().contains("token"));
    // The address is unreachable, so a connection attempt would yield a different error.
    let error = connect_at(&loopback(), "a client build", Some(&oversized))
        .await
        .err()
        .unwrap();
    assert!(matches!(error, Error::Io(error) if error.kind() == std::io::ErrorKind::InvalidInput));
}

#[tokio::test]
async fn constructed_addresses_obey_the_same_syntax_as_parsed_addresses() {
    for address in [
        Address::Unix("relative.sock".into()),
        Address::Unix("/tmp/vlie.sock/".into()),
        Address::Unix("/tmp/vlie\0.sock".into()),
        Address::Pipe(r"\\another-host\pipe\vlied".to_owned()),
        Address::Pipe(r"\\.\pipe\".to_owned()),
        Address::Tcp {
            host: String::new(),
            port: 0,
        },
        Address::Tcp {
            host: "[::1]".to_owned(),
            port: 0,
        },
    ] {
        let token = Token::new("secret").unwrap();
        let error = Listener::bind_at(&address, Some(token.clone()))
            .await
            .err()
            .unwrap();
        assert_eq!(
            error.kind(),
            std::io::ErrorKind::InvalidInput,
            "{address}: {error}"
        );
        let error = connect_at(&address, "a client build", Some(&token))
            .await
            .err()
            .unwrap();
        assert!(
            matches!(error, Error::Io(ref error) if error.kind() == std::io::ErrorKind::InvalidInput),
            "{address}: {error}"
        );
    }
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

/// Where no transport of the platform serves an address, both sides say so.
#[tokio::test]
async fn an_address_of_another_platform_is_unsupported() {
    let foreign = if cfg!(unix) {
        Address::Pipe(r"\\.\pipe\vlie-ipc-test".to_owned())
    } else {
        Address::Unix("/tmp/vlie-ipc-test.sock".into())
    };
    let error = Listener::bind_at(&foreign, None).await.err().unwrap();
    assert_eq!(error.kind(), std::io::ErrorKind::Unsupported, "{error}");
    let error = connect_at(&foreign, "build", None).await.err().unwrap();
    assert!(
        matches!(&error, Error::Io(error) if error.kind() == std::io::ErrorKind::Unsupported),
        "{error}"
    );
    assert!(!error.is_unserved());
}

#[tokio::test]
async fn a_tcp_port_is_served_by_one_listener_until_it_closes() {
    let (listener, address) = listening("secret").await;
    let token = Token::new("secret").unwrap();
    let error = Listener::bind_at(&address, Some(token.clone()))
        .await
        .err()
        .unwrap();
    assert_eq!(error.kind(), std::io::ErrorKind::AddrInUse);

    listener.close().unwrap();
    let error = connect_at(&address, "build", Some(&token))
        .await
        .err()
        .unwrap();
    assert!(
        matches!(&error, Error::Io(error) if error.kind() == std::io::ErrorKind::ConnectionRefused),
        "{error}"
    );
}

#[cfg(unix)]
mod named_socket {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    use tokio::net::UnixListener;
    use vlie_ipc::{Address, Error, IPC_PROTOCOL_VERSION, Listener, Token, connect_at};

    use crate::directories::private_directory;
    use crate::wire_fixture::{accepted, hello, range};

    /// The transport names the user, so a token goes no further than TCP.
    #[tokio::test]
    async fn a_token_is_neither_sent_to_a_socket_nor_asked_for_there() {
        let directory = private_directory();
        let token = Token::new("secret").unwrap();
        let raw = directory.path().join("raw.sock");
        let daemon = UnixListener::bind(&raw).unwrap();
        let versions = range(IPC_PROTOCOL_VERSION, IPC_PROTOCOL_VERSION);
        let expected = hello("build", versions, "");
        let serve = async {
            let (mut socket, _) = daemon.accept().await.unwrap();
            let mut said = vec![0; expected.len()];
            socket.read_exact(&mut said).await.unwrap();
            assert_eq!(said, expected);
            let answer = accepted(IPC_PROTOCOL_VERSION);
            socket.write_all(&answer).await.unwrap();
        };
        let address = Address::Unix(raw);
        let (client, ()) = tokio::join!(connect_at(&address, "build", Some(&token)), serve);
        client.unwrap();

        let address = Address::Unix(directory.path().join("served.sock"));
        let listener = Listener::bind_at(&address, Some(token)).await.unwrap();
        let (admitted, client) = tokio::join!(
            async { listener.accept().await.unwrap().handshake().await },
            connect_at(&address, "build", None),
        );
        admitted.unwrap();
        client.unwrap();
    }

    #[tokio::test]
    async fn a_socket_without_a_daemon_is_unserved() {
        let directory = private_directory();
        let path = directory.path().join("gone.sock");
        let address = Address::Unix(path.clone());
        let absent = connect_at(&address, "build", None).await.err().unwrap();
        assert!(absent.is_unserved(), "{absent}");
        drop(UnixListener::bind(&path).unwrap());
        let stale = connect_at(&address, "build", None).await.err().unwrap();
        assert!(
            matches!(&stale, Error::Io(error) if error.kind() == std::io::ErrorKind::ConnectionRefused),
            "{stale}"
        );
        assert!(stale.is_unserved());
    }
}
