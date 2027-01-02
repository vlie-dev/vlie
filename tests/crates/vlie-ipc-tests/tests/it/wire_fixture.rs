// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The wire layout written by hand, as `SPC-0755` states it, and peers that speak it in memory.
//! Nothing here uses the codec of the crate, so a change of the layout fails these tests.

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _, duplex};
use vlie_ipc::wire::{Expected, Hello};
use vlie_ipc::{Channel, Error, VersionRange};

/// The limit of a frame before admission.
pub(super) const MAX_HELLO: usize = 4 * 1024;

/// The limit of a frame after admission.
pub(super) const MAX_FRAME: usize = 8 * 1024 * 1024;

/// The answer to a client of another build.
pub(super) const REFUSED_BUILD: [u8; 6] = [0, 0, 0, 2, 1, 0];

pub(super) fn range(min: u32, max: u32) -> VersionRange {
    VersionRange { min, max }
}

/// A number, seven bits a byte from the lowest, each but the last with its top bit set.
pub(super) fn varint(mut value: u64) -> Vec<u8> {
    let mut bytes = Vec::new();
    while value > 0x7F {
        bytes.push(u8::try_from(value & 0x7F).unwrap() | 0x80);
        value >>= 7;
    }
    bytes.push(u8::try_from(value).unwrap());
    bytes
}

/// A text or a list of bytes: its length, then its bytes.
pub(super) fn sized(bytes: &[u8]) -> Vec<u8> {
    [&varint(bytes.len() as u64)[..], bytes].concat()
}

/// A payload behind its length in four bytes, the highest first.
pub(super) fn frame(payload: &[u8]) -> Vec<u8> {
    let length = u32::try_from(payload.len()).unwrap().to_be_bytes();
    [&length[..], payload].concat()
}

pub(super) fn hello(build_id: &str, versions: VersionRange, token: &str) -> Vec<u8> {
    let payload = [
        sized(build_id.as_bytes()),
        varint(versions.min.into()),
        varint(versions.max.into()),
        sized(token.as_bytes()),
    ];
    frame(&payload.concat())
}

pub(super) fn accepted(version: u32) -> Vec<u8> {
    frame(&[&[0], &varint(version.into())[..]].concat())
}

pub(super) fn refused_protocol(versions: VersionRange) -> Vec<u8> {
    let bounds = [varint(versions.min.into()), varint(versions.max.into())].concat();
    frame(&[&[1, 1], &bounds[..]].concat())
}

/// What a listener decides about a client that sends `bytes` and ends, and all it answers.
pub(super) async fn admission(
    bytes: &[u8],
    expected: &Expected<'_>,
) -> (Result<(), Error>, Vec<u8>) {
    let (local, mut peer) = duplex(64 * 1024);
    peer.write_all(bytes).await.unwrap();
    peer.shutdown().await.unwrap();
    let outcome = Channel::accept(Box::new(local), expected).await.map(drop);
    let mut answer = Vec::new();
    peer.read_to_end(&mut answer).await.unwrap();
    (outcome, answer)
}

/// What a client that says `hello` makes of a daemon that answers `bytes` and ends, and all the
/// client sends.
pub(super) async fn connection(bytes: &[u8], hello: &Hello) -> (Result<(), Error>, Vec<u8>) {
    let (local, mut peer) = duplex(64 * 1024);
    peer.write_all(bytes).await.unwrap();
    peer.shutdown().await.unwrap();
    let outcome = Channel::connect(Box::new(local), hello).await.map(drop);
    let mut sent = Vec::new();
    peer.read_to_end(&mut sent).await.unwrap();
    (outcome, sent)
}

/// A channel of a client and one of a daemon over `capacity` bytes of memory.
pub(super) async fn channels(capacity: usize) -> (Channel, Channel) {
    let (near, far) = duplex(capacity);
    let hello = Hello::new("build", range(1, 1), "");
    let expected = Expected {
        build_id: Some("build"),
        token: None,
        versions: range(1, 1),
    };
    let (client, daemon) = tokio::join!(
        Channel::connect(Box::new(near), &hello),
        Channel::accept(Box::new(far), &expected),
    );
    (client.unwrap(), daemon.unwrap())
}

/// A generator whose seed a failing test names, so that the failure repeats.
pub(super) struct Random(pub(super) u64);

impl Random {
    /// A number below `end`, which is positive.
    pub(super) fn below(&mut self, end: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(self.0 >> 33).unwrap() % end
    }

    pub(super) fn byte(&mut self) -> u8 {
        u8::try_from(self.below(256)).unwrap()
    }

    pub(super) fn bytes(&mut self, below: usize) -> Vec<u8> {
        (0..self.below(below)).map(|_| self.byte()).collect()
    }

    pub(super) fn pick<'a, T: ?Sized>(&mut self, choices: &[&'a T]) -> &'a T {
        choices[self.below(choices.len())]
    }
}
