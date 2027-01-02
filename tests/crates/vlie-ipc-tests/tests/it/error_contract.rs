// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What an error of a connection tells a client that looks for a daemon.

use std::io::{self, ErrorKind};

use vlie_ipc::{Error, Refusal};

use super::wire_fixture::range;

/// A client starts a daemon only where none answers. Any other failure means one is there, or
/// that a new one would fail alike.
#[test]
fn only_an_endpoint_without_a_daemon_is_unserved() {
    for kind in [
        ErrorKind::NotFound,
        ErrorKind::ConnectionRefused,
        ErrorKind::ConnectionReset,
        ErrorKind::BrokenPipe,
    ] {
        assert!(Error::Io(kind.into()).is_unserved(), "{kind:?}");
        // The same failure while the peer is verified is a daemon nobody vouches for.
        assert!(!Error::Peer(kind.into()).is_unserved(), "{kind:?}");
    }
    assert!(Error::Closed.is_unserved());

    for served in [
        Error::Io(ErrorKind::PermissionDenied.into()),
        Error::Io(ErrorKind::InvalidInput.into()),
        Error::Io(io::Error::other("bytes remaining on stream")),
        Error::Payload(postcard::Error::DeserializeUnexpectedEnd),
        Error::InvalidFrame,
        Error::Timeout,
        Error::Refused(Refusal::Build),
        Error::Incompatible {
            client: range(1, 1),
            daemon: range(2, 2),
        },
        Error::Unoffered {
            accepted: 3,
            offered: range(1, 2),
        },
        Error::Unauthenticated,
        Error::NoToken,
    ] {
        assert!(!served.is_unserved(), "{served}");
    }
}
