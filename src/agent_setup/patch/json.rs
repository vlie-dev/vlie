// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! JSON and JSONC format-preserving patch backend backed by `jsonc-parser`.
//!
//! Multiline objects are edited via `jsonc-parser`'s CST to preserve comments,
//! indentation, and trailing commas. Compact single-line objects are spliced
//! in place using AST byte spans so adding, updating, or removing one entry
//! never reformats unrelated bytes.

use jsonc_parser::CollectOptions;
use jsonc_parser::CommentCollectionStrategy;
use jsonc_parser::ParseOptions;
use jsonc_parser::ast;
use jsonc_parser::common::Ranged as _;
use jsonc_parser::cst::CstInputValue;
use jsonc_parser::cst::CstObject;
use jsonc_parser::cst::CstObjectProp;
use jsonc_parser::cst::CstRootNode;
use serde_json::Value;

use super::Format;
use super::PatchError;

fn parse_options(format: Format) -> ParseOptions {
    let allow_jsonc = format == Format::Jsonc;
    ParseOptions {
        allow_comments: allow_jsonc,
        allow_trailing_commas: allow_jsonc,
        ..ParseOptions::default()
    }
}

fn validate_strict_json(format: Format, doc: &str) -> Result<(), PatchError> {
    if format == Format::Json && !doc.trim().is_empty() {
        serde_json::from_str::<Value>(doc).map_err(|err| PatchError::Parse {
            format,
            message: err.to_string(),
        })?;
    }
    Ok(())
}

fn parse_root(format: Format, doc: &str) -> Result<CstRootNode, PatchError> {
    validate_strict_json(format, doc)?;
    CstRootNode::parse(doc, &parse_options(format)).map_err(|err| PatchError::Parse {
        format,
        message: err.to_string(),
    })
}

fn parse_ast<'a>(format: Format, doc: &'a str) -> Result<Option<ast::Value<'a>>, PatchError> {
    validate_strict_json(format, doc)?;
    let result = jsonc_parser::parse_to_ast(
        doc,
        &CollectOptions {
            comments: CommentCollectionStrategy::Off,
            tokens: false,
        },
        &parse_options(format),
    )
    .map_err(|err| PatchError::Parse {
        format,
        message: err.to_string(),
    })?;
    Ok(result.value)
}

fn find_unique_cst_prop(
    format: Format,
    obj: &CstObject,
    key_path: &str,
    segment: &str,
) -> Result<Option<CstObjectProp>, PatchError> {
    let mut found: Option<CstObjectProp> = None;
    for prop in obj.properties() {
        if prop.decoded_name().as_deref() == Some(segment) {
            if found.is_some() {
                return Err(PatchError::DuplicateKey {
                    format,
                    key_path: key_path.to_owned(),
                    segment: segment.to_owned(),
                });
            }
            found = Some(prop);
        }
    }
    Ok(found)
}

fn find_unique_ast_prop<'a, 'b>(
    format: Format,
    obj: &'b ast::Object<'a>,
    key_path: &str,
    segment: &str,
) -> Result<Option<(usize, &'b ast::ObjectProp<'a>)>, PatchError> {
    let mut found: Option<(usize, &'b ast::ObjectProp<'a>)> = None;
    for (idx, prop) in obj.properties.iter().enumerate() {
        if prop.name.as_str() == segment {
            if found.is_some() {
                return Err(PatchError::DuplicateKey {
                    format,
                    key_path: key_path.to_owned(),
                    segment: segment.to_owned(),
                });
            }
            found = Some((idx, prop));
        }
    }
    Ok(found)
}

pub(super) fn read(
    format: Format,
    doc: &str,
    key_path: &str,
    segments: &[&str],
) -> Result<Option<Value>, PatchError> {
    if doc.trim().is_empty() {
        return Ok(None);
    }
    let root = parse_root(format, doc)?;
    let Some(root_val) = root.value() else {
        return Ok(None);
    };
    let Some(mut obj) = root_val.as_object() else {
        return Err(PatchError::NotAnObject {
            format,
            key_path: key_path.to_owned(),
            segment: "<root>".to_owned(),
        });
    };

    let (leaf, parents) = segments
        .split_last()
        .expect("invariant: split_key_path ensures non-empty segments");
    for &seg in parents {
        let Some(prop) = find_unique_cst_prop(format, &obj, key_path, seg)? else {
            return Ok(None);
        };
        let Some(child) = prop.object_value() else {
            return Ok(None);
        };
        obj = child;
    }

    let Some(prop) = find_unique_cst_prop(format, &obj, key_path, leaf)? else {
        return Ok(None);
    };
    let Some(val) = prop.value() else {
        return Ok(None);
    };
    Ok(val.to_serde_value())
}

pub(super) fn edit_array(
    format: Format,
    doc: &str,
    segments: &[&str],
    entry: &Value,
    install: bool,
) -> Result<String, PatchError> {
    let key_path = segments.join(".");
    if read(format, doc, &key_path, segments)?.is_none() {
        return if install {
            upsert(
                format,
                doc,
                &key_path,
                segments,
                &Value::Array(vec![entry.clone()]),
            )
        } else {
            Ok(doc.to_owned())
        };
    }
    let root = parse_root(format, doc)?;
    let mut value = root.value();
    for &segment in segments {
        value = match value.and_then(|node| node.as_object()) {
            Some(object) => find_unique_cst_prop(format, &object, &key_path, segment)?
                .and_then(|prop| prop.value()),
            None => None,
        };
    }
    let array = value
        .and_then(|node| node.as_array())
        .ok_or_else(|| PatchError::Parse {
            format,
            message: format!("{key_path} must contain an array"),
        })?;
    let matching: Vec<_> = array
        .elements()
        .into_iter()
        .filter(|node| node.to_serde_value().as_ref() == Some(entry))
        .collect();
    if install && matching.is_empty() {
        array.append(value_to_cst(entry));
    } else if !install {
        for node in matching {
            node.remove();
        }
    }
    Ok(root.to_string())
}

pub(super) fn upsert(
    format: Format,
    doc: &str,
    key_path: &str,
    segments: &[&str],
    entry: &Value,
) -> Result<String, PatchError> {
    if !doc.trim().is_empty()
        && let Some(patched) = try_compact_upsert(format, doc, key_path, segments, entry)?
    {
        return Ok(patched);
    }

    let was_empty = doc.trim().is_empty();
    let root = if was_empty {
        parse_root(format, "{}\n")?
    } else {
        parse_root(format, doc)?
    };

    let mut obj = match root.value() {
        Some(node) => node.as_object().ok_or_else(|| PatchError::NotAnObject {
            format,
            key_path: key_path.to_owned(),
            segment: "<root>".to_owned(),
        })?,
        None => root
            .object_value_or_create()
            .ok_or_else(|| PatchError::NotAnObject {
                format,
                key_path: key_path.to_owned(),
                segment: "<root>".to_owned(),
            })?,
    };

    let (leaf, parents) = segments
        .split_last()
        .expect("invariant: split_key_path ensures non-empty segments");
    for &seg in parents {
        obj = ensure_child_object(format, &obj, key_path, seg)?;
    }

    let cst_value = value_to_cst(entry);
    if let Some(prop) = find_unique_cst_prop(format, &obj, key_path, leaf)? {
        prop.set_value(cst_value);
    } else {
        obj.append(leaf, cst_value);
    }

    Ok(root.to_string())
}

pub(super) fn remove(
    format: Format,
    doc: &str,
    key_path: &str,
    segments: &[&str],
) -> Result<String, PatchError> {
    if doc.trim().is_empty() {
        return Ok(doc.to_owned());
    }
    if let Some(patched) = try_compact_remove(format, doc, key_path, segments)? {
        return Ok(patched);
    }

    let root = parse_root(format, doc)?;
    let Some(root_val) = root.value() else {
        return Ok(doc.to_owned());
    };
    let Some(mut obj) = root_val.as_object() else {
        return Err(PatchError::NotAnObject {
            format,
            key_path: key_path.to_owned(),
            segment: "<root>".to_owned(),
        });
    };

    let (leaf, parents) = segments
        .split_last()
        .expect("invariant: split_key_path ensures non-empty segments");
    for &seg in parents {
        let Some(prop) = find_unique_cst_prop(format, &obj, key_path, seg)? else {
            return Ok(doc.to_owned());
        };
        let Some(child) = prop.object_value() else {
            return Ok(doc.to_owned());
        };
        obj = child;
    }

    if let Some(prop) = find_unique_cst_prop(format, &obj, key_path, leaf)? {
        prop.remove();
        Ok(root.to_string())
    } else {
        Ok(doc.to_owned())
    }
}

/// Handles `upsert` by byte splicing when the target parent object is compact
/// (single-line), avoiding `CstObject::append`'s `ensure_multiline` reformat.
fn try_compact_upsert(
    format: Format,
    doc: &str,
    key_path: &str,
    segments: &[&str],
    entry: &Value,
) -> Result<Option<String>, PatchError> {
    let Some(root_val) = parse_ast(format, doc)? else {
        return Ok(None);
    };
    let ast::Value::Object(ref root_obj) = root_val else {
        return Err(PatchError::NotAnObject {
            format,
            key_path: key_path.to_owned(),
            segment: "<root>".to_owned(),
        });
    };
    let mut obj = root_obj;

    let mut depth = 0;
    while depth + 1 < segments.len() {
        let seg = segments[depth];
        let Some((_, prop)) = find_unique_ast_prop(format, obj, key_path, seg)? else {
            break;
        };
        let ast::Value::Object(ref child) = prop.value else {
            return Err(PatchError::NotAnObject {
                format,
                key_path: key_path.to_owned(),
                segment: seg.to_owned(),
            });
        };
        obj = child;
        depth += 1;
    }

    let obj_slice = &doc[obj.range.start..obj.range.end];
    if obj_slice.contains('\n') {
        return Ok(None);
    }

    let insert_key = segments[depth];
    let remaining = &segments[depth + 1..];

    if remaining.is_empty()
        && let Some((_, prop)) = find_unique_ast_prop(format, obj, key_path, insert_key)?
    {
        let val_range = prop.value.range();
        let compact_val = serialize_compact_value(entry)?;
        let mut out = String::with_capacity(doc.len() + compact_val.len());
        out.push_str(&doc[..val_range.start]);
        out.push_str(&compact_val);
        out.push_str(&doc[val_range.end..]);
        return Ok(Some(out));
    }

    let value_to_insert = build_nested_value(remaining, entry);
    let key_json = serialize_compact_string(insert_key)?;
    let val_json = serialize_compact_value(&value_to_insert)?;
    let (colon_sep, comma_sep) = detect_compact_separators(doc, obj);

    let close_brace = obj.range.end.saturating_sub(1);
    let mut out = String::with_capacity(doc.len() + key_json.len() + val_json.len() + 8);
    if let Some(last) = obj.properties.last() {
        let after_last = last.range.end;
        let tail = &doc[after_last..close_brace];
        if let Some(comma_offset) = find_separator_comma(tail) {
            let insert_at = after_last + comma_offset + 1;
            out.push_str(&doc[..insert_at]);
            out.push_str(comma_sep);
            out.push_str(&key_json);
            out.push_str(colon_sep);
            out.push_str(&val_json);
            out.push(',');
            out.push_str(&doc[insert_at..]);
        } else {
            out.push_str(&doc[..after_last]);
            out.push(',');
            out.push_str(comma_sep);
            out.push_str(&key_json);
            out.push_str(colon_sep);
            out.push_str(&val_json);
            out.push_str(&doc[after_last..]);
        }
    } else {
        out.push_str(&doc[..close_brace]);
        out.push_str(&key_json);
        out.push_str(colon_sep);
        out.push_str(&val_json);
        out.push_str(&doc[close_brace..]);
    }
    Ok(Some(out))
}

/// Handles `remove` by byte splicing when the target parent object is compact
/// (single-line), restoring the exact original bytes when an inserted entry is
/// removed.
fn try_compact_remove(
    format: Format,
    doc: &str,
    key_path: &str,
    segments: &[&str],
) -> Result<Option<String>, PatchError> {
    let Some(root_val) = parse_ast(format, doc)? else {
        return Ok(None);
    };
    let ast::Value::Object(ref root_obj) = root_val else {
        return Err(PatchError::NotAnObject {
            format,
            key_path: key_path.to_owned(),
            segment: "<root>".to_owned(),
        });
    };
    let mut obj = root_obj;

    let (leaf, parents) = segments
        .split_last()
        .expect("invariant: split_key_path ensures non-empty segments");
    for &seg in parents {
        let Some((_, prop)) = find_unique_ast_prop(format, obj, key_path, seg)? else {
            return Ok(Some(doc.to_owned()));
        };
        let ast::Value::Object(ref child) = prop.value else {
            return Ok(Some(doc.to_owned()));
        };
        obj = child;
    }

    let obj_slice = &doc[obj.range.start..obj.range.end];
    if obj_slice.contains('\n') {
        return Ok(None);
    }

    let Some((idx, prop)) = find_unique_ast_prop(format, obj, key_path, leaf)? else {
        return Ok(Some(doc.to_owned()));
    };

    let close_brace = obj.range.end.saturating_sub(1);
    let (cut_start, cut_end) = if obj.properties.len() == 1 {
        let tail = &doc[prop.range.end..close_brace];
        let end =
            find_separator_comma(tail).map_or(prop.range.end, |comma| prop.range.end + comma + 1);
        (prop.range.start, end)
    } else if idx > 0 {
        let prev = &obj.properties[idx - 1];
        let prev_gap = &doc[prev.range.end..prop.range.start];
        let prev_comma = find_separator_comma(prev_gap);
        let tail = &doc[prop.range.end..close_brace];
        if idx + 1 == obj.properties.len() {
            if let Some(comma) = find_separator_comma(tail) {
                // Keep the previous property's trivia and its separator comma
                // as the restored trailing comma.
                let start = prev_comma.map_or(prev.range.end, |c| prev.range.end + c + 1);
                (start, prop.range.end + comma + 1)
            } else {
                (prev.range.end, prop.range.end)
            }
        } else {
            let next = &obj.properties[idx + 1];
            let next_gap = &doc[prop.range.end..next.range.start];
            let next_comma = find_separator_comma(next_gap);
            match (prev_comma, next_comma) {
                (Some(pc), Some(nc)) => (prev.range.end + pc + 1, prop.range.end + nc + 1),
                _ => (prev.range.end, prop.range.end),
            }
        }
    } else {
        let next = &obj.properties[idx + 1];
        (prop.range.start, next.range.start)
    };

    let mut out = String::with_capacity(doc.len());
    out.push_str(&doc[..cut_start]);
    out.push_str(&doc[cut_end..]);
    Ok(Some(out))
}

/// Finds the byte offset of the first `,` in a single-line JSON/JSONC gap
/// outside any `/* ... */` block comment.
fn find_separator_comma(gap: &str) -> Option<usize> {
    let bytes = gap.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'*') {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            continue;
        }
        if bytes[i] == b',' {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn detect_compact_separators(doc: &str, obj: &ast::Object<'_>) -> (&'static str, &'static str) {
    let Some(first) = obj.properties.first() else {
        return (": ", " ");
    };
    let between_name_and_val = &doc[first.name.range().end..first.value.range().start];
    let has_space_after_colon = between_name_and_val
        .split_once(':')
        .is_some_and(|(_, after)| after.starts_with(' '));
    let colon_sep = if has_space_after_colon { ": " } else { ":" };
    let comma_sep = if has_space_after_colon { " " } else { "" };
    (colon_sep, comma_sep)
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

fn serialize_compact_value(value: &Value) -> Result<String, PatchError> {
    serde_json::to_string(value).map_err(|err| PatchError::UnsupportedValue {
        format: Format::Json,
        reason: err.to_string(),
    })
}

fn serialize_compact_string(text: &str) -> Result<String, PatchError> {
    serde_json::to_string(text).map_err(|err| PatchError::UnsupportedValue {
        format: Format::Json,
        reason: err.to_string(),
    })
}

fn ensure_child_object(
    format: Format,
    parent: &CstObject,
    key_path: &str,
    segment: &str,
) -> Result<CstObject, PatchError> {
    if let Some(prop) = find_unique_cst_prop(format, parent, key_path, segment)? {
        return prop.object_value().ok_or_else(|| PatchError::NotAnObject {
            format,
            key_path: key_path.to_owned(),
            segment: segment.to_owned(),
        });
    }
    parent
        .object_value_or_create(segment)
        .ok_or_else(|| PatchError::NotAnObject {
            format,
            key_path: key_path.to_owned(),
            segment: segment.to_owned(),
        })
}

fn value_to_cst(value: &Value) -> CstInputValue {
    match value {
        Value::Null => CstInputValue::Null,
        Value::Bool(b) => CstInputValue::Bool(*b),
        Value::Number(n) => CstInputValue::Number(n.to_string()),
        Value::String(s) => CstInputValue::String(s.clone()),
        Value::Array(items) => CstInputValue::Array(items.iter().map(value_to_cst).collect()),
        Value::Object(map) => CstInputValue::Object(
            map.iter()
                .map(|(k, v)| (k.clone(), value_to_cst(v)))
                .collect(),
        ),
    }
}
