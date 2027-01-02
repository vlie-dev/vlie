// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The command line's JSON objects as Starlark values.

use serde_json::Value as Json;
use starlark::values::list::AllocList;
use starlark::values::structs::AllocStruct;
use starlark::values::{Heap, Value};

/// The order of the fields a script sees first. A JSON object's own order
/// depends on how `serde_json` was built, and a result keeps field order.
const FIELD_ORDER: &[&str] = &[
    "file",
    "title",
    "range",
    "start",
    "end",
    "line",
    "character",
    "severity",
    "code",
    "message",
];

/// Where the field `name` stands among an object's.
pub(crate) fn rank(name: &str) -> (usize, &str) {
    let known = FIELD_ORDER.iter().position(|&field| field == name);
    (known.unwrap_or(FIELD_ORDER.len()), name)
}

/// `json` as the structs, lists and scalars it is made of.
pub(crate) fn value<'v>(heap: Heap<'v>, json: &Json) -> Value<'v> {
    match json {
        Json::Null => Value::new_none(),
        Json::Bool(flag) => Value::new_bool(*flag),
        Json::Number(number) => {
            if let Some(int) = number.as_i64() {
                heap.alloc(int)
            } else if let Some(int) = number.as_u64() {
                heap.alloc(int)
            } else if let Some(float) = number.as_f64() {
                heap.alloc(float)
            } else {
                Value::new_none()
            }
        }

        Json::String(text) => heap.alloc(text.as_str()),
        Json::Array(items) => {
            let items: Vec<Value<'v>> = items.iter().map(|item| value(heap, item)).collect();
            heap.alloc(AllocList(items))
        }
        Json::Object(fields) => {
            let mut fields: Vec<(&str, &Json)> = fields
                .iter()
                .map(|(name, json)| (name.as_str(), json))
                .collect();
            fields.sort_by_key(|(name, _)| rank(name));
            let fields: Vec<(&str, Value<'v>)> = fields
                .into_iter()
                .map(|(name, json)| (name, value(heap, json)))
                .collect();
            heap.alloc(AllocStruct(fields))
        }
    }
}
