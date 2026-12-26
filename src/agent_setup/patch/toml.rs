// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! TOML format-preserving patch backend backed by `toml_edit`.

use serde_json::Map;
use serde_json::Number;
use serde_json::Value;
use toml_edit::Array;
use toml_edit::DocumentMut;
use toml_edit::InlineTable;
use toml_edit::Item;
use toml_edit::Table;
use toml_edit::TableLike;
use toml_edit::Value as TomlValue;

use super::Format;
use super::PatchError;

fn parse_doc(doc: &str) -> Result<DocumentMut, PatchError> {
    doc.parse::<DocumentMut>().map_err(|err| PatchError::Parse {
        format: Format::Toml,
        message: err.to_string(),
    })
}

pub(super) fn read(
    doc: &str,
    _key_path: &str,
    segments: &[&str],
) -> Result<Option<Value>, PatchError> {
    if doc.trim().is_empty() {
        return Ok(None);
    }
    let parsed = parse_doc(doc)?;
    let mut current: &Item = parsed.as_item();
    for &seg in segments {
        let Some(table) = current.as_table_like() else {
            return Ok(None);
        };
        let Some(next) = table.get(seg) else {
            return Ok(None);
        };
        current = next;
    }
    item_to_json(current)
}

pub(super) fn upsert(
    doc: &str,
    key_path: &str,
    segments: &[&str],
    entry: &Value,
) -> Result<String, PatchError> {
    validate_value(entry)?;
    let mut parsed = parse_doc(doc)?;
    let (leaf, parents) = segments
        .split_last()
        .expect("invariant: split_key_path ensures non-empty segments");

    if existing_item_matches(&parsed, segments, entry) {
        return Ok(doc.to_owned());
    }

    let mut table: &mut dyn TableLike = parsed.as_table_mut();
    let mut inside_inline = false;
    for &seg in parents {
        if !table.contains_key(seg) {
            let mut implicit = Table::new();
            implicit.set_implicit(true);
            table.insert(seg, Item::Table(implicit));
        }
        let item = table
            .get_mut(seg)
            .expect("invariant: key was just verified or inserted");
        if item.is_inline_table() {
            inside_inline = true;
        }
        table = item
            .as_table_like_mut()
            .ok_or_else(|| PatchError::NotAnObject {
                format: Format::Toml,
                key_path: key_path.to_owned(),
                segment: seg.to_owned(),
            })?;
    }

    let mut item = json_to_item(entry, inside_inline)?;
    if let (Some(Item::Table(existing)), Item::Table(replacement)) = (table.get(leaf), &mut item) {
        // Preserve leading comments and spacing attached to an existing table header.
        *replacement.decor_mut() = existing.decor().clone();
    }
    table.insert(leaf, item);
    Ok(parsed.to_string())
}

pub(super) fn remove(doc: &str, _key_path: &str, segments: &[&str]) -> Result<String, PatchError> {
    if doc.trim().is_empty() {
        return Ok(doc.to_owned());
    }
    let mut parsed = parse_doc(doc)?;
    let (leaf, parents) = segments
        .split_last()
        .expect("invariant: split_key_path ensures non-empty segments");

    let mut table: &mut dyn TableLike = parsed.as_table_mut();
    for &seg in parents {
        let Some(item) = table.get_mut(seg) else {
            return Ok(doc.to_owned());
        };
        let Some(next) = item.as_table_like_mut() else {
            return Ok(doc.to_owned());
        };
        table = next;
    }

    if table.remove(leaf).is_some() {
        Ok(parsed.to_string())
    } else {
        Ok(doc.to_owned())
    }
}

fn existing_item_matches(parsed: &DocumentMut, segments: &[&str], entry: &Value) -> bool {
    let mut current: &Item = parsed.as_item();
    for &seg in segments {
        let Some(table) = current.as_table_like() else {
            return false;
        };
        let Some(next) = table.get(seg) else {
            return false;
        };
        current = next;
    }
    match item_to_json(current) {
        Ok(Some(existing)) => &existing == entry,
        Ok(None) | Err(_) => false,
    }
}

fn validate_value(value: &Value) -> Result<(), PatchError> {
    let _ = json_to_toml_value(value)?;
    Ok(())
}

fn item_to_json(item: &Item) -> Result<Option<Value>, PatchError> {
    match item {
        Item::None => Ok(None),
        Item::Value(v) => toml_value_to_json(v).map(Some),
        Item::Table(t) => table_like_to_json(t).map(Some),
        Item::ArrayOfTables(arr) => {
            let mut items = Vec::with_capacity(arr.len());
            for table in arr.iter() {
                items.push(table_like_to_json(table)?);
            }
            Ok(Some(Value::Array(items)))
        }
    }
}

fn table_like_to_json(table: &dyn TableLike) -> Result<Value, PatchError> {
    let mut map = Map::new();
    for (k, v) in table.iter() {
        if let Some(json) = item_to_json(v)? {
            map.insert(k.to_owned(), json);
        }
    }
    Ok(Value::Object(map))
}

fn toml_value_to_json(value: &TomlValue) -> Result<Value, PatchError> {
    match value {
        TomlValue::String(s) => Ok(Value::String(s.value().clone())),
        TomlValue::Integer(i) => Ok(Value::Number(Number::from(*i.value()))),
        TomlValue::Float(f) => Number::from_f64(*f.value())
            .map(Value::Number)
            .ok_or_else(|| PatchError::UnsupportedValue {
                format: Format::Toml,
                reason: "TOML non-finite float cannot be represented as JSON".to_owned(),
            }),
        TomlValue::Boolean(b) => Ok(Value::Bool(*b.value())),
        TomlValue::Datetime(_) => Err(PatchError::UnsupportedValue {
            format: Format::Toml,
            reason: "TOML datetime cannot be represented as a JSON value".to_owned(),
        }),
        TomlValue::Array(arr) => {
            let mut items = Vec::with_capacity(arr.len());
            for elem in arr.iter() {
                items.push(toml_value_to_json(elem)?);
            }
            Ok(Value::Array(items))
        }
        TomlValue::InlineTable(t) => table_like_to_json(t),
    }
}

fn json_to_item(value: &Value, inside_inline: bool) -> Result<Item, PatchError> {
    match value {
        Value::Object(map) if !inside_inline => {
            let mut table = Table::new();
            for (k, v) in map {
                table.insert(k, Item::Value(json_to_toml_value(v)?));
            }
            Ok(Item::Table(table))
        }
        _ => Ok(Item::Value(json_to_toml_value(value)?)),
    }
}

fn json_to_toml_value(value: &Value) -> Result<TomlValue, PatchError> {
    match value {
        Value::Null => Err(PatchError::UnsupportedValue {
            format: Format::Toml,
            reason: "TOML does not support null values".to_owned(),
        }),
        Value::Bool(b) => Ok(TomlValue::from(*b)),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Ok(TomlValue::from(i))
            } else if let Some(u) = n.as_u64() {
                if let Ok(i) = i64::try_from(u) {
                    Ok(TomlValue::from(i))
                } else {
                    Err(PatchError::UnsupportedValue {
                        format: Format::Toml,
                        reason: format!("integer `{u}` exceeds TOML 64-bit signed range"),
                    })
                }
            } else if let Some(f) = n.as_f64() {
                Ok(TomlValue::from(f))
            } else {
                Err(PatchError::UnsupportedValue {
                    format: Format::Toml,
                    reason: format!("unsupported numeric literal `{n}`"),
                })
            }
        }
        Value::String(s) => Ok(TomlValue::from(s.as_str())),
        Value::Array(items) => {
            let mut arr = Array::new();
            for item in items {
                arr.push(json_to_toml_value(item)?);
            }
            Ok(TomlValue::Array(arr))
        }
        Value::Object(map) => {
            let mut inline = InlineTable::new();
            for (k, v) in map {
                inline.insert(k, json_to_toml_value(v)?);
            }
            Ok(TomlValue::InlineTable(inline))
        }
    }
}
