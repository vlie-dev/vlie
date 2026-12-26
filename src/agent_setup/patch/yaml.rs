// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! YAML 1.2 format-preserving patch backend backed by `oneyaml`.

use oneyaml::Document;
use serde_json::Value;

use super::Format;
use super::PatchError;

fn parse_doc(doc: &str) -> Result<Document, PatchError> {
    Document::parse(doc).map_err(|err| PatchError::Parse {
        format: Format::Yaml,
        message: err.to_string(),
    })
}

/// Returns `true` when the document contains only whitespace and `#` comment
/// lines, distinguishing an empty file from an explicit `null` or `~` root.
fn is_empty_or_comments_only(doc: &str) -> bool {
    doc.lines().all(|line| {
        let trimmed = line.trim();
        trimmed.is_empty() || trimmed.starts_with('#')
    })
}

pub(super) fn read(
    doc: &str,
    key_path: &str,
    segments: &[&str],
) -> Result<Option<Value>, PatchError> {
    if is_empty_or_comments_only(doc) {
        return Ok(None);
    }
    let parsed = parse_doc(doc)?;
    let Some(mut node) = parsed.root() else {
        return Ok(None);
    };
    if node.as_mapping().is_none() {
        return Err(PatchError::NotAnObject {
            format: Format::Yaml,
            key_path: key_path.to_owned(),
            segment: "<root>".to_owned(),
        });
    }

    for &seg in segments {
        let Some(next) = node.get(seg) else {
            return Ok(None);
        };
        node = next;
    }

    let value: Value = node.deserialize().map_err(|err| PatchError::Parse {
        format: Format::Yaml,
        message: err.to_string(),
    })?;
    Ok(Some(value))
}

pub(super) fn upsert(
    doc: &str,
    key_path: &str,
    segments: &[&str],
    entry: &Value,
) -> Result<String, PatchError> {
    let mut parsed = parse_doc(doc)?;

    if is_empty_or_comments_only(doc) {
        let nested = build_nested_value(segments, entry);
        parsed.set_root(&nested).map_err(|err| PatchError::Parse {
            format: Format::Yaml,
            message: err.to_string(),
        })?;
        return Ok(parsed.to_string());
    }

    let Some(root) = parsed.root() else {
        let nested = build_nested_value(segments, entry);
        parsed.set_root(&nested).map_err(|err| PatchError::Parse {
            format: Format::Yaml,
            message: err.to_string(),
        })?;
        return Ok(parsed.to_string());
    };
    if root.as_mapping().is_none() {
        return Err(PatchError::NotAnObject {
            format: Format::Yaml,
            key_path: key_path.to_owned(),
            segment: "<root>".to_owned(),
        });
    }

    let (leaf, parents) = segments
        .split_last()
        .expect("invariant: split_key_path ensures non-empty segments");

    let mut current = parsed.root_mut().map_err(|err| PatchError::Parse {
        format: Format::Yaml,
        message: err.to_string(),
    })?;

    for (idx, &seg) in parents.iter().enumerate() {
        let exists = current
            .get()
            .map_err(|err| PatchError::Parse {
                format: Format::Yaml,
                message: err.to_string(),
            })?
            .get(seg)
            .is_some();

        if !exists {
            let remaining = &segments[idx + 1..];
            let nested = build_nested_value(remaining, entry);
            current
                .insert(seg, &nested)
                .map_err(|err| PatchError::Parse {
                    format: Format::Yaml,
                    message: err.to_string(),
                })?;
            return Ok(parsed.to_string());
        }

        let is_mapping = current
            .get()
            .map_err(|err| PatchError::Parse {
                format: Format::Yaml,
                message: err.to_string(),
            })?
            .get(seg)
            .is_some_and(|child| child.as_mapping().is_some());
        if !is_mapping {
            return Err(PatchError::NotAnObject {
                format: Format::Yaml,
                key_path: key_path.to_owned(),
                segment: seg.to_owned(),
            });
        }

        current = current.get_mut(seg).map_err(|err| PatchError::Parse {
            format: Format::Yaml,
            message: err.to_string(),
        })?;
    }

    let leaf_exists = current
        .get()
        .map_err(|err| PatchError::Parse {
            format: Format::Yaml,
            message: err.to_string(),
        })?
        .get(*leaf)
        .is_some();

    if leaf_exists {
        let mut leaf_node = current.get_mut(*leaf).map_err(|err| PatchError::Parse {
            format: Format::Yaml,
            message: err.to_string(),
        })?;
        leaf_node.set(entry).map_err(|err| PatchError::Parse {
            format: Format::Yaml,
            message: err.to_string(),
        })?;
    } else {
        current
            .insert(*leaf, entry)
            .map_err(|err| PatchError::Parse {
                format: Format::Yaml,
                message: err.to_string(),
            })?;
    }

    Ok(parsed.to_string())
}

pub(super) fn remove(doc: &str, key_path: &str, segments: &[&str]) -> Result<String, PatchError> {
    if is_empty_or_comments_only(doc) {
        return Ok(doc.to_owned());
    }
    let mut parsed = parse_doc(doc)?;
    let Some(root) = parsed.root() else {
        return Ok(doc.to_owned());
    };
    if root.as_mapping().is_none() {
        return Err(PatchError::NotAnObject {
            format: Format::Yaml,
            key_path: key_path.to_owned(),
            segment: "<root>".to_owned(),
        });
    }

    let (leaf, parents) = segments
        .split_last()
        .expect("invariant: split_key_path ensures non-empty segments");

    let mut current = parsed.root_mut().map_err(|err| PatchError::Parse {
        format: Format::Yaml,
        message: err.to_string(),
    })?;
    for &seg in parents {
        let has_mapping = current
            .get()
            .map_err(|err| PatchError::Parse {
                format: Format::Yaml,
                message: err.to_string(),
            })?
            .get(seg)
            .is_some_and(|child| child.as_mapping().is_some());
        if !has_mapping {
            return Ok(doc.to_owned());
        }
        current = current.get_mut(seg).map_err(|err| PatchError::Parse {
            format: Format::Yaml,
            message: err.to_string(),
        })?;
    }

    let leaf_exists = current
        .get()
        .map_err(|err| PatchError::Parse {
            format: Format::Yaml,
            message: err.to_string(),
        })?
        .get(*leaf)
        .is_some();
    if !leaf_exists {
        return Ok(doc.to_owned());
    }

    let _ = current.remove(*leaf).map_err(|err| PatchError::Parse {
        format: Format::Yaml,
        message: err.to_string(),
    })?;
    Ok(parsed.to_string())
}

fn build_nested_value(segments: &[&str], leaf_value: &Value) -> Value {
    let mut acc = leaf_value.clone();
    for &seg in segments.iter().rev() {
        let mut map = serde_json::Map::new();
        map.insert(seg.to_owned(), acc);
        acc = Value::Object(map);
    }
    acc
}
