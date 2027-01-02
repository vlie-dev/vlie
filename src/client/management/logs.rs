// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `vlie daemon logs`: prints the daemon's log and follows it across
//! rotations (`SPC-0755`).

use std::fs::File;
use std::io::{self, ErrorKind, Read as _, Seek as _, Write as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::daemon::{self, Control, ControlReply, LOG_KEPT};
use same_file::Handle;
use vlie_ipc::Endpoint;

use super::{ask, connect};

/// The lines `--follow` starts with when `--lines` names no number.
const FOLLOWED_LINES: usize = 10;

/// How often a follower looks for new records.
const POLL: Duration = Duration::from_millis(100);

pub(super) async fn print(
    endpoint: &Endpoint,
    follow: bool,
    lines: Option<usize>,
) -> Result<i32, String> {
    let path = running_log(endpoint).await;
    let lines = lines.or_else(|| follow.then_some(FOLLOWED_LINES));
    match show(&path, follow, lines).await {
        // A reader such as `head` that has seen enough.
        Err(e) if e.kind() != ErrorKind::BrokenPipe => {
            Err(format!("cannot read {}: {e}", path.display()))
        }
        _ => Ok(0),
    }
}

/// The running daemon's own log, which its environment may put elsewhere than
/// this client's, or else the file a daemon started from here would write.
async fn running_log(endpoint: &Endpoint) -> PathBuf {
    if let Ok(Some(mut channel)) = connect::running(endpoint).await
        && let Ok(ControlReply::Status(status)) = ask(&mut channel, &Control::Status).await
        && let Some(log) = status.log
    {
        return log.into();
    }
    daemon::log_path(endpoint)
}

async fn show(path: &Path, follow: bool, lines: Option<usize>) -> io::Result<()> {
    let mut reader = Reader::new(path);
    let text = reader.read_initial(lines)?;
    write(&text)?;
    if !reader.has_log() {
        writeln!(io::stderr(), "No daemon log at {}.", path.display())?;
    }
    if !follow {
        return Ok(());
    }
    loop {
        tokio::time::sleep(POLL).await;
        write(&reader.read_new()?)?;
    }
}

/// Reads the log across its rotations.
pub struct Reader<'a> {
    path: &'a Path,
    /// The newest file read so far, at the position read up to.
    held: Option<Handle>,
}

impl<'a> Reader<'a> {
    /// Whether the reader found a retained log generation.
    pub fn has_log(&self) -> bool {
        self.held.is_some()
    }

    /// Start a reader for the named daemon log.
    pub fn new(path: &'a Path) -> Self {
        Self { path, held: None }
    }

    /// Read all retained history or its last requested lines. A zero-line
    /// tail reads no history.
    ///
    /// # Errors
    /// Returns errors opening, locking or reading the retained logs.
    pub fn read_initial(&mut self, lines: Option<usize>) -> io::Result<Vec<u8>> {
        let Some(lines) = lines else {
            return self.read_new();
        };
        let _lock = daemon::share_log(self.path)?;
        let mut newest = None;
        let tail = read_tail(lines, |generation, operation| {
            let path = daemon::log_generation(self.path, generation);
            let Some(mut file) = identify(&path)? else {
                return Ok(false);
            };
            match operation {
                TailRead::Append(output) => {
                    file.as_file_mut().read_to_end(output)?;
                }
                TailRead::SeekEnd => {
                    file.as_file_mut().seek(io::SeekFrom::End(0))?;
                }
            }
            if newest.is_none() {
                newest = Some(file);
            }
            Ok(true)
        })?;
        if lines != 0 || newest.is_some() {
            self.held = newest;
        }
        Ok(tail)
    }

    /// What was added since the last call, oldest first. No writer rotates
    /// meanwhile, so the files are one consistent set.
    ///
    /// # Errors
    /// Returns errors locking or reading the retained logs.
    pub fn read_new(&mut self) -> io::Result<Vec<u8>> {
        let _lock = daemon::share_log(self.path)?;
        let mut text = Vec::new();
        // The generations newer than the held file: all of them when none is
        // held, or it has left the ones that are kept.
        let mut newer = LOG_KEPT;
        if let Some(held) = &mut self.held {
            for generation in 0..LOG_KEPT {
                let path = daemon::log_generation(self.path, generation);
                if identify(&path)?.is_some_and(|named| named == *held) {
                    newer = generation;
                    break;
                }
            }
            let file = held.as_file_mut();
            if file.metadata()?.len() < file.stream_position()? {
                file.rewind()?;
            }
            file.read_to_end(&mut text)?;
        }
        for generation in (0..newer).rev() {
            let path = daemon::log_generation(self.path, generation);
            if let Some(mut file) = identify(&path)? {
                file.as_file_mut().read_to_end(&mut text)?;
                self.held = Some(file);
            }
        }
        Ok(text)
    }
}

/// The file at `path`, open, or `None` when there is none.
fn identify(path: &Path) -> io::Result<Option<Handle>> {
    match File::open(path) {
        Ok(file) => Handle::from_file(file).map(Some),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn write(bytes: &[u8]) -> io::Result<()> {
    let mut out = io::stdout().lock();
    out.write_all(bytes)?;
    out.flush()
}

/// The end of `text` that holds its last `count` lines.
pub fn last_lines(text: &[u8], count: usize) -> &[u8] {
    if count == 0 {
        return &[];
    }
    let body = text.strip_suffix(b"\n").unwrap_or(text);
    let start = body
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, byte)| **byte == b'\n')
        .nth(count - 1)
        .map_or(0, |(at, _)| at + 1);
    &text[start..]
}

/// The operation the initial tail requests of a retained generation.
pub enum TailRead<'a> {
    /// Append the generation's bytes to the supplied buffer.
    Append(&'a mut Vec<u8>),
    /// Position at the generation's end without reading historical bytes.
    SeekEnd,
}

/// Reads the last `count` lines from retained generations, newest first.
/// The adapter returns whether a generation exists. Once a complete tail
/// is known, older generations need not be opened.
///
/// # Errors
/// Returns a read error from a generation needed for the requested tail.
pub fn read_tail(
    count: usize,
    mut read_generation: impl FnMut(usize, TailRead<'_>) -> io::Result<bool>,
) -> io::Result<Vec<u8>> {
    if count == 0 {
        for generation in 0..LOG_KEPT {
            if read_generation(generation, TailRead::SeekEnd)? {
                break;
            }
        }
        return Ok(Vec::new());
    }
    let mut reversed = Vec::new();
    let mut delimiters = 0;
    let mut trailing_newline = None;
    for generation in 0..LOG_KEPT {
        let start = reversed.len();
        read_generation(generation, TailRead::Append(&mut reversed))?;
        let bytes = &mut reversed[start..];
        if let Some(last) = bytes.last() {
            trailing_newline.get_or_insert(*last == b'\n');
        }
        delimiters += bytes.iter().filter(|&&byte| byte == b'\n').count();
        // Reverse each appended generation in place, then reverse the
        // entire buffer to put the generations back in stream order.
        bytes.reverse();
        let needed = count.saturating_add(usize::from(trailing_newline == Some(true)));
        if delimiters >= needed {
            break;
        }
    }
    reversed.reverse();
    let skip = reversed.len() - last_lines(&reversed, count).len();
    drop(reversed.drain(..skip));
    Ok(reversed)
}
