// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Reading JSON-lines baseline reports into [`Baseline`].

use std::io;
use std::path::{Path, PathBuf};

use serde::de::{self, Deserialize, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};

pub use vlie_salsa::Baseline;

enum ParsedRecord {
    Metadata,
    Diagnostic {
        file: PathBuf,
        code: String,
        message: String,
    },
}

enum SkippedExtValue {
    StringSeq,
    Other,
}

impl<'de> Deserialize<'de> for SkippedExtValue {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = SkippedExtValue;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("any JSON value")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut all_strings = true;
                while let Some(item) = seq.next_element::<MaybeString>()? {
                    if item.0.is_none() {
                        all_strings = false;
                    }
                }
                Ok(if all_strings {
                    SkippedExtValue::StringSeq
                } else {
                    SkippedExtValue::Other
                })
            }
            fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
                Ok(SkippedExtValue::Other)
            }
            fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> {
                Ok(SkippedExtValue::Other)
            }
            fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> {
                Ok(SkippedExtValue::Other)
            }
            fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
                Ok(SkippedExtValue::Other)
            }
            fn visit_str<E>(self, _: &str) -> Result<Self::Value, E> {
                Ok(SkippedExtValue::Other)
            }
            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(SkippedExtValue::Other)
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(SkippedExtValue::Other)
            }
        }
        deserializer.deserialize_any(V)
    }
}

struct MaybeString(Option<String>);

impl<'de> Deserialize<'de> for MaybeString {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = MaybeString;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("any JSON value")
            }
            fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
                Ok(MaybeString(Some(v.to_owned())))
            }
            fn visit_string<E>(self, v: String) -> Result<Self::Value, E> {
                Ok(MaybeString(Some(v)))
            }
            fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
                Ok(MaybeString(None))
            }
            fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> {
                Ok(MaybeString(None))
            }
            fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> {
                Ok(MaybeString(None))
            }
            fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
                Ok(MaybeString(None))
            }
            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(MaybeString(None))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(MaybeString(None))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(MaybeString(None))
            }
        }
        deserializer.deserialize_any(V)
    }
}

impl<'de> Deserialize<'de> for ParsedRecord {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct RecordVisitor;
        impl<'de> Visitor<'de> for RecordVisitor {
            type Value = ParsedRecord;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a JSON object baseline record")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut distinct_keys = 0usize;
                let mut seen_file = false;
                let mut seen_code = false;
                let mut seen_message = false;
                let mut seen_skipped = false;
                let mut seen_text_source = false;

                let mut file: Option<Option<String>> = None;
                let mut code: Option<Option<String>> = None;
                let mut message: Option<Option<String>> = None;
                let mut skipped_extensions_valid = false;
                let mut text_source_valid = false;

                while let Some(key) = map.next_key::<std::borrow::Cow<'de, str>>()? {
                    match key.as_ref() {
                        "file" => {
                            if !seen_file {
                                seen_file = true;
                                distinct_keys += 1;
                            }
                            file = Some(map.next_value::<MaybeString>()?.0);
                        }
                        "code" => {
                            if !seen_code {
                                seen_code = true;
                                distinct_keys += 1;
                            }
                            code = Some(map.next_value::<MaybeString>()?.0);
                        }
                        "message" => {
                            if !seen_message {
                                seen_message = true;
                                distinct_keys += 1;
                            }
                            message = Some(map.next_value::<MaybeString>()?.0);
                        }
                        "skipped_extensions" => {
                            if !seen_skipped {
                                seen_skipped = true;
                                distinct_keys += 1;
                            }
                            skipped_extensions_valid = matches!(
                                map.next_value::<SkippedExtValue>()?,
                                SkippedExtValue::StringSeq
                            );
                        }
                        "text_source" => {
                            if !seen_text_source {
                                seen_text_source = true;
                                distinct_keys += 1;
                            }
                            text_source_valid = map.next_value::<MaybeString>()?.0.is_some();
                        }
                        _ => {
                            distinct_keys += 1;
                            map.next_value::<IgnoredAny>()?;
                        }
                    }
                }

                // Standalone report metadata records carry exact 2-key sets.
                if distinct_keys == 2
                    && ((skipped_extensions_valid && matches!(message, Some(Some(_))))
                        || (matches!(file, Some(Some(_))) && text_source_valid))
                {
                    return Ok(ParsedRecord::Metadata);
                }

                let file = match file {
                    Some(Some(s)) => PathBuf::from(s),
                    Some(None) => return Err(de::Error::custom("invalid type for field `file`")),
                    None => return Err(de::Error::missing_field("file")),
                };
                let code = match code {
                    Some(Some(s)) => s,
                    Some(None) => return Err(de::Error::custom("invalid type for field `code`")),
                    None => return Err(de::Error::missing_field("code")),
                };
                let message = match message {
                    Some(Some(s)) => s,
                    Some(None) => {
                        return Err(de::Error::custom("invalid type for field `message`"));
                    }
                    None => return Err(de::Error::missing_field("message")),
                };
                Ok(ParsedRecord::Diagnostic {
                    file,
                    code,
                    message,
                })
            }
        }
        deserializer.deserialize_map(RecordVisitor)
    }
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
    bytes: &[u8],
    project_root: &Path,
    path: &Path,
) -> Result<Baseline, BaselineError> {
    let root =
        std::path::absolute(project_root).map_err(|error| BaselineError::new(path, None, error))?;
    let canonical_root = vlie_vfs::Vfs::canonical_path(project_root);
    let mut baseline = Baseline::new(&root, &canonical_root);
    if bytes.is_empty() {
        return Ok(baseline);
    }
    let slice = bytes.strip_suffix(b"\n").unwrap_or(bytes);
    for (index, raw_line) in slice.split(|&b| b == b'\n').enumerate() {
        let line_number = Some(index + 1);
        let raw_line = raw_line.strip_suffix(b"\r").unwrap_or(raw_line);
        let line = std::str::from_utf8(raw_line).map_err(|error| {
            BaselineError::new(
                path,
                line_number,
                io::Error::new(io::ErrorKind::InvalidData, error),
            )
        })?;
        let record: ParsedRecord = serde_json::from_str(line)
            .map_err(|error| BaselineError::new(path, line_number, error))?;
        if let ParsedRecord::Diagnostic {
            file,
            code,
            message,
        } = record
        {
            if file.as_os_str().is_empty() || code.is_empty() {
                return Err(BaselineError::new(
                    path,
                    line_number,
                    BaselineCause::EmptyKey,
                ));
            }
            baseline.record(&file, code, &message);
        }
    }
    Ok(baseline)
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

        // Empty file or code key is rejected.
        for empty_key in [
            r#"{"file":"","code":"E","message":"bad"}"#,
            r#"{"file":"A.java","code":"","message":"bad"}"#,
        ] {
            let err = parse_baseline(
                empty_key.as_bytes(),
                root.path(),
                Path::new("baseline.jsonl"),
            )
            .unwrap_err();
            assert!(matches!(err.source, BaselineCause::EmptyKey), "{err:?}");
        }

        // Partial metadata with extra fields is rejected, while diagnostic with
        // text_source is accepted.
        let partial_meta = r#"{"file":"A.java","text_source":"disk","extra":1}"#;
        assert!(
            parse_baseline(
                partial_meta.as_bytes(),
                root.path(),
                Path::new("baseline.jsonl")
            )
            .is_err()
        );
        let diag_with_source =
            r#"{"file":"A.java","code":"E","message":"bad","text_source":"disk"}"#;
        let mut parsed = parse_baseline(
            diag_with_source.as_bytes(),
            root.path(),
            Path::new("baseline.jsonl"),
        )
        .unwrap();
        assert!(parsed.suppress(Path::new("A.java"), "E", "bad"));
    }
}
