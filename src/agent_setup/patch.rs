// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Format-preserving configuration patcher for JSON, JSONC, TOML, and YAML
//! agent configuration files (`REQ-6225`).
//!
//! Each edit preserves comments, formatting, and unrelated entries outside the
//! targeted key path. File writes lock existing targets, bind the first-change
//! `.bak` backup to the read snapshot without clobbering an existing backup,
//! write to a temporary file in the target directory, sync it to disk, and
//! atomically rename it over the target.

mod atomic;
mod json;
mod toml;
mod yaml;

use std::fmt;
use std::fmt::Write as _;
use std::path::Path;
use std::path::PathBuf;

use serde_json::Value;
use thiserror::Error;

pub use self::atomic::backup_path;

/// Configuration file format supported by the patcher.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Format {
    /// Strict JSON (RFC 8259, no comments or trailing commas).
    Json,
    /// JSON with Comments and trailing commas (for example Zed or VS Code).
    Jsonc,
    /// TOML (v1.0/v1.1).
    Toml,
    /// YAML 1.2.
    Yaml,
}

impl Format {
    /// Infers a [`Format`] from a file path's extension.
    #[must_use]
    pub fn from_path(path: &Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?;
        match ext.to_ascii_lowercase().as_str() {
            "json" => Some(Self::Json),
            "jsonc" => Some(Self::Jsonc),
            "toml" => Some(Self::Toml),
            "yaml" | "yml" => Some(Self::Yaml),
            _ => None,
        }
    }
}

impl fmt::Display for Format {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Json => f.write_str("JSON"),
            Self::Jsonc => f.write_str("JSONC"),
            Self::Toml => f.write_str("TOML"),
            Self::Yaml => f.write_str("YAML"),
        }
    }
}

/// Errors produced while reading, patching, or writing a configuration file.
#[derive(Debug, Error)]
pub enum PatchError {
    /// The dotted key path is empty or contains an empty segment.
    #[error("invalid key path `{path}`")]
    InvalidKeyPath {
        /// The offending key path string.
        path: String,
    },
    /// The document could not be parsed as the requested format.
    #[error("failed to parse {format}: {message}")]
    Parse {
        /// Format that failed to parse.
        format: Format,
        /// Underlying parser diagnostic.
        message: String,
    },
    /// The document root or an intermediate path segment is not an object or table.
    #[error("{format} path `{key_path}` expects an object or table at `{segment}`")]
    NotAnObject {
        /// Format being edited.
        format: Format,
        /// Full key path requested.
        key_path: String,
        /// Segment that was not an object or table (or `<root>`).
        segment: String,
    },
    /// An object along the target path contains duplicate keys for `segment`.
    #[error("{format} path `{key_path}` has duplicate key `{segment}`")]
    DuplicateKey {
        /// Format being edited.
        format: Format,
        /// Full key path requested.
        key_path: String,
        /// Duplicated key segment.
        segment: String,
    },
    /// The supplied or existing value cannot be represented in the target format.
    #[error("{format} cannot represent value: {reason}")]
    UnsupportedValue {
        /// Target format.
        format: Format,
        /// Why the value cannot be represented.
        reason: String,
    },
    /// Another writer modified, created, or replaced the target file concurrently.
    #[error("concurrent modification detected at `{}`", path.display())]
    Conflict {
        /// Path that changed concurrently.
        path: PathBuf,
    },
    /// A filesystem read, backup, sync, or atomic rename failed.
    #[error("i/o error at `{}`", path.display())]
    Io {
        /// Path involved in the failed operation.
        path: PathBuf,
        /// Underlying OS error.
        #[source]
        source: std::io::Error,
    },
}

/// Result of an in-memory patch operation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PatchResult {
    /// Resulting document text.
    pub content: String,
    /// Whether `content` differs from the input document.
    pub changed: bool,
    /// Unified diff from input to `content`, or empty when unchanged.
    pub diff: String,
}

/// Whether [`apply_file`] previews a change or writes it to disk.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ApplyMode {
    /// Compute the patch and unified diff without touching the filesystem.
    DryRun,
    /// Back up the file on first change and atomically write the patched content.
    Write,
}

/// Operation applied by [`apply_file`].
#[derive(Copy, Clone, Debug)]
pub enum PatchOp<'a> {
    /// Insert or update the entry at `key_path`.
    Upsert {
        /// Dotted key path to set.
        key_path: &'a str,
        /// Entry value to write.
        entry: &'a Value,
    },
    /// Remove the entry at `key_path`, leaving existing parent containers intact.
    Remove {
        /// Dotted key path to remove.
        key_path: &'a str,
    },
    /// Insert or update the entry at literal key `segments` (supporting keys
    /// that contain `.`, such as `"amp.mcpServers"`).
    UpsertSegments {
        /// Ordered path of literal object or table keys.
        segments: &'a [&'a str],
        /// Entry value to write.
        entry: &'a Value,
    },
    /// Remove the entry at literal key `segments`, leaving existing parent
    /// containers intact.
    RemoveSegments {
        /// Ordered path of literal object or table keys.
        segments: &'a [&'a str],
    },
    /// Insert or update a named item inside a YAML sequence at `seq_segments`,
    /// matching items whose `match_field` equals `match_value`.
    UpsertYamlNamedSeq {
        /// Ordered path of literal mapping keys leading to the YAML sequence.
        seq_segments: &'a [&'a str],
        /// Field name used to identify the entry inside the sequence.
        match_field: &'a str,
        /// Field value identifying the target entry.
        match_value: &'a str,
        /// Sequence element value to insert or replace.
        entry: &'a Value,
        /// Top-level scalar metadata defaults written only when creating a new
        /// empty YAML document (for example Continue's `name`/`version`/`schema`).
        empty_doc_defaults: &'a [(&'a str, &'a str)],
    },
    /// Remove a named item from a YAML sequence at `seq_segments`.
    RemoveYamlNamedSeq {
        /// Ordered path of literal mapping keys leading to the YAML sequence.
        seq_segments: &'a [&'a str],
        /// Field name used to identify the entry inside the sequence.
        match_field: &'a str,
        /// Field value identifying the target entry.
        match_value: &'a str,
    },
}

/// Result of applying a patch to a file on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilePatchResult {
    /// Whether the file content changed (or would change in [`ApplyMode::DryRun`]).
    pub changed: bool,
    /// Unified diff of the change, or empty when unchanged.
    pub diff: String,
    /// Path of the `.bak` backup created before the first modification, if any.
    pub backup_created: Option<PathBuf>,
}

/// Reads the entry at a dotted `key_path` from `doc`.
///
/// Returns `Ok(None)` when the document is empty or any segment along
/// `key_path` is absent.
///
/// # Errors
///
/// Returns [`PatchError::InvalidKeyPath`] if `key_path` is empty or has an
/// empty segment, [`PatchError::Parse`] if `doc` is not valid for `format`,
/// [`PatchError::NotAnObject`] if a non-empty document root is not an object or
/// table, [`PatchError::DuplicateKey`] if a JSON/JSONC object along `key_path`
/// has duplicate keys, or [`PatchError::UnsupportedValue`] if the target TOML
/// entry cannot be represented losslessly as JSON (such as a non-finite float
/// or datetime).
pub fn read(format: Format, doc: &str, key_path: &str) -> Result<Option<Value>, PatchError> {
    let segments = split_key_path(key_path)?;
    read_with_label(format, doc, key_path, &segments)
}

/// Reads the entry at literal key `segments` from `doc`.
///
/// Unlike [`read`], each element of `segments` is matched verbatim, allowing
/// keys that contain `.` (such as `"amp.mcpServers"`).
///
/// # Errors
///
/// Returns [`PatchError::InvalidKeyPath`] if `segments` is empty or contains an
/// empty segment, or any parse, type, duplicate-key, or value error from
/// [`read`].
pub fn read_segments(
    format: Format,
    doc: &str,
    segments: &[&str],
) -> Result<Option<Value>, PatchError> {
    validate_segments(segments)?;
    let label = segments.join(".");
    read_with_label(format, doc, &label, segments)
}

fn read_with_label(
    format: Format,
    doc: &str,
    label: &str,
    segments: &[&str],
) -> Result<Option<Value>, PatchError> {
    match format {
        Format::Json | Format::Jsonc => json::read(format, doc, label, segments),
        Format::Toml => toml::read(doc, label, segments),
        Format::Yaml => yaml::read(doc, label, segments),
    }
}

/// Sets the entry at a dotted `key_path` in `doc`, creating any missing parent
/// objects or tables while keeping comments and unrelated entries intact.
///
/// When the existing value at `key_path` already equals `entry`, returns `doc`
/// unchanged with `changed == false` and an empty diff.
///
/// # Errors
///
/// Returns [`PatchError::InvalidKeyPath`] for malformed paths,
/// [`PatchError::Parse`] for invalid input documents,
/// [`PatchError::NotAnObject`] if the root or an intermediate segment is not an
/// object or table, [`PatchError::DuplicateKey`] for duplicate JSON/JSONC keys
/// along `key_path`, or [`PatchError::UnsupportedValue`] if `entry` cannot be
/// represented in `format` (for example `null` in TOML).
pub fn upsert(
    format: Format,
    doc: &str,
    key_path: &str,
    entry: &Value,
) -> Result<PatchResult, PatchError> {
    let segments = split_key_path(key_path)?;
    upsert_with_label(format, doc, key_path, &segments, entry)
}

/// Sets the entry at literal key `segments` in `doc`, creating any missing
/// parent objects or tables while keeping comments and unrelated entries
/// intact.
///
/// Unlike [`upsert`], each element of `segments` is treated as a literal key
/// name, allowing keys that contain `.` (such as `"amp.mcpServers"`).
///
/// # Errors
///
/// Returns [`PatchError::InvalidKeyPath`] if `segments` is empty or contains an
/// empty segment, or any error documented by [`upsert`].
pub fn upsert_segments(
    format: Format,
    doc: &str,
    segments: &[&str],
    entry: &Value,
) -> Result<PatchResult, PatchError> {
    validate_segments(segments)?;
    let label = segments.join(".");
    upsert_with_label(format, doc, &label, segments, entry)
}

fn upsert_with_label(
    format: Format,
    doc: &str,
    label: &str,
    segments: &[&str],
    entry: &Value,
) -> Result<PatchResult, PatchError> {
    let content = match format {
        Format::Json | Format::Jsonc => {
            if let Some(existing) = json::read(format, doc, label, segments)?
                && &existing == entry
            {
                return Ok(unchanged(doc));
            }
            json::upsert(format, doc, label, segments, entry)?
        }
        Format::Toml => toml::upsert(doc, label, segments, entry)?,
        Format::Yaml => {
            if let Some(existing) = yaml::read(doc, label, segments)?
                && &existing == entry
            {
                return Ok(unchanged(doc));
            }
            yaml::upsert(doc, label, segments, entry)?
        }
    };
    Ok(finish_patch(label, doc, content))
}

/// Removes only the entry at a dotted `key_path` in `doc`, leaving empty
/// parent objects or tables the way the user had them.
///
/// When `key_path` is absent, returns `doc` unchanged with `changed == false`
/// and an empty diff.
///
/// # Errors
///
/// Returns [`PatchError::InvalidKeyPath`] for malformed paths,
/// [`PatchError::Parse`] for invalid input documents,
/// [`PatchError::NotAnObject`] if a non-empty document root is not an object or
/// table, or [`PatchError::DuplicateKey`] for duplicate JSON/JSONC keys along
/// `key_path`.
pub fn remove(format: Format, doc: &str, key_path: &str) -> Result<PatchResult, PatchError> {
    let segments = split_key_path(key_path)?;
    remove_with_label(format, doc, key_path, &segments)
}

/// Removes only the entry at literal key `segments` in `doc`, leaving empty
/// parent objects or tables the way the user had them.
///
/// Unlike [`remove`], each element of `segments` is matched verbatim, allowing
/// keys that contain `.` (such as `"amp.mcpServers"`).
///
/// # Errors
///
/// Returns [`PatchError::InvalidKeyPath`] if `segments` is empty or contains an
/// empty segment, or any error documented by [`remove`].
pub fn remove_segments(
    format: Format,
    doc: &str,
    segments: &[&str],
) -> Result<PatchResult, PatchError> {
    validate_segments(segments)?;
    let label = segments.join(".");
    remove_with_label(format, doc, &label, segments)
}

fn remove_with_label(
    format: Format,
    doc: &str,
    label: &str,
    segments: &[&str],
) -> Result<PatchResult, PatchError> {
    let content = match format {
        Format::Json | Format::Jsonc => json::remove(format, doc, label, segments)?,
        Format::Toml => toml::remove(doc, label, segments)?,
        Format::Yaml => yaml::remove(doc, label, segments)?,
    };
    Ok(finish_patch(label, doc, content))
}

/// Reads the first YAML sequence element at `seq_segments` whose `match_field`
/// string equals `match_value`.
///
/// # Errors
///
/// Returns [`PatchError::InvalidKeyPath`] if `seq_segments` is empty or
/// contains an empty segment, [`PatchError::Parse`] if `doc` is invalid YAML,
/// or [`PatchError::NotAnObject`] if the root is not a mapping or the target
/// path is not a sequence.
pub fn read_yaml_named_seq(
    doc: &str,
    seq_segments: &[&str],
    match_field: &str,
    match_value: &str,
) -> Result<Option<Value>, PatchError> {
    validate_segments(seq_segments)?;
    let label = seq_segments.join(".");
    yaml::read_named_sequence(doc, &label, seq_segments, match_field, match_value)
}

/// Inserts or updates a named element inside a YAML sequence at `seq_segments`
/// while preserving comments and unrelated entries.
///
/// # Errors
///
/// Returns [`PatchError::InvalidKeyPath`] for empty segments,
/// [`PatchError::Parse`] for invalid YAML, or [`PatchError::NotAnObject`] if
/// the root/parent is not a mapping or the leaf is not a sequence.
pub fn upsert_yaml_named_seq(
    doc: &str,
    seq_segments: &[&str],
    match_field: &str,
    match_value: &str,
    entry: &Value,
    empty_doc_defaults: &[(&str, &str)],
) -> Result<PatchResult, PatchError> {
    validate_segments(seq_segments)?;
    let label = format!("{}.{match_value}", seq_segments.join("."));
    if let Some(existing) =
        yaml::read_named_sequence(doc, &label, seq_segments, match_field, match_value)?
        && &existing == entry
    {
        return Ok(unchanged(doc));
    }
    let content = yaml::upsert_named_sequence(
        doc,
        &label,
        seq_segments,
        match_field,
        match_value,
        entry,
        empty_doc_defaults,
    )?;
    Ok(finish_patch(&label, doc, content))
}

/// Removes the named element inside a YAML sequence at `seq_segments` whose
/// `match_field` equals `match_value`, preserving comments and other elements.
///
/// # Errors
///
/// Returns [`PatchError::InvalidKeyPath`] for empty segments,
/// [`PatchError::Parse`] for invalid YAML, or [`PatchError::NotAnObject`] if
/// the root is not a mapping or the leaf is not a sequence.
pub fn remove_yaml_named_seq(
    doc: &str,
    seq_segments: &[&str],
    match_field: &str,
    match_value: &str,
) -> Result<PatchResult, PatchError> {
    validate_segments(seq_segments)?;
    let label = format!("{}.{match_value}", seq_segments.join("."));
    let content = yaml::remove_named_sequence(doc, &label, seq_segments, match_field, match_value)?;
    Ok(finish_patch(&label, doc, content))
}

/// Computes a unified diff with three lines of context comparing `before` and
/// `after` under `label`. Returns an empty string when `before == after`.
#[must_use]
pub fn unified_diff(label: &str, before: &str, after: &str) -> String {
    if before == after {
        return String::new();
    }
    let diff = similar::TextDiff::from_lines(before, after);
    let mut out = String::new();
    let _ = write!(
        out,
        "{}",
        diff.unified_diff().context_radius(3).header(label, label)
    );
    out
}

/// Reads `path` (treating a missing file as empty, following symlinks without
/// replacing the symlink itself), applies `op`, and in [`ApplyMode::Write`]
/// atomically replaces the target with a `.bak` backup before the first
/// modification.
///
/// # Errors
///
/// Returns any parsing, key-path, value, conflict, or filesystem error
/// encountered. If an I/O error or concurrent conflict occurs while writing,
/// the original file is left untouched.
pub fn apply_file(
    path: &Path,
    format: Format,
    op: PatchOp<'_>,
    mode: ApplyMode,
) -> Result<FilePatchResult, PatchError> {
    let target = atomic::resolve_target(path)?;
    let label = path.to_string_lossy();

    match mode {
        ApplyMode::DryRun => {
            let before = if target.existed {
                std::fs::read_to_string(&target.path).map_err(|source| PatchError::Io {
                    path: target.path.clone(),
                    source,
                })?
            } else {
                String::new()
            };
            let outcome = apply_op(format, &before, op)?;
            let diff = if outcome.changed {
                unified_diff(&label, &before, &outcome.content)
            } else {
                String::new()
            };
            Ok(FilePatchResult {
                changed: outcome.changed,
                diff,
                backup_created: None,
            })
        }
        ApplyMode::Write => atomic::apply_file_write(
            &target,
            &label,
            |before| apply_op(format, before, op),
            |_| Ok(()),
        ),
    }
}

fn apply_op(format: Format, doc: &str, op: PatchOp<'_>) -> Result<PatchResult, PatchError> {
    match op {
        PatchOp::Upsert { key_path, entry } => upsert(format, doc, key_path, entry),
        PatchOp::Remove { key_path } => remove(format, doc, key_path),
        PatchOp::UpsertSegments { segments, entry } => {
            upsert_segments(format, doc, segments, entry)
        }
        PatchOp::RemoveSegments { segments } => remove_segments(format, doc, segments),
        PatchOp::UpsertYamlNamedSeq {
            seq_segments,
            match_field,
            match_value,
            entry,
            empty_doc_defaults,
        } => upsert_yaml_named_seq(
            doc,
            seq_segments,
            match_field,
            match_value,
            entry,
            empty_doc_defaults,
        ),
        PatchOp::RemoveYamlNamedSeq {
            seq_segments,
            match_field,
            match_value,
        } => remove_yaml_named_seq(doc, seq_segments, match_field, match_value),
    }
}

fn unchanged(doc: &str) -> PatchResult {
    PatchResult {
        content: doc.to_owned(),
        changed: false,
        diff: String::new(),
    }
}

fn finish_patch(label: &str, before: &str, content: String) -> PatchResult {
    let changed = content != before;
    let diff = if changed {
        unified_diff(label, before, &content)
    } else {
        String::new()
    };
    PatchResult {
        content,
        changed,
        diff,
    }
}

fn split_key_path(key_path: &str) -> Result<Vec<&str>, PatchError> {
    if key_path.is_empty() {
        return Err(PatchError::InvalidKeyPath {
            path: key_path.to_owned(),
        });
    }
    let segments: Vec<&str> = key_path.split('.').collect();
    validate_segments(&segments)?;
    Ok(segments)
}

fn validate_segments(segments: &[&str]) -> Result<(), PatchError> {
    if segments.is_empty() || segments.iter().any(|segment| segment.is_empty()) {
        return Err(PatchError::InvalidKeyPath {
            path: segments.join("."),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn sample_entry() -> Value {
        json!({
            "command": "vlie",
            "args": ["mcp"]
        })
    }

    #[test]
    fn unified_diff_emits_headers_hunks_three_context_lines_and_empty_when_equal() {
        assert_eq!(unified_diff("config.toml", "a\nb\n", "a\nb\n"), "");

        let before = "l1\nl2\nl3\nl4\nold\nl6\nl7\nl8\nl9\n";
        let after = "l1\nl2\nl3\nl4\nnew\nl6\nl7\nl8\nl9\n";
        let diff = unified_diff("path/to/config.toml", before, after);
        let expected = "\
--- path/to/config.toml
+++ path/to/config.toml
@@ -2,7 +2,7 @@
 l2
 l3
 l4
-old
+new
 l6
 l7
 l8
";
        assert_eq!(diff, expected);
    }

    #[test]
    fn json_and_jsonc_enforce_trailing_commas_comments_and_duplicate_keys() {
        let entry = sample_entry();

        let with_comment = "// comment\n{}\n";
        assert!(matches!(
            read(Format::Json, with_comment, "mcpServers.vlie"),
            Err(PatchError::Parse {
                format: Format::Json,
                ..
            })
        ));
        assert_eq!(
            read(Format::Jsonc, with_comment, "mcpServers.vlie").unwrap(),
            None
        );

        let with_trailing_comma =
            "{\n  \"mcpServers\": {\n    \"other\": { \"command\": \"npx\", },\n  },\n}\n";
        assert!(matches!(
            read(Format::Json, with_trailing_comma, "mcpServers.vlie"),
            Err(PatchError::Parse {
                format: Format::Json,
                ..
            })
        ));
        let up = upsert(
            Format::Jsonc,
            with_trailing_comma,
            "mcpServers.vlie",
            &entry,
        )
        .unwrap();
        assert!(up.changed);
        assert_eq!(
            read(Format::Jsonc, &up.content, "mcpServers.vlie").unwrap(),
            Some(entry.clone())
        );

        let dup_leaf = "{\n  \"mcpServers\": {\n    \"vlie\": 1,\n    \"vlie\": 2\n  }\n}\n";
        let dup_parent = "{\n  \"mcpServers\": {},\n  \"mcpServers\": {}\n}\n";
        for format in [Format::Json, Format::Jsonc] {
            for (doc, expected_seg) in [(dup_leaf, "vlie"), (dup_parent, "mcpServers")] {
                assert!(matches!(
                    read(format, doc, "mcpServers.vlie"),
                    Err(PatchError::DuplicateKey { segment, .. }) if segment == expected_seg
                ));
                assert!(matches!(
                    upsert(format, doc, "mcpServers.vlie", &entry),
                    Err(PatchError::DuplicateKey { segment, .. }) if segment == expected_seg
                ));
                assert!(matches!(
                    remove(format, doc, "mcpServers.vlie"),
                    Err(PatchError::DuplicateKey { segment, .. }) if segment == expected_seg
                ));
            }
        }
    }

    #[test]
    fn compact_json_and_jsonc_preserve_unrelated_bytes_and_roundtrip_on_remove() {
        let entry = sample_entry();

        let compact_json = "{\"mcpServers\":{\"other\":{\"command\":\"npx\"}}}\n";
        let up = upsert(Format::Json, compact_json, "mcpServers.vlie", &entry).unwrap();
        assert!(up.changed);
        assert!(
            up.content
                .starts_with("{\"mcpServers\":{\"other\":{\"command\":\"npx\"},")
        );
        assert_eq!(up.content.lines().count(), 1);
        assert_eq!(
            read(Format::Json, &up.content, "mcpServers.vlie").unwrap(),
            Some(entry.clone())
        );
        let rm = remove(Format::Json, &up.content, "mcpServers.vlie").unwrap();
        assert_eq!(rm.content, compact_json);

        let compact_jsonc =
            "/* keep */ {\"context_servers\": {\"other\": {\"command\": \"npx\"}}}\n";
        let up_c = upsert(Format::Jsonc, compact_jsonc, "context_servers.vlie", &entry).unwrap();
        assert!(up_c.changed);
        assert!(
            up_c.content.starts_with(
                "/* keep */ {\"context_servers\": {\"other\": {\"command\": \"npx\"}, "
            )
        );
        let rm_c = remove(Format::Jsonc, &up_c.content, "context_servers.vlie").unwrap();
        assert_eq!(rm_c.content, compact_jsonc);
    }

    #[test]
    fn toml_rejects_nonfinite_floats_datetimes_and_nested_nulls() {
        let with_inf = "[mcp_servers]\nvlie = inf\n";
        assert!(matches!(
            read(Format::Toml, with_inf, "mcp_servers.vlie"),
            Err(PatchError::UnsupportedValue {
                format: Format::Toml,
                ..
            })
        ));
        assert!(matches!(
            upsert(Format::Toml, with_inf, "mcp_servers.vlie", &Value::Null),
            Err(PatchError::UnsupportedValue {
                format: Format::Toml,
                ..
            })
        ));
        // Replacing an existing inf with a valid value succeeds.
        let replaced = upsert(Format::Toml, with_inf, "mcp_servers.vlie", &sample_entry()).unwrap();
        assert!(replaced.changed);
        assert_eq!(
            read(Format::Toml, &replaced.content, "mcp_servers.vlie").unwrap(),
            Some(sample_entry())
        );

        let with_date = "[mcp_servers]\nvlie = 2026-01-01\n";
        assert!(matches!(
            read(Format::Toml, with_date, "mcp_servers.vlie"),
            Err(PatchError::UnsupportedValue {
                format: Format::Toml,
                ..
            })
        ));
        let replaced_date = upsert(
            Format::Toml,
            with_date,
            "mcp_servers.vlie",
            &json!("2026-01-01"),
        )
        .unwrap();
        assert!(replaced_date.changed);
        assert_eq!(
            read(Format::Toml, &replaced_date.content, "mcp_servers.vlie").unwrap(),
            Some(json!("2026-01-01"))
        );

        assert!(matches!(
            upsert(
                Format::Toml,
                "",
                "mcp_servers.vlie",
                &json!({ "env": { "BAD": null } })
            ),
            Err(PatchError::UnsupportedValue {
                format: Format::Toml,
                ..
            })
        ));
    }

    #[test]
    fn yaml_distinguishes_empty_documents_from_explicit_null_roots() {
        let entry = sample_entry();

        for empty in ["", "   \n", "# comment only\n"] {
            assert_eq!(read(Format::Yaml, empty, "extensions.vlie").unwrap(), None);
            let rm = remove(Format::Yaml, empty, "extensions.vlie").unwrap();
            assert!(!rm.changed);
            let up = upsert(Format::Yaml, empty, "extensions.vlie", &entry).unwrap();
            assert!(up.changed);
            assert_eq!(
                read(Format::Yaml, &up.content, "extensions.vlie").unwrap(),
                Some(entry.clone())
            );
        }

        for explicit_null in ["null\n", "~\n", "null # explicit\n"] {
            assert!(matches!(
                read(Format::Yaml, explicit_null, "extensions.vlie"),
                Err(PatchError::NotAnObject { format: Format::Yaml, segment, .. })
                    if segment == "<root>"
            ));
            assert!(matches!(
                upsert(Format::Yaml, explicit_null, "extensions.vlie", &entry),
                Err(PatchError::NotAnObject { format: Format::Yaml, segment, .. })
                    if segment == "<root>"
            ));
            assert!(matches!(
                remove(Format::Yaml, explicit_null, "extensions.vlie"),
                Err(PatchError::NotAnObject { format: Format::Yaml, segment, .. })
                    if segment == "<root>"
            ));
        }
    }

    #[test]
    fn invalid_paths_malformed_docs_and_non_object_parents_return_typed_errors() {
        let entry = sample_entry();
        for bad in ["", ".", "a.", ".b", "a..b"] {
            assert!(
                matches!(
                    read(Format::Json, "{}", bad),
                    Err(PatchError::InvalidKeyPath { .. })
                ),
                "path: {bad:?}"
            );
        }

        let malformed = [
            (Format::Json, "{ broken"),
            (Format::Jsonc, "{ /* unclosed"),
            (Format::Toml, "[unclosed"),
            (Format::Yaml, "a: [1, 2\n"),
        ];
        for (format, doc) in malformed {
            assert!(
                matches!(
                    read(format, doc, "a.b"),
                    Err(PatchError::Parse { format: got, .. }) if got == format
                ),
                "format: {format}"
            );
        }

        assert!(matches!(
            upsert(Format::Json, "{\"mcpServers\": 42}", "mcpServers.vlie", &entry),
            Err(PatchError::NotAnObject { segment, .. }) if segment == "mcpServers"
        ));
        assert!(matches!(
            upsert(Format::Toml, "mcp_servers = 42\n", "mcp_servers.vlie", &entry),
            Err(PatchError::NotAnObject { segment, .. }) if segment == "mcp_servers"
        ));
        assert!(matches!(
            upsert(Format::Yaml, "extensions: 42\n", "extensions.vlie", &entry),
            Err(PatchError::NotAnObject { segment, .. }) if segment == "extensions"
        ));
    }

    #[test]
    fn remove_leaves_empty_parents_intact_across_all_four_formats() {
        let entry = sample_entry();
        let cases = [
            (
                Format::Json,
                "mcpServers.vlie",
                "mcpServers",
                "{\n  \"mcpServers\": {}\n}\n",
            ),
            (
                Format::Jsonc,
                "context_servers.vlie",
                "context_servers",
                "// comment\n{\n  \"context_servers\": {}\n}\n",
            ),
            (
                Format::Toml,
                "mcp_servers.vlie",
                "mcp_servers",
                "[mcp_servers]\n",
            ),
            (
                Format::Yaml,
                "extensions.vlie",
                "extensions",
                "extensions: {}\n",
            ),
        ];
        for (format, path, parent, doc) in cases {
            let up = upsert(format, doc, path, &entry).unwrap();
            assert!(up.changed, "format: {format}");
            let rm = remove(format, &up.content, path).unwrap();
            assert_eq!(
                read(format, &rm.content, path).unwrap(),
                None,
                "format: {format}"
            );
            assert_eq!(
                read(format, &rm.content, parent).unwrap(),
                Some(json!({})),
                "format: {format}"
            );
        }
    }

    #[test]
    fn interrupted_write_competing_backup_and_concurrent_conflict_keep_original_intact() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("settings.jsonc");
        let original = concat!(
            "// comment\n",
            "{\n",
            "  \"context_servers\": {\n",
            "    \"other\": {\n",
            "      \"command\": \"npx\"\n",
            "    }\n",
            "  }\n",
            "}\n",
        );
        std::fs::write(&target, original).unwrap();
        let entry = sample_entry();

        let resolved = atomic::resolve_target(&target).unwrap();

        // Interrupted write leaves original intact, creates no .bak, leaves no temp files.
        let interrupted = atomic::apply_file_write(
            &resolved,
            "settings.jsonc",
            |before| upsert(Format::Jsonc, before, "context_servers.vlie", &entry),
            |_| {
                Err(std::io::Error::new(
                    std::io::ErrorKind::Interrupted,
                    "simulated interruption",
                ))
            },
        );
        assert!(matches!(interrupted, Err(PatchError::Io { .. })));
        assert_eq!(std::fs::read_to_string(&target).unwrap(), original);
        assert!(!backup_path(&target).exists());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);

        // Concurrent replacement before persist is rejected as Conflict.
        let conflict = atomic::apply_file_write(
            &resolved,
            "settings.jsonc",
            |before| upsert(Format::Jsonc, before, "context_servers.vlie", &entry),
            |_| {
                let replacement = dir.path().join("other.tmp");
                std::fs::write(&replacement, "{\"replaced\": true}\n")?;
                std::fs::rename(&replacement, &target)?;
                Ok(())
            },
        );
        assert!(matches!(conflict, Err(PatchError::Conflict { .. })));
        assert_eq!(
            std::fs::read_to_string(&target).unwrap(),
            "{\"replaced\": true}\n"
        );

        // Restore original and test competing .bak creation (must never clobber).
        std::fs::write(&target, original).unwrap();
        let bak = backup_path(&target);
        let resolved2 = atomic::resolve_target(&target).unwrap();
        let result = atomic::apply_file_write(
            &resolved2,
            "settings.jsonc",
            |before| upsert(Format::Jsonc, before, "context_servers.vlie", &entry),
            |_| {
                std::fs::write(&bak, "pre-existing backup\n")?;
                Ok(())
            },
        )
        .unwrap();
        assert!(result.changed);
        assert!(result.backup_created.is_none());
        assert_eq!(
            std::fs::read_to_string(&bak).unwrap(),
            "pre-existing backup\n"
        );
    }

    #[cfg(unix)]
    #[test]
    fn apply_file_preserves_unix_permissions_follows_symlinks_and_surfaces_io_errors() {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real.json");
        let original = "{\n  \"mcpServers\": {}\n}\n";
        std::fs::write(&real, original).unwrap();
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o640)).unwrap();

        let link = dir.path().join("link.json");
        std::os::unix::fs::symlink(&real, &link).unwrap();

        let entry = sample_entry();
        let res = apply_file(
            &link,
            Format::Json,
            PatchOp::Upsert {
                key_path: "mcpServers.vlie",
                entry: &entry,
            },
            ApplyMode::Write,
        )
        .unwrap();
        assert!(res.changed);
        // Symlink itself must remain a symlink pointing to `real`.
        assert!(
            std::fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(
            std::fs::metadata(&real).unwrap().permissions().mode() & 0o777,
            0o640
        );
        assert_eq!(res.backup_created, Some(backup_path(&real)));
        assert_eq!(
            read(
                Format::Json,
                &std::fs::read_to_string(&real).unwrap(),
                "mcpServers.vlie"
            )
            .unwrap(),
            Some(entry.clone())
        );

        // Passing a directory surfaces an Io error instead of treating it as missing.
        let err = apply_file(
            dir.path(),
            Format::Json,
            PatchOp::Upsert {
                key_path: "mcpServers.vlie",
                entry: &entry,
            },
            ApplyMode::DryRun,
        );
        assert!(matches!(err, Err(PatchError::Io { .. })));
    }

    #[test]
    fn format_from_path_recognizes_supported_extensions() {
        assert_eq!(Format::from_path(Path::new("a.json")), Some(Format::Json));
        assert_eq!(Format::from_path(Path::new("a.JSONC")), Some(Format::Jsonc));
        assert_eq!(Format::from_path(Path::new("a.toml")), Some(Format::Toml));
        assert_eq!(Format::from_path(Path::new("a.yaml")), Some(Format::Yaml));
        assert_eq!(Format::from_path(Path::new("a.yml")), Some(Format::Yaml));
        assert_eq!(Format::from_path(Path::new("a.txt")), None);
        assert_eq!(Format::from_path(Path::new("no_ext")), None);
    }
}
