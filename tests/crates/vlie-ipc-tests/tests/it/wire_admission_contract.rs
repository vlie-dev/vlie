// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Who is admitted to a channel and at which version, decided in memory.

use std::io::{self, ErrorKind};
use std::pin::pin;
use std::task::Poll;

use futures_util::poll;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _, duplex};
use vlie_ipc::wire::{Expected, Hello, admit};
use vlie_ipc::{Channel, Error, Message, Refusal, StreamKind, Token};

use super::wire_fixture::{
    MAX_HELLO, REFUSED_BUILD, Random, accepted, admission, connection, frame, hello, range,
    refused_protocol, sized,
};

fn anyone() -> Expected<'static> {
    Expected {
        build_id: None,
        token: None,
        versions: range(1, 3),
    }
}

#[test]
fn version_ranges_share_their_highest_common_version() {
    for (a, b, common) in [
        (range(2, 2), range(2, 2), Some(2)),
        (range(2, 4), range(3, 9), Some(4)),
        (range(2, 4), range(4, 9), Some(4)),
        (range(2, 3), range(4, 5), None),
        (
            range(0, u32::MAX),
            range(u32::MAX, u32::MAX),
            Some(u32::MAX),
        ),
    ] {
        assert_eq!(a.common(b), common, "{a} and {b}");
        assert_eq!(b.common(a), common, "{b} and {a}");
    }
}

/// A peer can also claim a range that holds nothing.
#[test]
fn the_common_version_of_any_two_ranges_is_the_highest_that_both_hold() {
    for bits in 0..6_u32.pow(4) {
        let digit = |place: u32| bits / 6_u32.pow(place) % 6;
        let (a, b) = (range(digit(0), digit(1)), range(digit(2), digit(3)));
        let holds = |versions: vlie_ipc::VersionRange, version: u32| {
            versions.min <= version && version <= versions.max
        };
        let highest = (0..6).rev().find(|&v| holds(a, v) && holds(b, v));
        assert_eq!(a.common(b), highest, "{a} and {b}");
    }
}

#[tokio::test]
async fn a_peer_that_is_another_user_gets_no_byte() {
    for (peer, expected, admitted) in [(1000, 1000, true), (1001, 1000, false), (0, 1000, false)] {
        let (local, mut remote) = duplex(64);
        remote.write_all(b"hello").await.unwrap();
        let outcome = admit(local, Ok(peer), &expected);
        assert_eq!(outcome.is_ok(), admitted, "{peer} for {expected}");
        match outcome {
            Ok(mut stream) => {
                let mut unread = [0; 5];
                stream.read_exact(&mut unread).await.unwrap();
                assert_eq!(&unread, b"hello");
            }
            Err(error) => {
                assert_eq!(error.kind(), ErrorKind::PermissionDenied);
                let mut answer = Vec::new();
                remote.read_to_end(&mut answer).await.unwrap();
                assert_eq!(answer, b"");
            }
        }
    }
}

#[tokio::test]
async fn a_peer_the_system_cannot_name_gets_no_byte() {
    let (local, mut remote) = duplex(64);
    let unknown: io::Result<u32> = Err(ErrorKind::NotConnected.into());
    let error = admit(local, unknown, &1000).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::NotConnected);
    let mut answer = Vec::new();
    remote.read_to_end(&mut answer).await.unwrap();
    assert_eq!(answer, b"");
}

#[tokio::test]
async fn a_listener_admits_a_client_at_the_highest_common_version() {
    let build = Expected {
        build_id: Some("build"),
        ..anyone()
    };
    for (expected, said, answer) in [
        (&build, hello("build", range(1, 3), ""), accepted(3)),
        (&build, hello("build", range(2, 200), "x"), accepted(3)),
        (&build, hello("build", range(0, 2), ""), accepted(2)),
        (&anyone(), hello("another", range(3, 4), ""), accepted(3)),
        (&anyone(), hello("", range(1, 1), ""), accepted(1)),
    ] {
        let (outcome, answered) = admission(&said, expected).await;
        outcome.unwrap();
        assert_eq!(answered, answer, "{said:?}");
    }
    let distant = Expected {
        versions: range(300, 300),
        ..anyone()
    };
    let (outcome, answer) = admission(&hello("b", range(1, 300), ""), &distant).await;
    outcome.unwrap();
    assert_eq!(answer, [0, 0, 0, 3, 0, 0xAC, 0x02]);
}

#[tokio::test]
async fn a_client_of_another_build_receives_only_a_refusal() {
    let expected = Expected {
        build_id: Some("build"),
        ..anyone()
    };
    for (build, versions) in [
        ("other", range(1, 3)),
        ("builds", range(1, 3)),
        ("Build", range(1, 3)),
        ("", range(1, 3)),
        // The build is compared first, so its refusal says nothing about versions.
        ("other", range(7, 8)),
    ] {
        let (outcome, answer) = admission(&hello(build, versions, ""), &expected).await;
        assert!(
            matches!(outcome, Err(Error::Refused(Refusal::Build))),
            "{build:?}: {outcome:?}"
        );
        assert_eq!(answer, REFUSED_BUILD, "{build:?}");
    }
}

#[tokio::test]
async fn disjoint_versions_are_refused_with_both_ranges() {
    for offered in [range(4, 9), range(0, 0), range(3, 1)] {
        let (outcome, answer) = admission(&hello("build", offered, ""), &anyone()).await;
        let Err(Error::Incompatible { client, daemon }) = outcome else {
            panic!("{offered}: {outcome:?}");
        };
        assert_eq!((client, daemon), (offered, range(1, 3)));
        assert_eq!(answer, refused_protocol(range(1, 3)), "{offered}");
        assert_eq!(answer, [0, 0, 0, 4, 1, 1, 1, 3]);

        // The refusal tells the client the same.
        let said = Hello::new("build", offered, "");
        let (outcome, _) = connection(&answer, &said).await;
        let Err(Error::Incompatible { client, daemon }) = outcome else {
            panic!("{offered}: {outcome:?}");
        };
        assert_eq!((client, daemon), (offered, range(1, 3)));
    }
}

/// A caller without the token learns nothing, whatever else of its Hello is wrong.
#[tokio::test]
async fn a_client_without_the_token_gets_no_answer() {
    let token = Token::new("secret").unwrap();
    let expected = Expected {
        build_id: Some("build"),
        token: Some(&token),
        versions: range(1, 3),
    };
    for offered in ["", "secre", "secrets", "Secret", "secret ", "sécret"] {
        for (build, versions) in [("build", range(1, 3)), ("other", range(7, 8))] {
            let (outcome, answer) = admission(&hello(build, versions, offered), &expected).await;
            assert!(
                matches!(outcome, Err(Error::Unauthenticated)),
                "{offered:?}: {outcome:?}"
            );
            assert_eq!(answer, b"", "{offered:?}");
        }
    }
    let (outcome, answer) = admission(&hello("build", range(1, 3), "secret"), &expected).await;
    outcome.unwrap();
    assert_eq!(answer, accepted(3));
}

#[tokio::test]
async fn a_listener_answers_no_malformed_hello() {
    let good = hello("build", range(1, 3), "");
    let (outcome, answer) = admission(b"", &anyone()).await;
    assert!(matches!(outcome, Err(Error::Closed)), "{outcome:?}");
    assert_eq!(answer, b"");

    for cut in 1..good.len() {
        let (outcome, answer) = admission(&good[..cut], &anyone()).await;
        assert!(matches!(outcome, Err(Error::Io(_))), "{cut}: {outcome:?}");
        assert_eq!(answer, b"", "{cut}");
    }

    let trailing = frame(&[&good[4..], &[0]].concat());
    let (outcome, answer) = admission(&trailing, &anyone()).await;
    assert!(matches!(outcome, Err(Error::InvalidFrame)), "{outcome:?}");
    assert_eq!(answer, b"");

    for payload in [
        &b""[..],
        // The build ID is no UTF-8, and then longer than the payload.
        &[1, 0xFF, 1, 3, 0],
        &[9, b'b', 1, 3, 0],
        // The version doesn't fit in 32 bits.
        &[1, b'b', 0xFF, 0xFF, 0xFF, 0xFF, 0x7F, 3, 0],
    ] {
        let (outcome, answer) = admission(&frame(payload), &anyone()).await;
        assert!(
            matches!(outcome, Err(Error::Payload(_))),
            "{payload:?}: {outcome:?}"
        );
        assert_eq!(answer, b"", "{payload:?}");
    }
}

#[tokio::test]
async fn a_client_says_its_hello_and_takes_only_a_version_it_offered() {
    let said = Hello::new("b", range(2, 4), "tk");
    for version in 2..=4 {
        let (outcome, sent) = connection(&accepted(version), &said).await;
        outcome.unwrap();
        assert_eq!(sent, [0, 0, 0, 7, 1, b'b', 2, 4, 2, b't', b'k']);
    }
    for version in [0, 1, 5, u32::MAX] {
        let (outcome, _) = connection(&accepted(version), &said).await;
        let Err(Error::Unoffered { accepted, offered }) = outcome else {
            panic!("{version}: {outcome:?}");
        };
        assert_eq!((accepted, offered), (version, range(2, 4)));
    }
}

#[tokio::test]
async fn a_client_tells_a_refusal_an_end_and_a_bad_answer_apart() {
    let said = Hello::new("build", range(1, 1), "");
    let (outcome, _) = connection(&REFUSED_BUILD, &said).await;
    assert!(
        matches!(outcome, Err(Error::Refused(Refusal::Build))),
        "{outcome:?}"
    );
    let (outcome, _) = connection(b"", &said).await;
    assert!(matches!(outcome, Err(Error::Closed)), "{outcome:?}");
    let (outcome, _) = connection(&accepted(1)[..5], &said).await;
    assert!(matches!(outcome, Err(Error::Io(_))), "{outcome:?}");
    let (outcome, _) = connection(&frame(&[0, 1, 0]), &said).await;
    assert!(matches!(outcome, Err(Error::InvalidFrame)), "{outcome:?}");
    for unknown in [&[2][..], &[1, 2], &[0]] {
        let (outcome, _) = connection(&frame(unknown), &said).await;
        assert!(
            matches!(outcome, Err(Error::Payload(_))),
            "{unknown:?}: {outcome:?}"
        );
    }
}

/// The payload of a Hello with a build ID of `n` bytes, for `n` from 128 on, takes `n` and five
/// more: two for its length, two versions, and the empty token.
#[tokio::test]
async fn a_hello_of_4_kib_is_the_longest_on_either_side() {
    for (length, fits) in [(MAX_HELLO - 5, true), (MAX_HELLO - 4, false)] {
        let build = "x".repeat(length);
        let bytes = hello(&build, range(1, 1), "");
        assert_eq!(bytes.len() - 4 <= MAX_HELLO, fits);

        let (outcome, answer) = admission(&bytes, &anyone()).await;
        assert_eq!(outcome.is_ok(), fits, "{outcome:?}");
        assert_eq!(answer, if fits { accepted(1) } else { Vec::new() });
        if let Err(error) = outcome {
            assert!(matches!(error, Error::Io(_)), "{error}");
        }

        let said = Hello::new(&build, range(1, 1), "");
        let (outcome, sent) = connection(&accepted(1), &said).await;
        assert_eq!(outcome.is_ok(), fits, "{outcome:?}");
        assert_eq!(sent, if fits { bytes } else { Vec::new() });
    }
    // The build ID and the token count together, and nothing of them is sent.
    for (build, token) in [(MAX_HELLO + 1, 0), (0, MAX_HELLO + 1), (MAX_HELLO, 1)] {
        let said = Hello::new(&"b".repeat(build), range(1, 1), &"t".repeat(token));
        let (outcome, sent) = connection(&accepted(1), &said).await;
        assert!(
            matches!(&outcome, Err(Error::Io(error)) if error.kind() == ErrorKind::InvalidInput),
            "{build} and {token}: {outcome:?}"
        );
        assert_eq!(sent, b"");
    }
}

#[tokio::test]
async fn a_client_refuses_a_long_answer_at_its_length() {
    let (local, mut peer) = duplex(MAX_HELLO);
    let said = Hello::new("build", range(1, 1), "");
    let mut client = pin!(Channel::connect(Box::new(local), &said));
    assert!(poll!(&mut client).is_pending());
    // No payload follows, so only the length can end the wait.
    let length = u32::try_from(MAX_HELLO + 1).unwrap().to_be_bytes();
    peer.write_all(&length).await.unwrap();
    assert!(matches!(poll!(&mut client), Poll::Ready(Err(Error::Io(_)))));
}

/// The first message can arrive in one piece with the handshake, and its limit is the larger one.
#[tokio::test]
async fn a_long_message_behind_the_handshake_survives_admission() {
    let message = Message::Response {
        id: 8,
        payload: vec![7; MAX_HELLO],
    };
    let following = frame(&[&[1, 8], &sized(&[7; MAX_HELLO])[..]].concat());

    let (local, mut peer) = duplex(64 * 1024);
    let said = hello("build", range(1, 1), "");
    peer.write_all(&[said, following.clone()].concat())
        .await
        .unwrap();
    let mut daemon = Channel::accept(Box::new(local), &anyone()).await.unwrap();
    assert_eq!(daemon.receive().await.unwrap(), Some(message.clone()));

    let (local, mut peer) = duplex(64 * 1024);
    peer.write_all(&[accepted(1), following].concat())
        .await
        .unwrap();
    let said = Hello::new("build", range(1, 1), "");
    let mut client = Channel::connect(Box::new(local), &said).await.unwrap();
    assert_eq!(client.receive().await.unwrap(), Some(message));
}

/// Any local process may connect, so any bytes at all are messages, then the end or an error:
/// never a panic, before the handshake or after it.
#[tokio::test]
async fn any_bytes_are_messages_or_an_error() {
    let mut random = Random(9441);
    let expected = Expected {
        build_id: Some("build"),
        ..anyone()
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
    let opening = hello("build", range(1, 3), "");
    let stream = [
        opening.clone(),
        frame(&[&[0, 1], &sized(b"check")[..], &sized(&[1, 2, 3])].concat()),
        frame(&[&[4, 1, 0], &sized(b"class A {}")[..]].concat()),
        frame(&[5, 1, 0]),
    ]
    .concat();
    let mut admitted = 0;
    for round in 0..4000 {
        let mut bytes = stream.clone();
        // Half of the streams are broken only after the handshake.
        let from = if round % 2 == 0 { 0 } else { opening.len() };
        let changes = random.below(4);
        for _ in 0..changes {
            let at = from + random.below(bytes.len() - from);
            match random.below(3) {
                0 => bytes[at] = random.byte(),
                1 => bytes[at] = [0, 0x7F, 0x80, 0xFF][random.below(4)],
                _ => bytes.truncate(at + 1),
            }
        }
        let (local, mut peer) = duplex(1024);
        peer.write_all(&bytes).await.unwrap();
        peer.shutdown().await.unwrap();
        let Ok(mut channel) = Channel::accept(Box::new(local), &expected).await else {
            assert!(changes > 0 && round % 2 == 0, "{bytes:?}");
            continue;
        };
        admitted += 1;
        let mut received = Vec::new();
        while let Ok(Some(message)) = channel.receive().await {
            received.push(message);
        }
        if changes == 0 {
            assert_eq!(received, messages);
        }
    }
    assert!(admitted >= 2000, "{admitted}");
}
