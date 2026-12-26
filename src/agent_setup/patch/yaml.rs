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

pub(super) fn read_named_sequence(
    doc: &str,
    key_path: &str,
    seq_segments: &[&str],
    match_field: &str,
    match_value: &str,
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

    for &seg in seq_segments {
        let Some(next) = node.get(seg) else {
            return Ok(None);
        };
        node = next;
    }

    let Some(seq) = node.as_sequence() else {
        let leaf = seq_segments.last().copied().unwrap_or("<root>");
        return Err(PatchError::NotAnObject {
            format: Format::Yaml,
            key_path: key_path.to_owned(),
            segment: leaf.to_owned(),
        });
    };

    for item in seq.iter() {
        if item_matches_field(item, match_field, match_value) {
            let value: Value = item.deserialize().map_err(|err| PatchError::Parse {
                format: Format::Yaml,
                message: err.to_string(),
            })?;
            return Ok(Some(value));
        }
    }
    Ok(None)
}

pub(super) fn upsert_named_sequence(
    doc: &str,
    key_path: &str,
    seq_segments: &[&str],
    match_field: &str,
    match_value: &str,
    entry: &Value,
    empty_doc_defaults: &[(&str, &str)],
) -> Result<String, PatchError> {
    let mut parsed = parse_doc(doc)?;

    if is_empty_or_comments_only(doc) || parsed.root().is_none() {
        let root_val = build_empty_seq_doc(seq_segments, entry, empty_doc_defaults);
        parsed
            .set_root(&root_val)
            .map_err(|err| PatchError::Parse {
                format: Format::Yaml,
                message: err.to_string(),
            })?;
        return Ok(parsed.to_string());
    }

    let Some(root) = parsed.root() else {
        unreachable!("checked parsed.root().is_none() above");
    };
    if root.as_mapping().is_none() {
        return Err(PatchError::NotAnObject {
            format: Format::Yaml,
            key_path: key_path.to_owned(),
            segment: "<root>".to_owned(),
        });
    }

    let (leaf, parents) = seq_segments
        .split_last()
        .expect("invariant: validate_segments ensures non-empty segments");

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
            let remaining = &seq_segments[idx + 1..];
            let nested = build_nested_value(remaining, &Value::Array(vec![entry.clone()]));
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

    let leaf_node_opt = current
        .get()
        .map_err(|err| PatchError::Parse {
            format: Format::Yaml,
            message: err.to_string(),
        })?
        .get(*leaf);

    let Some(leaf_ref) = leaf_node_opt else {
        current
            .insert(*leaf, Value::Array(vec![entry.clone()]))
            .map_err(|err| PatchError::Parse {
                format: Format::Yaml,
                message: err.to_string(),
            })?;
        return Ok(parsed.to_string());
    };

    let Some(seq) = leaf_ref.as_sequence() else {
        return Err(PatchError::NotAnObject {
            format: Format::Yaml,
            key_path: key_path.to_owned(),
            segment: (*leaf).to_owned(),
        });
    };

    let matched_index = seq
        .iter()
        .enumerate()
        .find_map(|(idx, item)| item_matches_field(item, match_field, match_value).then_some(idx));

    let mut seq_mut = current.get_mut(*leaf).map_err(|err| PatchError::Parse {
        format: Format::Yaml,
        message: err.to_string(),
    })?;

    if let Some(idx) = matched_index {
        let mut item_mut = seq_mut
            .get_index_mut(idx)
            .map_err(|err| PatchError::Parse {
                format: Format::Yaml,
                message: err.to_string(),
            })?;
        item_mut.set(entry).map_err(|err| PatchError::Parse {
            format: Format::Yaml,
            message: err.to_string(),
        })?;
    } else {
        seq_mut.push(entry).map_err(|err| PatchError::Parse {
            format: Format::Yaml,
            message: err.to_string(),
        })?;
    }

    Ok(parsed.to_string())
}

pub(super) fn remove_named_sequence(
    doc: &str,
    key_path: &str,
    seq_segments: &[&str],
    match_field: &str,
    match_value: &str,
) -> Result<String, PatchError> {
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

    let (leaf, parents) = seq_segments
        .split_last()
        .expect("invariant: validate_segments ensures non-empty segments");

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

    let matched_index = {
        let parent_ref = current.get().map_err(|err| PatchError::Parse {
            format: Format::Yaml,
            message: err.to_string(),
        })?;
        let Some(leaf_ref) = parent_ref.get(*leaf) else {
            return Ok(doc.to_owned());
        };
        let Some(seq) = leaf_ref.as_sequence() else {
            return Err(PatchError::NotAnObject {
                format: Format::Yaml,
                key_path: key_path.to_owned(),
                segment: (*leaf).to_owned(),
            });
        };
        seq.iter().enumerate().find_map(|(idx, item)| {
            item_matches_field(item, match_field, match_value).then_some(idx)
        })
    };

    let Some(idx) = matched_index else {
        return Ok(doc.to_owned());
    };

    let mut seq_mut = current.get_mut(*leaf).map_err(|err| PatchError::Parse {
        format: Format::Yaml,
        message: err.to_string(),
    })?;
    let _ = seq_mut.remove_at(idx).map_err(|err| PatchError::Parse {
        format: Format::Yaml,
        message: err.to_string(),
    })?;
    Ok(parsed.to_string())
}

fn item_matches_field(item: oneyaml::NodeRef<'_>, field: &str, expected: &str) -> bool {
    let Some(field_node) = item.get(field) else {
        return false;
    };
    matches!(
        field_node.deserialize::<Value>(),
        Ok(Value::String(val)) if val == expected
    )
}

fn build_empty_seq_doc(
    seq_segments: &[&str],
    entry: &Value,
    empty_doc_defaults: &[(&str, &str)],
) -> Value {
    let mut nested = build_nested_value(seq_segments, &Value::Array(vec![entry.clone()]));
    if let Value::Object(map) = &mut nested {
        for &(k, v) in empty_doc_defaults {
            map.entry(k.to_owned())
                .or_insert_with(|| Value::String(v.to_owned()));
        }
    }
    nested
}
