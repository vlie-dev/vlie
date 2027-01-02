// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the crate's root gives the others.

use vlie_lsp_protocol::transport::FrameError;
use vlie_lsp_protocol::{ServerError, panic_message};

/// The text of a panic is what `panic!` was given, in either form it takes, and what Salsa says of
/// a cancellation. Any other payload has none, and is still a panic.
#[test]
fn a_panic_is_told_by_its_text() {
    let literal = std::panic::catch_unwind(|| panic!("literal")).unwrap_err();
    assert_eq!(panic_message(&*literal), "literal");
    let number = 7;
    let formatted = std::panic::catch_unwind(|| panic!("number {number}")).unwrap_err();
    assert_eq!(panic_message(&*formatted), "number 7");
    for cancelled in [
        salsa::Cancelled::PendingWrite,
        salsa::Cancelled::PropagatedPanic,
    ] {
        let text = cancelled.to_string();
        assert_eq!(panic_message(&cancelled), text);
    }
    let other = panic_message(&7);
    assert!(!other.is_empty());
    assert_ne!(other, panic_message(&""));
}

/// The error that stopped the server keeps its cause in its text, which is all a user sees.
#[test]
fn the_error_that_stopped_the_server_names_its_cause() {
    let io = || std::io::Error::other("the disk is gone");
    for (error, cause) in [
        (ServerError::from(io()), io().to_string()),
        (
            ServerError::from(async_lsp::Error::Eof),
            async_lsp::Error::Eof.to_string(),
        ),
        (
            ServerError::from(FrameError::InvalidLength),
            FrameError::InvalidLength.to_string(),
        ),
    ] {
        assert!(error.to_string().ends_with(&cause), "{error}");
    }
}
