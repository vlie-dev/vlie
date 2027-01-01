// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Pipes between the daemon's runtime and whatever runs a call. Each is made
//! before the call starts, so one that can't be made keeps the call from
//! starting rather than ending it halfway.

use std::io::{self, PipeReader, PipeWriter};

use tokio::io::{AsyncRead, AsyncWrite};

/// The daemon's end of a call's standard input.
pub type Input = Box<dyn AsyncWrite + Send + Unpin>;

/// The daemon's end of one of a call's output streams.
pub type Output = Box<dyn AsyncRead + Send + Unpin>;

/// A pipe the daemon writes to and the call reads.
///
/// # Errors
/// Returns a pipe creation or runtime registration error.
pub fn input() -> io::Result<(Input, PipeReader)> {
    let (reader, writer) = io::pipe()?;
    #[cfg(unix)]
    let writer = tokio::net::unix::pipe::Sender::from_owned_fd(writer.into())?;
    // The runtime uses an anonymous pipe on a blocking thread.
    #[cfg(windows)]
    let writer = tokio::fs::File::from_std(std::os::windows::io::OwnedHandle::from(writer).into());
    Ok((Box::new(writer), reader))
}

/// A pipe the call writes to and the daemon reads.
///
/// # Errors
/// Returns a pipe creation or runtime registration error.
pub fn output() -> io::Result<(Output, PipeWriter)> {
    let (reader, writer) = io::pipe()?;
    #[cfg(unix)]
    let reader = tokio::net::unix::pipe::Receiver::from_owned_fd(reader.into())?;
    #[cfg(windows)]
    let reader = tokio::fs::File::from_std(std::os::windows::io::OwnedHandle::from(reader).into());
    Ok((Box::new(reader), writer))
}
