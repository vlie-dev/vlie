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
mod file;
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
pub use self::atomic::resolve_dangling_symlink;
pub use self::file::ApplyMode;
pub use self::file::FilePatchResult;
pub use self::file::PatchOp;
pub use self::file::apply_file;
pub use self::file::backup_target;
pub use self::file::commit;
pub use self::file::commit_with;
pub(crate) use self::file::commit_with_permissions;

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

/// Adds or removes an exact JSON array entry while retaining neighboring nodes.
///
/// # Errors
/// Returns a patch error if the key segments or target array are invalid.
pub fn edit_json_array(
    doc: &str,
    segments: &[&str],
    entry: &Value,
    install: bool,
) -> Result<String, PatchError> {
    validate_segments(segments)?;
    json::edit_array(Format::Jsonc, doc, segments, entry, install)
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
