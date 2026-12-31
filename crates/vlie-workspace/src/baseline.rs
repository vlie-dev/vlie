// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Reading JSON-lines baseline reports into [`Baseline`].

use std::io::{self, BufRead};
use std::path::{Path, PathBuf};

use serde::Deserialize;

pub use vlie_salsa::Baseline;

#[derive(Deserialize)]
struct RawEntry {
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

/// Reads a JSON-lines report, interpreting paths relative to `project_root`.
///
/// # Errors
/// Returns an error naming the report and line for malformed records, or
/// the report path for an I/O failure.
pub fn read_baseline(path: &Path, project_root: &Path) -> Result<Baseline, BaselineError> {
    let bytes =
        vlie_vfs::read_bytes(path).map_err(|error| BaselineError::new(path, None, error))?;
    parse_baseline(bytes.as_slice(), project_root, path)
}

fn parse_baseline(
    reader: impl BufRead,
    project_root: &Path,
    path: &Path,
) -> Result<Baseline, BaselineError> {
    let root =
        std::path::absolute(project_root).map_err(|error| BaselineError::new(path, None, error))?;
    let canonical_root = vlie_vfs::Vfs::canonical_path(project_root);
    let mut baseline = Baseline::new(&root, &canonical_root);
    for (index, line) in reader.lines().enumerate() {
        let line_number = Some(index + 1);
        let line = line.map_err(|error| BaselineError::new(path, line_number, error))?;
        let value: serde_json::Value = serde_json::from_str(&line)
            .map_err(|error| BaselineError::new(path, line_number, error))?;
        if is_metadata(&value) {
            continue;
        }
        let entry: RawEntry = serde_json::from_value(value)
            .map_err(|error| BaselineError::new(path, line_number, error))?;
        if entry.file.as_os_str().is_empty() || entry.code.is_empty() {
            return Err(BaselineError::new(
                path,
                line_number,
                BaselineCause::EmptyKey,
            ));
        }
        baseline.record(&entry.file, entry.code, &entry.message);
    }
    Ok(baseline)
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
            parse_baseline(text.as_bytes(), root.path(), Path::new("baseline.jsonl")).unwrap();
        assert!(!baseline.suppress(Path::new("src/A.java"), "E", "other"));
        assert!(!baseline.suppress(Path::new("src/A.java"), "X", "bad"));
        assert!(baseline.suppress(Path::new("src/A.java"), "E", "bad"));
        assert!(baseline.suppress(Path::new("src/sub/../A.java"), "E", "bad"));
        assert!(!baseline.suppress(Path::new("src/A.java"), "E", "bad"));
        assert!(baseline.suppress(Path::new("src\\B.kt"), "E", "bad"));
    }

    /// A repository ships its baseline, so whatever the file holds is read or
    /// refused, and what was read answers for every path.
    #[test]
    fn a_damaged_baseline_is_read_or_refused() {
        // A linear congruential generator, seeded so that a failure repeats.
        let mut state = 3221_u64;
        let mut random = |below: usize| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            usize::try_from(state >> 33).unwrap() % below
        };
        let root = tempfile::tempdir().unwrap();
        let text = concat!(
            r#"{"file": "src/A.java", "code": "J06004", "message": "Workspace '/old' (1)"}"#,
            "\n",
            r#"{"file": "/a/../b.kt", "code": "J33061", "message": "Workspace root '/é' has"}"#,
            "\n",
            r#"{"file": "B.kt", "text_source": "overlay"}"#,
            "\n",
        );
        let pieces = [
            "", "\"", "'", "{", "}", "(", "null", "\n", "\\", "..", "\\ud800",
        ];
        for _ in 0..3000 {
            let mut bytes = text.as_bytes().to_vec();
            for _ in 0..=random(3) {
                let from = random(bytes.len() + 1);
                let to = bytes.len().min(from + random(12));
                bytes.splice(from..to, pieces[random(pieces.len())].bytes());
            }
            if let Ok(mut baseline) =
                parse_baseline(bytes.as_slice(), root.path(), Path::new("baseline.jsonl"))
            {
                for file in ["src/A.java", "/b.kt", "..", ""] {
                    baseline.suppress(Path::new(file), "J33061", "Workspace root '/é' has");
                }
            }
        }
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
            parse_baseline(text.as_bytes(), root.path(), Path::new("baseline.jsonl")).unwrap();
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
        let mut baseline = read_baseline(&report, root.path()).unwrap();
        assert!(baseline.suppress(Path::new("A.java"), "E", "café"));

        let mut invalid = record.as_bytes().to_vec();
        invalid.extend_from_slice(&[0xff, b'\n']);
        std::fs::write(&report, invalid).unwrap();
        let error = read_baseline(&report, root.path()).unwrap_err();
        assert_eq!(error.line, Some(2));
        assert!(matches!(error.source, BaselineCause::Io(ref cause)
            if cause.kind() == io::ErrorKind::InvalidData));

        let error = read_baseline(root.path(), root.path()).unwrap_err();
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
            let error = parse_baseline(text.as_bytes(), root.path(), Path::new("baseline.jsonl"))
                .unwrap_err();
            assert!(error.to_string().contains("line 1"));
            assert!(std::error::Error::source(&error).is_some());
        }
        let metadata = b"{\"file\":\"A.java\",\"text_source\":\"disk\"}\n{\"skipped_extensions\":[],\"message\":\"skipped\"}\n";
        assert!(
            parse_baseline(&metadata[..], root.path(), Path::new("baseline.jsonl"))
                .unwrap()
                .is_empty()
        );
        assert!(
            parse_baseline(&b""[..], root.path(), Path::new("baseline.jsonl"))
                .unwrap()
                .is_empty()
        );
    }
}
