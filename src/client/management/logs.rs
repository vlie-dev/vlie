// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `vlie daemon logs`: prints the daemon's log and follows it across
//! rotations (`SPC-0755`).

use std::fs::File;
use std::io::{self, ErrorKind, Read as _, Seek as _, Write as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use same_file::Handle;
use vlie::daemon::{self, Control, ControlReply, LOG_KEPT};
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
    write(lines.map_or(&text[..], |lines| last_lines(&text, lines)))?;
    if reader.held.is_none() {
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
struct Reader<'a> {
    path: &'a Path,
    /// The newest file read so far, at the position read up to.
    held: Option<Handle>,
    #[cfg(test)]
    bytes_read: usize,
}

impl<'a> Reader<'a> {
    fn new(path: &'a Path) -> Self {
        Self {
            path,
            held: None,
            #[cfg(test)]
            bytes_read: 0,
        }
    }

    fn read_initial(&mut self, lines: Option<usize>) -> io::Result<Vec<u8>> {
        if lines != Some(0) {
            return self.read_new();
        }
        // A zero-line tail starts at the end of the newest existing
        // generation without reading old bytes. Hold the same rotation
        // lock as read_new so following resumes from this exact position.
        let _lock = daemon::share_log(self.path)?;
        for generation in 0..LOG_KEPT {
            let path = daemon::log_generation(self.path, generation);
            if let Some(mut file) = identify(&path)? {
                file.as_file_mut().seek(io::SeekFrom::End(0))?;
                self.held = Some(file);
                break;
            }
        }
        Ok(Vec::new())
    }

    /// What was added since the last call, oldest first. No writer rotates
    /// meanwhile, so the files are one consistent set.
    fn read_new(&mut self) -> io::Result<Vec<u8>> {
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
        #[cfg(test)]
        {
            self.bytes_read += text.len();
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
fn last_lines(text: &[u8], count: usize) -> &[u8] {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_lines_keep_their_ends() {
        for (text, count, expected) in [
            ("a\nb\nc\n", 2, "b\nc\n"),
            ("a\nb\nc", 2, "b\nc"),
            ("1\n2\n3\n4\n5\n6\n7\n", 5, "3\n4\n5\n6\n7\n"),
            ("a\nb\n", 5, "a\nb\n"),
            ("a\n\n", 1, "\n"),
            ("a\n", 0, ""),
            ("", 3, ""),
        ] {
            assert_eq!(
                last_lines(text.as_bytes(), count),
                expected.as_bytes(),
                "{count} of {text:?}"
            );
        }
    }

    /// Adds `text` to the log at `path`, after rotating it when `rotate`, as
    /// a writer does.
    fn add(path: &Path, rotate: bool, text: &str) {
        let _lock = daemon::lock_log(path).unwrap();
        if rotate {
            for older in (1..LOG_KEPT).rev() {
                let from = daemon::log_generation(path, older - 1);
                if from.exists() {
                    std::fs::rename(from, daemon::log_generation(path, older)).unwrap();
                }
            }
        }
        let mut file = File::options()
            .create(true)
            .append(true)
            .open(path)
            .unwrap();
        file.write_all(text.as_bytes()).unwrap();
    }

    /// A new file of the old one's length is another file, and several
    /// rotations between two looks lose no retained record.
    #[test]
    fn a_reader_follows_every_retained_generation() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vlied-x.log");
        let mut reader = Reader::new(&path);
        let mut read = || String::from_utf8(reader.read_new().unwrap()).unwrap();
        assert_eq!(read(), "");
        add(&path, false, "one\n");
        assert_eq!(read(), "one\n");
        add(&path, true, "two\n");
        assert_eq!(read(), "two\n");
        add(&path, false, "six\n");
        add(&path, true, "ten\n");
        add(&path, true, "end\n");
        assert_eq!(read(), "six\nten\nend\n");
        // The held file leaves the retained ones.
        for text in ["a\n", "b\n", "c\n", "d\n"] {
            add(&path, true, text);
        }
        assert_eq!(read(), "b\nc\nd\n");
    }

    #[test]
    fn zero_initial_lines_skip_history_and_follow_new_records() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vlied-x.log");
        let mut empty = Reader::new(&path);
        assert!(empty.read_initial(Some(0)).unwrap().is_empty());
        assert!(empty.held.is_none());
        add(&path, false, "old\n");
        assert_eq!(empty.read_new().unwrap(), b"old\n");
        add(&path, true, "newest\n");
        let mut reader = Reader::new(&path);
        let initial = reader.read_initial(Some(0)).unwrap();
        assert!(last_lines(&initial, 0).is_empty());
        assert_eq!(reader.bytes_read, 0);
        assert!(reader.held.is_some());
        add(&path, false, "next\n");
        add(&path, true, "rotated\n");
        assert_eq!(reader.read_new().unwrap(), b"next\nrotated\n");
    }

    #[test]
    fn a_reader_beside_a_rotating_writer_repeats_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vlied-x.log");
        let mut reader = Reader::new(&path);
        let mut text = Vec::new();
        std::thread::scope(|scope| {
            let writer = scope.spawn(|| {
                for number in 0..300 {
                    add(&path, number % 3 == 0, &format!("{number}\n"));
                }
            });
            while !writer.is_finished() {
                text.extend(reader.read_new().unwrap());
            }
        });
        text.extend(reader.read_new().unwrap());
        let numbers: Vec<u32> = String::from_utf8(text)
            .unwrap()
            .lines()
            .map(|line| line.parse().unwrap())
            .collect();
        assert!(numbers.is_sorted_by(|a, b| a < b), "{numbers:?}");
        assert_eq!(numbers.last(), Some(&299));
    }
}
