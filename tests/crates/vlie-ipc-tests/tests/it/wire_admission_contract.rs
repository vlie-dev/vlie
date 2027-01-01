// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use tokio::io::{AsyncReadExt, AsyncWriteExt, duplex};

use vlie_ipc::wire::*;
use vlie_ipc::{Channel, Error, Message, StreamKind, VersionRange};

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
async fn clients_bound_both_handshake_frames() {
    use futures_util::poll;
    use std::{pin::pin, task::Poll};
    let versions = VersionRange { min: 9, max: 9 };
    for size in [MAX_HELLO, MAX_HELLO + 1] {
        let oversized = Hello::new(&"x".repeat(size), versions, "");
        let (local, mut peer) = duplex(MAX_HELLO * 2);
        let server = async {
            let mut prefix = [0; 4];
            if peer.read_exact(&mut prefix).await.is_ok() {
                send(&mut framed(peer), &Handshake::Accept(9))
                    .await
                    .unwrap();
                Some(prefix)
            } else {
                None
            }
        };
        let (client, observed) =
            tokio::join!(Channel::connect(Box::new(local), &oversized), server);
        let Err(Error::Io(error)) = client else {
            panic!("oversized Hello must fail");
        };
        if size > MAX_HELLO {
            assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
            assert_eq!(error.to_string(), "the IPC Hello exceeds 4 KiB");
        }
        assert_eq!(observed, None);
    }

    let (local, peer) = duplex(MAX_HELLO * 2);
    let hello = Hello::new("build", versions, "");
    let mut client = pin!(Channel::connect(Box::new(local), &hello));
    assert!(poll!(&mut client).is_pending());
    let mut frames = framed(peer);
    receive::<Hello, _>(&mut frames).await.unwrap().unwrap();
    // Only the oversize length prefix is needed for immediate rejection.
    frames
        .get_mut()
        .write_all(&u32::try_from(MAX_HELLO + 1).unwrap().to_be_bytes())
        .await
        .unwrap();
    assert!(matches!(poll!(&mut client), Poll::Ready(Err(Error::Io(_)))));

    let (local, peer) = duplex(MAX_HELLO * 2);
    let message = Message::Response {
        id: 8,
        payload: vec![0; MAX_HELLO],
    };
    let server = async {
        let mut frames = framed(peer);
        receive::<Hello, _>(&mut frames).await.unwrap().unwrap();
        send(&mut frames, &Handshake::Accept(9)).await.unwrap();
        send(&mut frames, &message).await.unwrap();
    };
    let client = async {
        let mut channel = Channel::connect(Box::new(local), &hello).await.unwrap();
        assert_eq!(channel.receive().await.unwrap(), Some(message.clone()));
    };
    tokio::join!(client, server);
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
