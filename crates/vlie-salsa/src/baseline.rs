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
        let key = MessageKey {
            code: code.to_owned(),
            message: stable_message(code, message),
        };
        let Some(count) = self.counts.get_mut(&key) else {
            return false;
        };
        if *count == 0 {
            return false;
        }
        *count -= 1;
        true
    }
}

impl Baseline {
    /// Creates an empty baseline whose relative paths resolve against `root`
    /// (with `canonical_root` as its canonicalized alias).
    #[must_use]
    pub fn new(root: &Path, canonical_root: &Path) -> Self {
        Self {
            root: normalize_absolute(root),
            canonical_root: normalize_absolute(canonical_root),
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
        let path = path.to_string_lossy();
        let native = if cfg!(windows) {
            PathBuf::from(path.replace('/', "\\"))
        } else {
            PathBuf::from(path.replace('\\', "/"))
        };
        let absolute = if native.is_absolute() {
            native
        } else {
            self.root.join(native)
        };
        let normalized = normalize_absolute(&absolute);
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
        let Some(entries) = self.by_file.get_mut(&normalized) else {
            return false;
        };
        let key = MessageKey {
            code: code.to_owned(),
            message: stable_message(code, message),
        };
        let Some(count) = entries.get_mut(&key) else {
            return false;
        };
        if *count == 0 {
            return false;
        }
        *count -= 1;
        true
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

// Normalize components lexically: baseline entries need not exist on disk.
fn normalize_absolute(path: &Path) -> PathBuf {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn baseline_counts_normalize_paths_and_stabilize_volatile_messages() {
        let root = Path::new("/workspace/project");
        let canonical = Path::new("/real/workspace/project");
        let mut baseline = Baseline::new(root, canonical);
        assert!(baseline.is_empty());

        baseline.record(
            Path::new("src/./sub/../A.java"),
            "J03001".to_string(),
            "unused import",
        );
        baseline.record(
            Path::new("/real/workspace/project/src/A.java"),
            "J03001".to_string(),
            "unused import",
        );
        baseline.record(
            Path::new("/workspace/project/pom.xml"),
            "J33061".to_string(),
            "Workspace root '/old/checkout' has unknown dependencies (affected file count 12). Run sync.",
        );
        baseline.record(
            Path::new("/workspace/project/pom.xml"),
            "J33062".to_string(),
            "Workspace '/old/checkout' has compilations missing a compiler JDK",
        );
        baseline.record(
            Path::new("/workspace/project/src/A.java"),
            "J33025".to_string(),
            "processor error (reported by the build's javac at sync 2026-01-01T00:00:00Z) [partial analysis]",
        );
        assert!(!baseline.is_empty());

        // Per-file matcher clones counts independently without mutating Baseline.
        let mut matcher = baseline
            .file_matcher(Path::new("/workspace/project/src/A.java"))
            .expect("entries recorded for src/A.java");
        assert!(matcher.suppress("J03001", "unused import"));
        assert!(matcher.suppress("J03001", "unused import"));
        assert!(!matcher.suppress("J03001", "unused import"));
        assert!(matcher.suppress(
            "J33025",
            "processor error (reported by the build's javac at sync 2026-12-29T18:00:00Z) [partial analysis]",
        ));
        assert!(
            baseline
                .file_matcher(Path::new("src/Missing.java"))
                .is_none()
        );

        // Direct suppress on Baseline normalizes canonical root and volatile templates.
        assert!(baseline.suppress(
            Path::new("/real/workspace/project/pom.xml"),
            "J33061",
            "Workspace root '/new/checkout' has unknown dependencies (affected file count 99). Run sync.",
        ));
        assert!(!baseline.suppress(
            Path::new("/real/workspace/project/pom.xml"),
            "J33061",
            "Workspace root '/new/checkout' has unknown dependencies (affected file count 99). Run sync.",
        ));
        assert!(baseline.suppress(
            Path::new("pom.xml"),
            "J33062",
            "Workspace '/new/checkout' has compilations missing a compiler JDK",
        ));
        assert!(!baseline.suppress(Path::new("src/Unknown.java"), "J03001", "unused import"));
    }
}
