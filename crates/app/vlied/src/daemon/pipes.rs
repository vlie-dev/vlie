// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Pipes between the daemon's runtime and whatever runs a call. Each is made
//! before the call starts, so one that can't be made keeps the call from
//! starting rather than ending it halfway.

use std::io::{self, PipeReader, PipeWriter};

use tokio::io::{AsyncRead, AsyncWrite};

/// The daemon's end of a call's standard input.
pub(super) type Input = Box<dyn AsyncWrite + Send + Unpin>;

/// The daemon's end of one of a call's output streams.
pub(super) type Output = Box<dyn AsyncRead + Send + Unpin>;

/// A pipe the daemon writes to and the call reads.
pub(super) fn input() -> io::Result<(Input, PipeReader)> {
    let (reader, writer) = io::pipe()?;
    #[cfg(unix)]
    let writer = tokio::net::unix::pipe::Sender::from_owned_fd(writer.into())?;
    // The runtime uses an anonymous pipe on a blocking thread.
    #[cfg(windows)]
    let writer = tokio::fs::File::from_std(std::os::windows::io::OwnedHandle::from(writer).into());
    Ok((Box::new(writer), reader))
}

/// A pipe the call writes to and the daemon reads.
pub(super) fn output() -> io::Result<(Output, PipeWriter)> {
    let (reader, writer) = io::pipe()?;
    #[cfg(unix)]
    let reader = tokio::net::unix::pipe::Receiver::from_owned_fd(reader.into())?;
    #[cfg(windows)]
    let reader = tokio::fs::File::from_std(std::os::windows::io::OwnedHandle::from(reader).into());
    Ok((Box::new(reader), writer))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read as _, Write as _};
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    #[tokio::test]
    async fn pipes_transfer_binary_data_and_end_at_eof() {
        let (mut output, mut writer) = output().unwrap();
        let payload = [0, 1, 255, 10];
        writer.write_all(&payload).unwrap();
        drop(writer);
        let mut received = Vec::new();
        output.read_to_end(&mut received).await.unwrap();
        assert_eq!(received, payload);

        let (mut input, mut reader) = input().unwrap();
        input.write_all(&payload).await.unwrap();
        input.flush().await.unwrap();
        drop(input);
        received.clear();
        reader.read_to_end(&mut received).unwrap();
        assert_eq!(received, payload);
    }
}
