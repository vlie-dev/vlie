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
