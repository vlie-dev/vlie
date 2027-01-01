// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::wire_fixture::{
    Handshake, Hello, MAX_HELLO, SUPPORTED_VERSIONS, framed, listening, raw_connect, receive, send,
};
use std::io::ErrorKind;
use vlie_ipc::{Address, Error, Token};

async fn matches_token(token: &Token, offered: &str) -> bool {
    let listener = listening(token.clone()).await;
    let mut peer = framed(raw_connect(&listener).await);
    send(&mut peer, &Hello::new("build", SUPPORTED_VERSIONS, offered))
        .await
        .unwrap();
    let (server, reply) = tokio::join!(
        async { listener.accept().await.unwrap().handshake().await },
        receive::<Handshake>(&mut peer),
    );
    match server {
        Ok(channel) => {
            assert_eq!(reply.unwrap(), Some(Handshake::Accept(channel.version())));
            true
        }
        Err(Error::Unauthenticated) => {
            assert!(matches!(reply, Ok(None) | Err(Error::Io(_))));
            false
        }
        Err(error) => panic!("unexpected token admission error: {error}"),
    }
}

#[test]
fn the_address_forms_parse_and_print() {
    for text in [
        "unix:///run/vlie/vlied.sock",
        r"npipe://\\.\pipe\vlied",
        "tcp://host.docker.internal:7450",
        "tcp://127.0.0.1:0",
        "tcp://[::1]:7450",
    ] {
        assert_eq!(text.parse::<Address>().unwrap().to_string(), text);
    }
    for text in [
        "",
        "elsewhere:1",
        "unix://",
        "unix://relative/vlied.sock",
        r"npipe://\\.\pipe\",
        "npipe://vlied",
        "tcp://host",
        "tcp://:1",
        "tcp://host:65536",
        "tcp://::1:80",
        "tcp://[::1:80",
        "tcp://host/x:1",
    ] {
        let error = text.parse::<Address>().unwrap_err().to_string();
        assert!(error.contains(&format!("\"{text}\"")), "{error}");
    }
}

#[test]
fn address_syntax_rejects_malformed_hosts_and_nul_paths() {
    for text in [
        "tcp://[host]:80",
        "tcp://[127.0.0.1]:80",
        "tcp://[not::ipv6]:80",
        "tcp://host]:80",
        "tcp://[::1]]:80",
        "tcp://host name:80",
        "tcp://host\0name:80",
        "unix:///path\0suffix",
        "unix:///path/",
        "unix:///path/.",
        "unix:///path/..",
        "npipe://\\\\.\\pipe\\name\0suffix",
        r"npipe://\\another-host\pipe\name",
        r"npipe://\\.\pipe\name\child",
    ] {
        assert!(text.parse::<Address>().is_err(), "{text:?}");
    }
    for text in [
        "tcp://[2001:db8::1]:80",
        "tcp://[fe80::1%3]:80",
        "tcp://[fe80::1%eth0]:80",
        "tcp://host-name:80",
        "unix:///path with space",
        r"npipe://\\.\PIPE\name",
    ] {
        assert_eq!(text.parse::<Address>().unwrap().to_string(), text);
    }
}

#[tokio::test]
async fn a_token_is_trimmed_hidden_and_compared_whole() {
    let token = Token::new(" secret\n").unwrap();
    assert!(matches_token(&token, "secret").await);
    for other in ["", "secre", "secrets", "Secret"] {
        assert!(!matches_token(&token, other).await, "{other:?}");
    }
    assert_eq!(format!("{token:?}"), "Token(..)");
    assert!(Token::new(" \n").is_none());
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("token");
    std::fs::write(&file, "secret\n").unwrap();
    assert!(matches_token(&Token::from_file(&file).unwrap(), "secret").await);
    std::fs::write(&file, "\n").unwrap();
    assert!(Token::from_file(&file).is_err());
    assert!(Token::from_file(&directory.path().join("absent")).is_err());
}

#[tokio::test]
async fn token_file_contents_have_a_bounded_size() {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("token");
    let secret = "x".repeat(3 * 1024);
    std::fs::write(&file, format!("{secret}\n")).unwrap();
    assert!(matches_token(&Token::from_file(&file).unwrap(), &secret).await);
    std::fs::write(&file, format!("{secret}{}", " ".repeat(1024))).unwrap();
    assert!(matches_token(&Token::from_file(&file).unwrap(), &secret).await);

    std::fs::write(&file, format!("{secret}x")).unwrap();
    let error = Token::from_file(&file).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidData);
    assert!(error.to_string().contains("token"));
    assert!(Token::from_file(directory.path()).is_err());
    #[cfg(unix)]
    {
        let fifo = directory.path().join("fifo");
        assert!(
            std::process::Command::new("mkfifo")
                .arg(&fifo)
                .status()
                .unwrap()
                .success()
        );
        let error = Token::from_file(&fifo).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidData);
    }

    // A complete UTF-8 payload crosses the byte cap in the middle of
    // a four-byte scalar. Its size, rather than decoding, is the error.
    std::fs::write(&file, format!("{}😀", "x".repeat(MAX_HELLO))).unwrap();
    let error = Token::from_file(&file).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidData);
    assert!(error.to_string().contains("exceeds 4 KiB"), "{error}");
    std::fs::write(&file, [0xff]).unwrap();
    assert_eq!(
        Token::from_file(&file).unwrap_err().kind(),
        ErrorKind::InvalidData
    );

    std::fs::write(&file, format!("{secret}{}", " ".repeat(1025))).unwrap();
    let error = Token::from_file(&file).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidData);
    assert!(error.to_string().contains("token"));
}
