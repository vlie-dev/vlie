// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::wire_fixture::{
    Handshake, Hello, MAX_HELLO, SUPPORTED_VERSIONS, framed, listening, raw_connect, receive, send,
    wire_bytes,
};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use vlie_ipc::{Error, IPC_PROTOCOL_VERSION, Message, Token};

#[tokio::test]
async fn cancellation_has_a_big_endian_length_prefix() {
    let listener = listening(Token::new("secret").unwrap()).await;
    let mut peer = framed(raw_connect(&listener).await);
    send(
        &mut peer,
        &Hello::new("build", SUPPORTED_VERSIONS, "secret"),
    )
    .await
    .unwrap();
    let mut channel = listener.accept().await.unwrap().handshake().await.unwrap();
    assert_eq!(
        receive::<Handshake>(&mut peer).await.unwrap(),
        Some(Handshake::Accept(IPC_PROTOCOL_VERSION))
    );
    let mut peer = peer.into_inner();
    channel.send(&Message::Cancel { id: 8 }).await.unwrap();
    let mut bytes = [0; 6];
    peer.read_exact(&mut bytes).await.unwrap();
    assert_eq!(bytes, [0, 0, 0, 2, 2, 8]);
}

#[tokio::test]
async fn hello_limit_is_enforced_before_admission() {
    let versions = SUPPORTED_VERSIONS;
    let listener = listening(Token::new("secret").unwrap()).await;
    for size in [MAX_HELLO, MAX_HELLO + 1] {
        let base = Hello::new(&"x".repeat(MAX_HELLO - 16), versions, "secret");
        let extra = size - postcard::to_allocvec(&base).unwrap().len();
        let hello = Hello::new(&"x".repeat(base.build_id.len() + extra), versions, "secret");
        assert_eq!(postcard::to_allocvec(&hello).unwrap().len(), size);
        let following = Message::Response {
            id: 8,
            payload: vec![0; MAX_HELLO],
        };
        let mut peer = raw_connect(&listener).await;
        // Both frames reach the accept queue before admission, exercising the
        // buffered-frame transition over the real public TCP listener.
        peer.write_all(&[wire_bytes(&hello), wire_bytes(&following)].concat())
            .await
            .unwrap();
        let mut frames = framed(peer);
        let server = async {
            let mut channel = listener.accept().await.unwrap().handshake().await?;
            assert_eq!(channel.receive().await?, Some(following.clone()));
            Ok::<_, Error>(())
        };
        let (client, server) = tokio::join!(receive::<Handshake>(&mut frames), server);
        if size == MAX_HELLO {
            assert_eq!(
                client.unwrap(),
                Some(Handshake::Accept(IPC_PROTOCOL_VERSION))
            );
            server.unwrap();
        } else {
            assert!(matches!(server, Err(Error::Io(_))));
            assert!(matches!(client, Err(_) | Ok(None)));
        }
    }
}

#[tokio::test]
async fn rejects_oversized_truncated_and_trailing_frames() {
    let cases: &[(&str, &[u8])] = &[
        ("oversized", &[0, 128, 0, 1]),
        ("truncated", &[0, 0, 0, 2, 2]),
        ("trailing", &[0, 0, 0, 3, 2, 8, 0]),
    ];
    for (case, input) in cases {
        let listener = listening(Token::new("secret").unwrap()).await;
        let mut peer = framed(raw_connect(&listener).await);
        send(
            &mut peer,
            &Hello::new("build", SUPPORTED_VERSIONS, "secret"),
        )
        .await
        .unwrap();
        let mut channel = listener.accept().await.unwrap().handshake().await.unwrap();
        assert_eq!(
            receive::<Handshake>(&mut peer).await.unwrap(),
            Some(Handshake::Accept(IPC_PROTOCOL_VERSION))
        );
        let mut peer = peer.into_inner();
        peer.write_all(input).await.unwrap();
        peer.shutdown().await.unwrap();
        let result = channel.receive().await;
        match *case {
            "trailing" => assert!(matches!(result, Err(Error::InvalidFrame)), "{case}"),
            _ => assert!(matches!(result, Err(Error::Io(_))), "{case}"),
        }
    }
}
