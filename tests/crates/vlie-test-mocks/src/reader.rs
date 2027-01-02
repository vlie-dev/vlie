// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::VecDeque;
use std::io::{self, Read};

/// One scripted read from a byte stream.
pub enum ReadStep {
    /// A chunk of bytes, split further if the caller's buffer is smaller.
    Bytes(Vec<u8>),
    /// A read error.
    Error(io::ErrorKind),
}

/// A reader that delivers specified chunks and errors in order, then EOF.
pub struct ScriptedReader {
    steps: VecDeque<ReadStep>,
}

impl ScriptedReader {
    /// Create a reader from the given sequence of read outcomes.
    pub fn new(steps: impl IntoIterator<Item = ReadStep>) -> Self {
        Self {
            steps: steps.into_iter().collect(),
        }
    }
}

impl Read for ScriptedReader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        while let Some(step) = self.steps.pop_front() {
            match step {
                ReadStep::Error(kind) => return Err(kind.into()),
                ReadStep::Bytes(mut bytes) if !bytes.is_empty() => {
                    let count = buffer.len().min(bytes.len());
                    buffer[..count].copy_from_slice(&bytes[..count]);
                    if count < bytes.len() {
                        self.steps
                            .push_front(ReadStep::Bytes(bytes.split_off(count)));
                    }
                    return Ok(count);
                }
                ReadStep::Bytes(_) => {}
            }
        }
        Ok(0)
    }
}
