// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Count-aware suppression of diagnostics recorded in a JSON-lines report.

use std::io::{self, BufRead, BufReader};
use std::path::{Component, Path, PathBuf};

use rustc_hash::FxHashMap;
use serde::Deserialize;

#[derive(Clone, Debug, PartialEq, Eq, Hash, Deserialize)]
struct Entry {
    file: PathBuf,
    code: String,
    message: String,
}

/// The recorded occurrences of diagnostic keys in a check report.
#[derive(Clone, Debug)]
pub struct Baseline {
    root: PathBuf,
    canonical_root: PathBuf,
    counts: FxHashMap<Entry, usize>,
}

impl Baseline {
    /// Reads a JSON-lines report, interpreting paths relative to `project_root`.
    ///
    /// # Errors
    /// Returns an error naming the report and line for malformed records, or
    /// the report path for an I/O failure.
    pub fn read(path: &Path, project_root: &Path) -> io::Result<Self> {
        let result = (|| {
            vlie_common::filesystem::check_read(path)?;
            Self::parse(BufReader::new(std::fs::File::open(path)?), project_root)
        })();
        result.map_err(|error| {
            io::Error::new(
                error.kind(),
                format!("baseline {}: {error}", path.display()),
            )
        })
    }

    fn parse(reader: impl BufRead, project_root: &Path) -> io::Result<Self> {
        let mut baseline = Self {
            root: normalize_absolute(&std::path::absolute(project_root)?),
            canonical_root: normalize_absolute(&vlie_vfs::Vfs::canonical_path(project_root)),
            counts: FxHashMap::default(),
        };
        for (index, line) in reader.lines().enumerate() {
            let line = line?;
            let invalid = |message: &str| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("line {}: {message}", index + 1),
                )
            };
            let value: serde_json::Value =
                serde_json::from_str(&line).map_err(|error| invalid(&error.to_string()))?;
            if is_metadata(&value) {
                continue;
            }
            let mut entry: Entry =
                serde_json::from_value(value).map_err(|error| invalid(&error.to_string()))?;
            if entry.file.as_os_str().is_empty() || entry.code.is_empty() {
                return Err(invalid("file and code must be nonempty"));
            }
            entry.file = baseline.normalize(&entry.file);
            *baseline.counts.entry(entry).or_default() += 1;
        }
        Ok(baseline)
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
        let key = Entry {
            file: self.normalize(file),
            code: code.to_owned(),
            message: message.to_owned(),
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

// These standalone report records carry no diagnostic key. Requiring their
// exact field sets prevents a partial diagnostic from being ignored.
fn is_metadata(value: &serde_json::Value) -> bool {
    if !value.as_object().is_some_and(|object| object.len() == 2) {
        return false;
    }
    let skipped = value["skipped_extensions"]
        .as_array()
        .is_some_and(|items| items.iter().all(serde_json::Value::is_string));
    let text_source = value["file"].is_string() && value["text_source"].is_string();
    (skipped && value["message"].is_string()) || text_source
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
    fn baseline_counts_keys_and_normalizes_paths() {
        let root = tempfile::tempdir().unwrap();
        let absolute = vlie_vfs::Vfs::canonical_path(root.path()).join("src/A.java");
        let text = format!(
            "{}\n{}\n{}\n",
            serde_json::json!({"file": absolute, "code": "E", "message": "bad"}),
            serde_json::json!({"file": "./src/A.java", "code": "E", "message": "bad"}),
            serde_json::json!({"file": "./src/B.kt", "code": "E", "message": "bad"})
        );
        let mut baseline = Baseline::parse(text.as_bytes(), root.path()).unwrap();
        assert!(!baseline.suppress(Path::new("src/A.java"), "E", "other"));
        assert!(!baseline.suppress(Path::new("src/A.java"), "X", "bad"));
        assert!(baseline.suppress(Path::new("src/A.java"), "E", "bad"));
        assert!(baseline.suppress(Path::new("src/sub/../A.java"), "E", "bad"));
        assert!(!baseline.suppress(Path::new("src/A.java"), "E", "bad"));
        assert!(baseline.suppress(Path::new("src\\B.kt"), "E", "bad"));
    }

    #[test]
    fn baseline_rejects_malformed_records_and_accepts_metadata() {
        let root = tempfile::tempdir().unwrap();
        for text in [
            "no json",
            "{}",
            r#"{"file":"A.java","code":"E"}"#,
            r#"{"file":3,"code":"E","message":"bad"}"#,
        ] {
            let error = Baseline::parse(text.as_bytes(), root.path()).unwrap_err();
            assert!(error.to_string().contains("line 1"));
        }
        let metadata = b"{\"file\":\"A.java\",\"text_source\":\"disk\"}\n{\"skipped_extensions\":[],\"message\":\"skipped\"}\n";
        assert!(
            Baseline::parse(&metadata[..], root.path())
                .unwrap()
                .counts
                .is_empty()
        );
        assert!(
            Baseline::parse(&b""[..], root.path())
                .unwrap()
                .counts
                .is_empty()
        );
    }
}
