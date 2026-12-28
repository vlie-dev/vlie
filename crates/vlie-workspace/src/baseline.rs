// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Count-aware suppression of diagnostics recorded in a JSON-lines report.

use std::io::{self, BufRead};
use std::path::{Component, Path, PathBuf};

use rustc_hash::FxHashMap;
use serde::Deserialize;

#[derive(Clone, Debug, PartialEq, Eq, Hash, Deserialize)]
struct Entry {
    file: PathBuf,
    code: String,
    message: String,
}

/// A baseline report could not be opened or decoded.
#[derive(Debug, thiserror::Error)]
#[error("baseline {}{}", .path.display(), .line.map(|line| format!(" line {line}")).unwrap_or_default())]
pub struct BaselineError {
    path: PathBuf,
    line: Option<usize>,
    #[source]
    source: BaselineCause,
}

#[derive(Debug, thiserror::Error)]
enum BaselineCause {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error("file and code must be nonempty")]
    EmptyKey,
}

impl BaselineError {
    fn new(path: &Path, line: Option<usize>, source: impl Into<BaselineCause>) -> Self {
        Self {
            path: path.to_path_buf(),
            line,
            source: source.into(),
        }
    }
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
    pub fn read(path: &Path, project_root: &Path) -> Result<Self, BaselineError> {
        let bytes =
            vlie_vfs::read_bytes(path).map_err(|error| BaselineError::new(path, None, error))?;
        Self::parse(bytes.as_slice(), project_root, path)
    }

    fn parse(
        reader: impl BufRead,
        project_root: &Path,
        path: &Path,
    ) -> Result<Self, BaselineError> {
        let mut baseline = Self {
            root: normalize_absolute(
                &std::path::absolute(project_root)
                    .map_err(|error| BaselineError::new(path, None, error))?,
            ),
            canonical_root: normalize_absolute(&vlie_vfs::Vfs::canonical_path(project_root)),
            counts: FxHashMap::default(),
        };
        for (index, line) in reader.lines().enumerate() {
            let line_number = Some(index + 1);
            let line = line.map_err(|error| BaselineError::new(path, line_number, error))?;
            let value: serde_json::Value = serde_json::from_str(&line)
                .map_err(|error| BaselineError::new(path, line_number, error))?;
            if is_metadata(&value) {
                continue;
            }
            let mut entry: Entry = serde_json::from_value(value)
                .map_err(|error| BaselineError::new(path, line_number, error))?;
            if entry.file.as_os_str().is_empty() || entry.code.is_empty() {
                return Err(BaselineError::new(
                    path,
                    line_number,
                    BaselineCause::EmptyKey,
                ));
            }
            entry.file = baseline.normalize(&entry.file);
            entry.message = stable_message(&entry.code, &entry.message);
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
        let mut baseline =
            Baseline::parse(text.as_bytes(), root.path(), Path::new("baseline.jsonl")).unwrap();
        assert!(!baseline.suppress(Path::new("src/A.java"), "E", "other"));
        assert!(!baseline.suppress(Path::new("src/A.java"), "X", "bad"));
        assert!(baseline.suppress(Path::new("src/A.java"), "E", "bad"));
        assert!(baseline.suppress(Path::new("src/sub/../A.java"), "E", "bad"));
        assert!(!baseline.suppress(Path::new("src/A.java"), "E", "bad"));
        assert!(baseline.suppress(Path::new("src\\B.kt"), "E", "bad"));
    }

    #[test]
    fn baseline_ignores_only_volatile_report_context() {
        let root = tempfile::tempdir().unwrap();
        let path = Path::new("pom.xml");
        let records = [
            serde_json::json!({"file": path, "code": "J33061", "message": "Workspace root '/old' has unknown dependencies (affected file count 1). Sync the build."}),
            serde_json::json!({"file": path, "code": "J33062", "message": "Workspace '/old' has compilations missing JDK. Configure the platform library."}),
            serde_json::json!({"file": path, "code": "J33025", "message": "bad (annotation processor P, reported by the build's javac at sync 2026-12-01T00:00:00Z) [only in main]"}),
        ];
        let text = records
            .iter()
            .map(|record| format!("{record}\n"))
            .collect::<String>();
        let mut baseline =
            Baseline::parse(text.as_bytes(), root.path(), Path::new("baseline.jsonl")).unwrap();
        assert!(baseline.suppress(path, "J33061", "Workspace root '/new' has unknown dependencies (affected file count 7). Sync the build."));
        assert!(!baseline.suppress(path, "J33062", "Workspace '/new' has compilations missing Kotlin stdlib. Configure the platform library."));
        assert!(baseline.suppress(
            path,
            "J33062",
            "Workspace '/new' has compilations missing JDK. Configure the platform library."
        ));
        assert!(!baseline.suppress(path, "J33025", "bad (annotation processor Q, reported by the build's javac at sync 2026-12-02T00:00:00Z) [only in main]"));
        assert!(!baseline.suppress(path, "J33025", "bad (annotation processor P, reported by the build's javac at sync 2026-12-02T00:00:00Z) [only in test]"));
        assert!(!baseline.suppress(path, "J33025", "different (annotation processor P, reported by the build's javac at sync 2026-12-02T00:00:00Z) [only in main]"));
        assert!(baseline.suppress(path, "J33025", "bad (annotation processor P, reported by the build's javac at sync 2026-12-02T00:00:00Z) [only in main]"));
        assert!(!baseline.suppress(path, "J33025", "bad (annotation processor P, reported by the build's javac at sync 2026-12-03T00:00:00Z) [only in main]"));
    }

    #[test]
    fn baseline_reads_regular_utf8_reports_through_vfs() {
        let root = tempfile::tempdir().unwrap();
        let report = root.path().join("baseline.jsonl");
        let record = "{\"file\":\"A.java\",\"code\":\"E\",\"message\":\"café\"}\n";
        std::fs::write(&report, record).unwrap();
        let mut baseline = Baseline::read(&report, root.path()).unwrap();
        assert!(baseline.suppress(Path::new("A.java"), "E", "café"));

        let mut invalid = record.as_bytes().to_vec();
        invalid.extend_from_slice(&[0xff, b'\n']);
        std::fs::write(&report, invalid).unwrap();
        let error = Baseline::read(&report, root.path()).unwrap_err();
        assert_eq!(error.line, Some(2));
        assert!(matches!(error.source, BaselineCause::Io(ref cause)
            if cause.kind() == io::ErrorKind::InvalidData));

        let error = Baseline::read(root.path(), root.path()).unwrap_err();
        assert_eq!(error.line, None);
        assert!(matches!(error.source, BaselineCause::Io(ref cause)
            if cause.kind() == io::ErrorKind::InvalidInput));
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
            let error = Baseline::parse(text.as_bytes(), root.path(), Path::new("baseline.jsonl"))
                .unwrap_err();
            assert!(error.to_string().contains("line 1"));
            assert!(std::error::Error::source(&error).is_some());
        }
        let metadata = b"{\"file\":\"A.java\",\"text_source\":\"disk\"}\n{\"skipped_extensions\":[],\"message\":\"skipped\"}\n";
        assert!(
            Baseline::parse(&metadata[..], root.path(), Path::new("baseline.jsonl"))
                .unwrap()
                .counts
                .is_empty()
        );
        assert!(
            Baseline::parse(&b""[..], root.path(), Path::new("baseline.jsonl"))
                .unwrap()
                .counts
                .is_empty()
        );
    }
}
