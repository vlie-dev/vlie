// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Count-aware suppression of diagnostics recorded in a baseline report.

use std::path::{Component, Path, PathBuf};

use rustc_hash::FxHashMap;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct MessageKey {
    code: String,
    message: String,
}

/// The recorded occurrences of diagnostic keys in a check report, indexed by
/// normalized project-relative file path so per-file delivery clones only the
/// entries of the file being reported.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Baseline {
    root: PathBuf,
    canonical_root: PathBuf,
    by_file: FxHashMap<PathBuf, FxHashMap<MessageKey, usize>>,
}

/// Per-file count-aware matcher returned by [`Baseline::file_matcher`].
#[derive(Clone, Debug)]
pub struct FileBaseline {
    counts: FxHashMap<MessageKey, usize>,
}

impl FileBaseline {
    /// Consumes one recorded occurrence of `(code, message)` for this file,
    /// returning whether it was suppressed.
    pub fn suppress(&mut self, code: &str, message: &str) -> bool {
        consume(&mut self.counts, code, message)
    }
}

/// Takes one occurrence of `(code, message)` off `counts`, returning whether
/// one was left.
fn consume(counts: &mut FxHashMap<MessageKey, usize>, code: &str, message: &str) -> bool {
    let key = MessageKey {
        code: code.to_owned(),
        message: stable_message(code, message),
    };
    match counts.get_mut(&key) {
        Some(count) if *count > 0 => {
            *count -= 1;
            true
        }
        _ => false,
    }
}

impl Baseline {
    /// Creates an empty baseline whose relative paths resolve against `root`
    /// (with `canonical_root` as its canonicalized alias).
    #[must_use]
    pub fn new(root: &Path, canonical_root: &Path) -> Self {
        Self {
            root: normalize_components(&native_path(root)),
            canonical_root: normalize_components(&native_path(canonical_root)),
            by_file: FxHashMap::default(),
        }
    }

    /// Records one occurrence of `(file, code, message)`.
    pub fn record(&mut self, file: &Path, code: String, message: &str) {
        let normalized = self.normalize(file);
        let key = MessageKey {
            message: stable_message(&code, message),
            code,
        };
        *self
            .by_file
            .entry(normalized)
            .or_default()
            .entry(key)
            .or_default() += 1;
    }

    /// Returns `true` when the baseline holds no recorded occurrences.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.by_file.is_empty()
    }

    /// Returns a fresh per-file matcher for `file`, or `None` when the
    /// baseline records no entries for `file`.
    #[must_use]
    pub fn file_matcher(&self, file: &Path) -> Option<FileBaseline> {
        let normalized = self.normalize(file);
        let counts = self.by_file.get(&normalized)?;
        Some(FileBaseline {
            counts: counts.clone(),
        })
    }

    fn normalize(&self, path: &Path) -> PathBuf {
        let native = native_path(path);
        let absolute = if native.is_absolute() {
            native
        } else {
            self.root.join(native)
        };
        let normalized = normalize_components(&absolute);
        normalized
            .strip_prefix(&self.root)
            .or_else(|_| normalized.strip_prefix(&self.canonical_root))
            .map(Path::to_path_buf)
            .unwrap_or(normalized)
    }

    /// Consumes one recorded occurrence of this key, returning whether it
    /// was suppressed. Call in file and position order, cloning the baseline
    /// for each independent report to start with the original counts.
    pub fn suppress(&mut self, file: &Path, code: &str, message: &str) -> bool {
        let normalized = self.normalize(file);
        self.by_file
            .get_mut(&normalized)
            .is_some_and(|counts| consume(counts, code, message))
    }
}

// These diagnostic templates carry volatile report context. The file key
// already identifies the workspace descriptor; the affected-file count and
// capture time describe the current run. Keep every other message component,
// including the missing library, processor, javac text and report labels.
// Recognize the rendered templates so reports captured before a checkout move
// and the current diagnostics go through precisely the same normalization.
fn stable_message(code: &str, message: &str) -> String {
    match code {
        "J33061" => {
            if let Some((_, rest)) = message.strip_prefix("Workspace root '").and_then(|text| {
                text.rsplit_once("' has unknown dependencies (affected file count ")
            }) && let Some((count, tail)) = rest.split_once("). ")
                && count.parse::<usize>().is_ok()
            {
                return format!("Workspace root has unknown dependencies. {tail}");
            }
        }
        "J33062" => {
            if let Some((_, tail)) = message
                .strip_prefix("Workspace '")
                .and_then(|text| text.rsplit_once("' has compilations missing "))
            {
                return format!("Workspace has compilations missing {tail}");
            }
        }
        "J33025" | "J33026" | "J33027" | "J33028" | "J33029" | "J33030" | "J33031" | "J33032"
        | "J33033" | "J33034" | "J33035" | "J33039" | "J33040" | "J33041" | "J33042" | "J33043" => {
            if let Some((prefix, rest)) =
                message.rsplit_once("reported by the build's javac at sync ")
                && let Some((_, tail)) = rest.split_once(')')
                && (tail.is_empty()
                    || tail.starts_with(" [only in ")
                    || tail == " [partial analysis]")
            {
                return format!("{prefix}reported by the build's javac){tail}");
            }
        }
        _ => {}
    }
    message.to_owned()
}

/// `path` with this platform's separator, because a report written on one
/// platform spells its files with that platform's. The root takes the same
/// form as the files below it, so a `\\` in a folder's name doesn't keep a
/// file's relative and absolute spellings apart.
fn native_path(path: &Path) -> PathBuf {
    let path = path.to_string_lossy();
    PathBuf::from(if cfg!(windows) {
        path.replace('/', "\\")
    } else {
        path.replace('\\', "/")
    })
}

// Normalize components lexically: baseline entries need not exist on disk.
fn normalize_components(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => (),
            Component::ParentDir => {
                normalized.pop();
            }
            _ => normalized.push(component),
        }
    }
    normalized
}
