// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The log files a daemon keeps in its run directory: `<name>.log`, which it
//! writes, and the older `<name>.log.1` and `<name>.log.2`.

use std::cmp::Reverse;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// How often the files being written in `directory` hold `text`, each counted
/// by itself.
pub(crate) fn count(directory: &Path, text: &str) -> usize {
    files(directory)
        .into_iter()
        .filter(|(_, generation)| *generation == 0)
        .filter_map(|(path, _)| std::fs::read(path).ok())
        .map(|bytes| String::from_utf8_lossy(&bytes).matches(text).count())
        .sum()
}

/// Every log file in `directory` under a line with its path, the oldest
/// records first. Bytes that aren't UTF-8 are replaced, because a dying
/// process writes what it likes.
pub(crate) fn dump(directory: &Path) -> String {
    let files = files(directory);
    if files.is_empty() {
        return format!("no daemon log in {}\n", directory.display());
    }
    let mut dump = String::new();
    for (path, _) in files {
        // Writing to a string can't fail.
        let _ = writeln!(dump, "--- {}", path.display());
        match std::fs::read(&path) {
            Ok(bytes) => dump.push_str(&String::from_utf8_lossy(&bytes)),
            Err(e) => {
                let _ = write!(dump, "can't be read: {e}");
            }
        }
        if !dump.ends_with('\n') {
            dump.push('\n');
        }
    }
    dump
}

/// The log files in `directory` with their generations, `0` for the one being
/// written, each log's oldest first.
fn files(directory: &Path) -> Vec<(PathBuf, u32)> {
    let mut files: Vec<_> = std::fs::read_dir(directory)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|file| file.path())
        .filter_map(|path| generation(&path).map(|generation| (path, generation)))
        .collect();
    files.sort_by_cached_key(|(path, generation)| {
        let log = match generation {
            0 => path.clone(),
            _ => path.with_extension(""),
        };
        (log, Reverse(*generation))
    });
    files
}

/// Which generation of a log `path` names, if it names one. The lock beside a
/// log, `<name>.log.writers`, is none.
fn generation(path: &Path) -> Option<u32> {
    let extension = path.extension()?;
    if extension == "log" {
        return Some(0);
    }
    let rotated = Path::new(path.file_stem()?).extension()? == "log";
    rotated
        .then(|| extension.to_str()?.parse::<u32>().ok().filter(|&n| n > 0))
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn directory(files: &[(&str, &[u8])]) -> tempfile::TempDir {
        let directory = tempfile::tempdir().unwrap();
        for (name, bytes) in files {
            std::fs::write(directory.path().join(name), bytes).unwrap();
        }
        directory
    }

    #[test]
    fn a_dump_holds_every_generation_and_any_bytes() {
        let logs = directory(&[
            ("vlied-a.log", b"newest \xff bytes"),
            ("vlied-a.log.1", b"older\n"),
            ("vlied-a.log.2", b"oldest\n"),
            ("vlied-a.log.writers", b"a lock"),
            ("vlied-a.sock", b"a socket"),
            ("vlied-b.log", b""),
        ]);
        let path = |name: &str| logs.path().join(name).display().to_string();
        assert_eq!(
            dump(logs.path()),
            format!(
                "--- {}\noldest\n--- {}\nolder\n--- {}\nnewest \u{fffd} bytes\n--- {}\n",
                path("vlied-a.log.2"),
                path("vlied-a.log.1"),
                path("vlied-a.log"),
                path("vlied-b.log"),
            )
        );
    }

    #[test]
    fn a_dump_says_that_there_is_no_log() {
        let empty = directory(&[("vlied-a.sock", b"")]);
        for directory in [empty.path().to_path_buf(), empty.path().join("missing")] {
            let expected = format!("no daemon log in {}\n", directory.display());
            assert_eq!(dump(&directory), expected);
        }
    }

    #[test]
    fn a_count_takes_each_current_file_by_itself() {
        let logs = directory(&[
            ("vlied-a.log", b"runs runs \xff ru"),
            ("vlied-b.log", b"ns runs"),
            ("vlied-a.log.0", b"runs"),
            ("vlied-a.log.1", b"runs"),
        ]);
        assert_eq!(count(logs.path(), "runs"), 3);
        assert_eq!(count(&logs.path().join("missing"), ""), 0);
    }
}
