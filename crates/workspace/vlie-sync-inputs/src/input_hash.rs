// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The content hash of one build input, streamed in bounded memory, and how
//! it differs from an earlier one (REQ-1132).

use std::io::{self, Read};
use std::path::Path;

use xxhash_rust::xxh3::Xxh3;

use vlie_project_model::regular_file::{self, Opened};

/// How much of a build input is held in memory at a time.
const HASH_BUFFER_BYTES: usize = 8_192;

/// A build input as one read finds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BuildInput {
    /// A regular file, with the 64-bit xxHash3 of its raw bytes as 16 hex
    /// digits.
    Regular(String),
    /// No file is there.
    Missing,
    /// A directory, FIFO, socket or device is there. It is not read.
    NotRegular,
    /// Something is there that can't be opened or read to its end.
    Unreadable,
}

/// How a build input differs from the digest recorded for it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum InputChange {
    /// The file has the recorded content, or is missing as before.
    Unchanged,
    /// A file is there and none was recorded.
    Created,
    /// The file has other content than recorded.
    Changed,
    /// The recorded file is gone.
    Deleted,
    /// The path can't be read, so its content is unknown.
    Unreadable,
    /// The path names something other than a regular file.
    NotRegular,
}

impl BuildInput {
    /// Compare with `recorded`, the digest of an earlier
    /// [`Regular`](Self::Regular) read, `None` where there was none.
    #[must_use]
    pub fn change_since(&self, recorded: Option<&str>) -> InputChange {
        match (self, recorded) {
            (Self::Regular(_), None) => InputChange::Created,
            (Self::Regular(digest), Some(recorded)) if digest == recorded => InputChange::Unchanged,
            (Self::Regular(_), Some(_)) => InputChange::Changed,
            (Self::Missing, None) => InputChange::Unchanged,
            (Self::Missing, Some(_)) => InputChange::Deleted,
            (Self::NotRegular, _) => InputChange::NotRegular,
            (Self::Unreadable, _) => InputChange::Unreadable,
        }
    }
}

/// Read the build input at `path`, following links. It never waits on a
/// special file.
#[must_use]
pub fn hash_build_input(path: &Path) -> BuildInput {
    let read = regular_file::open(path).and_then(|opened| match opened {
        Opened::Regular(file) => digest(file).map(BuildInput::Regular),
        Opened::Special => Ok(BuildInput::NotRegular),
    });
    read.unwrap_or_else(|error| match error.kind() {
        // A file in the place of a parent directory leaves no file here.
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => BuildInput::Missing,
        _ => BuildInput::Unreadable,
    })
}

fn digest(mut reader: impl Read) -> io::Result<String> {
    let mut buffer = [0u8; HASH_BUFFER_BYTES];
    let mut hasher = Xxh3::new();
    loop {
        match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => hasher.update(&buffer[..read]),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(format!("{:016x}", hasher.digest()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Records how much each read asks for.
    struct Measured {
        left: usize,
        largest_request: usize,
    }

    impl Read for Measured {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            self.largest_request = self.largest_request.max(buffer.len());
            let read = self.left.min(buffer.len());
            buffer[..read].fill(b'a');
            self.left -= read;
            Ok(read)
        }
    }

    #[test]
    fn a_large_input_is_hashed_through_a_bounded_buffer() {
        let size = 4 * 1024 * 1024 + 1;
        let mut input = Measured {
            left: size,
            largest_request: 0,
        };
        let streamed = digest(&mut input).unwrap();
        assert_eq!(input.left, 0);
        assert_eq!(input.largest_request, HASH_BUFFER_BYTES);
        let whole = xxhash_rust::xxh3::xxh3_64(&vec![b'a'; size]);
        assert_eq!(streamed, format!("{whole:016x}"));
    }
}
