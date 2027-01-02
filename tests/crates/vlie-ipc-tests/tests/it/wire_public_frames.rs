// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Messages after admission: their bytes, their limits and both directions of a channel.

use std::io::ErrorKind;
use std::pin::pin;
use std::task::Poll;

use futures_util::poll;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _, DuplexStream, duplex};
use vlie_ipc::wire::Hello;
use vlie_ipc::{Channel, Error, Message, StreamKind};

use super::wire_fixture::{
    MAX_FRAME, Random, accepted, channels, frame, hello, range, sized, varint,
};

/// An admitted client, and the raw stream of its daemon after the handshake.
async fn admitted() -> (Channel, DuplexStream) {
    let (local, mut daemon) = duplex(64 * 1024);
    daemon.write_all(&accepted(1)).await.unwrap();
    let said = Hello::new("b", range(1, 1), "");
    let client = Channel::connect(Box::new(local), &said).await.unwrap();
    let mut opening = vec![0; hello("b", range(1, 1), "").len()];
    daemon.read_exact(&mut opening).await.unwrap();
    (client, daemon)
}

/// Each message with its payload, written by hand: its place in the list of messages, the ID of
/// the request, and its own fields.
fn samples() -> Vec<(Message, Vec<u8>)> {
    let bytes = vec![0, 128, 255];
    vec![
        (
            Message::Request {
                id: 300,
                method: "ab".into(),
                payload: bytes.clone(),
            },
            vec![0, 0xAC, 2, 2, b'a', b'b', 3, 0, 128, 255],
        ),
        (
            Message::Response {
                id: 0,
                payload: Vec::new(),
            },
            vec![1, 0, 0],
        ),
        (Message::Cancel { id: 8 }, vec![2, 8]),
        (
            Message::Cancel { id: u64::MAX },
            [vec![2], vec![0xFF; 9], vec![1]].concat(),
        ),
        (
            Message::Progress {
                id: 8,
                payload: vec![50],
            },
            vec![3, 8, 1, 50],
        ),
        (
            Message::Stream {
                id: 8,
                kind: StreamKind::Stdin,
                bytes: bytes.clone(),
            },
            vec![4, 8, 0, 3, 0, 128, 255],
        ),
        (
            Message::Stream {
                id: 8,
                kind: StreamKind::Stdout,
                bytes,
            },
            vec![4, 8, 1, 3, 0, 128, 255],
        ),
        (
            Message::StreamEnd {
                id: 8,
                kind: StreamKind::Stderr,
            },
            vec![5, 8, 2],
        ),
    ]
}

#[tokio::test]
async fn each_message_has_its_layout_behind_a_big_endian_length() {
    let (mut client, mut daemon) = admitted().await;
    for (message, payload) in samples() {
        client.send(&message).await.unwrap();
        let mut sent = vec![0; payload.len() + 4];
        daemon.read_exact(&mut sent).await.unwrap();
        assert_eq!(sent, frame(&payload), "{message:?}");

        daemon.write_all(&frame(&payload)).await.unwrap();
        assert_eq!(client.receive().await.unwrap(), Some(message));
    }
    client.send(&Message::Cancel { id: 8 }).await.unwrap();
    let mut sent = [0; 6];
    daemon.read_exact(&mut sent).await.unwrap();
    assert_eq!(sent, [0, 0, 0, 2, 2, 8]);
}

/// A peer that stops right behind a length has left inside a frame too, whether the length came
/// alone or at the end of another message.
#[tokio::test]
async fn a_channel_ends_at_a_frame_boundary_and_fails_inside_a_frame() {
    let whole = frame(&[2, 8]);
    let stream = whole.repeat(2);
    for cut in 0..=stream.len() {
        let (mut client, mut daemon) = admitted().await;
        daemon.write_all(&stream[..cut]).await.unwrap();
        daemon.shutdown().await.unwrap();
        for _ in 0..cut / whole.len() {
            let message = client.receive().await.unwrap();
            assert_eq!(message, Some(Message::Cancel { id: 8 }), "{cut}");
        }
        let end = client.receive().await;
        if cut % whole.len() == 0 {
            assert_eq!(end.unwrap(), None, "{cut}");
        } else {
            assert!(
                matches!(&end, Err(Error::Io(e)) if e.kind() == ErrorKind::UnexpectedEof),
                "{cut}: {end:?}"
            );
        }
    }
}

#[tokio::test]
async fn a_payload_is_one_whole_message() {
    for payload in [
        &b""[..],
        // No such message, no such stream, a field missing, and a method that is no UTF-8.
        &[6, 8],
        &[5, 8, 3],
        &[1, 8],
        &[0, 8, 1, 0xFF, 0],
    ] {
        let (mut client, mut daemon) = admitted().await;
        daemon.write_all(&frame(payload)).await.unwrap();
        let received = client.receive().await;
        assert!(
            matches!(received, Err(Error::Payload(_))),
            "{payload:?}: {received:?}"
        );
    }
    let (mut client, mut daemon) = admitted().await;
    daemon.write_all(&frame(&[2, 8, 0])).await.unwrap();
    let received = client.receive().await;
    assert!(matches!(received, Err(Error::InvalidFrame)), "{received:?}");
}

#[tokio::test]
async fn a_frame_past_8_mib_fails_at_its_length() {
    let length = |bytes: usize| u32::try_from(bytes).unwrap().to_be_bytes();
    let (mut client, mut daemon) = admitted().await;
    daemon.write_all(&length(MAX_FRAME + 1)).await.unwrap();
    let received = poll!(pin!(client.receive()));
    assert!(
        matches!(received, Poll::Ready(Err(Error::Io(_)))),
        "{received:?}"
    );

    let (mut client, mut daemon) = admitted().await;
    daemon.write_all(&length(MAX_FRAME)).await.unwrap();
    assert!(poll!(pin!(client.receive())).is_pending());
}

/// A response takes six bytes beside its payload: the message, the ID, and four for the length.
#[tokio::test]
async fn a_message_of_8_mib_is_the_longest_sent() {
    let response = |length: usize| Message::Response {
        id: 1,
        payload: vec![0; length],
    };
    let longest = MAX_FRAME - 6;
    assert_eq!(varint(longest as u64).len(), 4);
    // Room for both, so that sending the second can't wait for a reader.
    let (mut client, mut daemon) = channels(3 * MAX_FRAME).await;
    client.send(&response(longest)).await.unwrap();
    let error = client.send(&response(longest + 1)).await.unwrap_err();
    assert!(
        matches!(&error, Error::Io(error) if error.kind() == ErrorKind::InvalidInput),
        "{error}"
    );
    // The refused message leaves no part of it on the wire.
    client.send(&Message::Cancel { id: 2 }).await.unwrap();
    assert_eq!(daemon.receive().await.unwrap(), Some(response(longest)));
    assert_eq!(
        daemon.receive().await.unwrap(),
        Some(Message::Cancel { id: 2 })
    );
}

/// The halves are driven at once: each side sends more than the transport holds before either
/// reads, which a channel that can't do both would never finish.
#[tokio::test]
async fn both_directions_of_a_split_channel_run_at_once() {
    let (client, daemon) = channels(64).await;
    let chunk = |id: u64| Message::Progress {
        id,
        payload: vec![1; 100],
    };
    let ends = [client, daemon].map(|channel| async move {
        let (mut sender, mut receiver) = channel.split();
        let send = async move {
            for id in 0..20 {
                sender.send(&chunk(id)).await.unwrap();
            }
            sender
        };
        let receive = async {
            for id in 0..20 {
                assert_eq!(receiver.receive().await.unwrap(), Some(chunk(id)));
            }
            receiver
        };
        tokio::join!(send, receive)
    });
    let [client, daemon] = ends;
    let (client, (sender, mut receiver)) = tokio::join!(client, daemon);
    drop(client);
    assert_eq!(receiver.receive().await.unwrap(), None);
    drop(sender);
}

#[tokio::test]
async fn sending_to_a_peer_that_left_fails_as_unserved() {
    let (client, daemon) = channels(64).await;
    drop(daemon);
    let (mut sender, mut receiver) = client.split();
    let error = sender.send(&Message::Cancel { id: 1 }).await.unwrap_err();
    assert!(error.is_unserved(), "{error}");
    assert_eq!(receiver.receive().await.unwrap(), None);
}

/// However the transport splits them, messages arrive whole and in order.
#[tokio::test]
async fn any_messages_cross_a_transport_of_any_size_in_order() {
    let mut random = Random(755);
    for round in 0..200 {
        let capacity = 1 + random.below(40);
        let messages: Vec<Message> = (0..random.below(12))
            .map(|_| {
                let id = random.below(1 << 20) as u64;
                let kind =
                    *random.pick(&[&StreamKind::Stdin, &StreamKind::Stdout, &StreamKind::Stderr]);
                match random.below(6) {
                    0 => Message::Request {
                        id,
                        method: random.pick(&["", "check", "é\0\u{1F600}"]).to_owned(),
                        payload: random.bytes(50),
                    },
                    1 => Message::Response {
                        id,
                        payload: random.bytes(300),
                    },
                    2 => Message::Cancel { id },
                    3 => Message::Progress {
                        id,
                        payload: random.bytes(50),
                    },
                    4 => Message::Stream {
                        id,
                        kind,
                        bytes: random.bytes(200),
                    },
                    _ => Message::StreamEnd { id, kind },
                }
            })
            .collect();
        let (mut client, mut daemon) = channels(capacity).await;
        let send = async {
            for message in &messages {
                client.send(message).await.unwrap();
            }
            drop(client);
        };
        let receive = async {
            let mut received = Vec::new();
            while let Some(message) = daemon.receive().await.unwrap() {
                received.push(message);
            }
            received
        };
        let ((), received) = tokio::join!(send, receive);
        assert_eq!(received, messages, "round {round}, {capacity} bytes");
    }
}

/// The payload of a list of bytes is the list, however long its length is written.
#[tokio::test]
async fn a_length_of_several_bytes_is_read_whole() {
    for length in [127, 128, 16_383, 16_384] {
        let (mut client, mut daemon) = admitted().await;
        let bytes = vec![9; length];
        let payload = [&[3, 8], &sized(&bytes)[..]].concat();
        daemon.write_all(&frame(&payload)).await.unwrap();
        let expected = Message::Progress {
            id: 8,
            payload: bytes,
        };
        assert!(
            client.receive().await.unwrap() == Some(expected),
            "{length}"
        );
    }
}
