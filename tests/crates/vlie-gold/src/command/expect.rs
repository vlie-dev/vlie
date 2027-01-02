// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Text and structured command-output expectations.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use libtest_mimic::Failed;
use serde::Deserialize;
use serde_json::Value;

use super::fixture_path;

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct OutputExpectation {
    exact: Option<String>,
    same_as: Option<PathBuf>,
    contains_file: Option<PathBuf>,
    reference_lines: Option<ReferenceLines>,
    line_prefixes: Option<Vec<String>>,
    line_count: Option<usize>,
    #[serde(default)]
    line_counts: BTreeMap<String, usize>,
    #[serde(default)]
    substring_counts: BTreeMap<String, usize>,
    min_length: Option<usize>,
    max_length: Option<usize>,
    max_line_length: Option<usize>,
    starts_with: Option<String>,
    ends_with: Option<String>,
    aligned_substrings: Option<AlignedSubstrings>,
    #[serde(default)]
    lines_contain: Vec<String>,
    #[serde(default)]
    contains: Vec<String>,
    #[serde(default)]
    excludes: Vec<String>,
    #[serde(default)]
    without_diagnostic_codes: bool,
    json_contains: Option<Value>,
    json_lines: Option<Vec<Value>>,
    #[serde(default)]
    mixed_json_lines: bool,
    json_lines_contain: Option<Vec<Value>>,
    json_lines_exclude: Option<Vec<Value>>,
    json_lines_every: Option<Value>,
    json_lines_count: Option<usize>,
    #[serde(default)]
    json_line_counts: Vec<JsonLineCount>,
    #[serde(default)]
    json_lines_absent_fields: Vec<String>,
    #[serde(default)]
    json_lines_exclude_field: Vec<JsonLineField>,
    #[serde(default)]
    json_line_field_contains: Vec<JsonLineFieldContains>,
    #[serde(default)]
    json_array_lengths: BTreeMap<String, usize>,
    #[serde(default)]
    json_array_string_fields: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    json_field_contains: BTreeMap<String, String>,
    #[serde(default)]
    json_field_serialized_contains: BTreeMap<String, String>,
    #[serde(default)]
    json_field_same_as: Vec<JsonFieldReference>,
    #[serde(default)]
    json_field_values: BTreeMap<String, Value>,
    #[serde(default)]
    json_field_str_lengths: BTreeMap<String, usize>,
    #[serde(default)]
    json_fields_present: Vec<String>,
    #[serde(default)]
    json_fields_absent: Vec<String>,
    #[serde(default)]
    json_descendants_contain: Vec<Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct JsonFieldReference {
    pointer: String,
    file: PathBuf,
    reference_pointer: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct JsonLineCount {
    matches: Value,
    count: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct JsonLineFieldContains {
    matches: Value,
    pointer: String,
    contains: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct JsonLineField {
    matches: Value,
    pointer: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AlignedSubstrings {
    after: String,
    members: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReferenceLines {
    file: PathBuf,
    contains: Option<String>,
    take: Option<usize>,
}

impl OutputExpectation {
    pub(super) fn verify(
        &self,
        name: &str,
        bytes: &[u8],
        expand: impl Fn(&str) -> String,
        workspace: Option<&Path>,
    ) -> Result<(), Failed> {
        let output = std::str::from_utf8(bytes).map_err(|error| error.to_string())?;
        let mismatch = |reason: &str| Failed::from(format!("{name}: {reason}\n{output}"));
        self.verify_text(output, &expand)
            .map_err(|error| mismatch(&error))?;
        self.verify_json(output, &expand, workspace)
            .map_err(|error| mismatch(&error))?;
        self.verify_reference(output, workspace, &expand)
            .map_err(|error| mismatch(&error))
    }

    fn verify_text(&self, output: &str, expand: &impl Fn(&str) -> String) -> Result<(), String> {
        if let Some(expected) = &self.exact
            && expand(expected) != output
        {
            return Err(format!("expected {expected:?}"));
        }
        if let Some(prefixes) = &self.line_prefixes {
            let lines: Vec<_> = output.lines().collect();
            if lines.len() != prefixes.len()
                || !lines
                    .iter()
                    .zip(prefixes)
                    .all(|(line, prefix)| line.starts_with(&expand(prefix)))
            {
                return Err(format!("expected line prefixes {prefixes:?}"));
            }
        }
        if let Some(count) = self.line_count
            && output.lines().count() != count
        {
            return Err(format!("expected {count} lines"));
        }
        for (text, count) in &self.line_counts {
            let text = expand(text);
            if output.lines().filter(|line| line.contains(&text)).count() != *count {
                return Err(format!("expected {count} lines containing {text:?}"));
            }
        }
        for (text, count) in &self.substring_counts {
            if output.matches(&expand(text)).count() != *count {
                return Err(format!("expected {count} occurrences of {text:?}"));
            }
        }
        let length = output.len();
        if self.min_length.is_some_and(|minimum| length < minimum)
            || self.max_length.is_some_and(|maximum| length > maximum)
        {
            return Err("output length is outside the expected bounds".into());
        }
        if let Some(maximum) = self.max_line_length
            && output.lines().any(|line| line.chars().count() > maximum)
        {
            return Err(format!("expected every line at most {maximum} characters"));
        }
        if let Some(prefix) = &self.starts_with
            && !output.starts_with(&expand(prefix))
        {
            return Err(format!("expected prefix {prefix:?}"));
        }
        if let Some(alignment) = &self.aligned_substrings {
            let after = output
                .split_once(&expand(&alignment.after))
                .ok_or_else(|| format!("missing alignment marker {:?}", alignment.after))?
                .1;
            let mut columns = alignment.members.iter().map(|member| {
                after
                    .lines()
                    .find_map(|line| line.find(&expand(member)))
                    .ok_or_else(|| format!("missing aligned substring {member:?}"))
            });
            let column = columns.next().ok_or("alignment has no members")??;
            for next in columns {
                if next? != column {
                    return Err("expected aligned substrings".into());
                }
            }
        }
        if let Some(suffix) = &self.ends_with
            && !output.ends_with(&expand(suffix))
        {
            return Err(format!("expected suffix {suffix:?}"));
        }
        for line in &self.lines_contain {
            let expected = expand(line);
            if !output.lines().any(|actual| actual == expected) {
                return Err(format!("expected complete line {line:?}"));
            }
        }
        for text in &self.contains {
            if !output.contains(&expand(text)) {
                return Err(format!("expected {text:?}"));
            }
        }
        for text in &self.excludes {
            if output.contains(&expand(text)) {
                return Err(format!("unexpected {text:?}"));
            }
        }
        if self.without_diagnostic_codes
            && output
                .split(|c: char| !c.is_ascii_alphanumeric())
                .any(|word| {
                    word.len() == 6
                        && word.starts_with(['J', 'K'])
                        && word[1..].bytes().all(|byte| byte.is_ascii_digit())
                })
        {
            return Err("unexpected diagnostic code".into());
        }
        Ok(())
    }

    fn verify_reference(
        &self,
        output: &str,
        workspace: Option<&Path>,
        expand: &impl Fn(&str) -> String,
    ) -> Result<(), String> {
        let read = |file: &Path| -> Result<String, String> {
            let workspace = workspace.ok_or("reference expectation has no workspace")?;
            let path = fixture_path(workspace, file).map_err(|error| format!("{error:?}"))?;
            std::fs::read_to_string(path).map_err(|error| error.to_string())
        };
        if let Some(file) = &self.same_as
            && output != read(file)?
        {
            return Err(format!("expected same output as {file:?}"));
        }
        if let Some(file) = &self.contains_file {
            let text = read(file)?;
            if text.is_empty() || !output.contains(&text) {
                return Err(format!("expected text from {file:?}"));
            }
        }
        if let Some(reference) = &self.reference_lines {
            let text = read(&reference.file)?;
            let wanted = reference.contains.as_ref().map(|text| expand(text));
            let lines = text
                .lines()
                .filter(|line| wanted.as_ref().is_none_or(|part| line.contains(part)))
                .take(reference.take.unwrap_or(usize::MAX));
            if !output.lines().eq(lines) {
                return Err(format!("expected selected lines of {:?}", reference.file));
            }
        }
        Ok(())
    }

    fn verify_json(
        &self,
        output: &str,
        expand: &impl Fn(&str) -> String,
        workspace: Option<&Path>,
    ) -> Result<(), String> {
        let line_mode = self.mixed_json_lines
            || self.json_lines.is_some()
            || self.json_lines_contain.is_some()
            || self.json_lines_exclude.is_some()
            || self.json_lines_every.is_some()
            || self.json_lines_count.is_some()
            || !self.json_line_counts.is_empty()
            || !self.json_lines_absent_fields.is_empty()
            || !self.json_line_field_contains.is_empty()
            || !self.json_lines_exclude_field.is_empty();
        let document_mode = self.json_contains.is_some()
            || !self.json_array_lengths.is_empty()
            || !self.json_array_string_fields.is_empty()
            || !self.json_field_contains.is_empty()
            || !self.json_field_values.is_empty()
            || !self.json_field_serialized_contains.is_empty()
            || !self.json_field_same_as.is_empty()
            || !self.json_field_str_lengths.is_empty()
            || !self.json_fields_present.is_empty()
            || !self.json_fields_absent.is_empty()
            || !self.json_descendants_contain.is_empty();
        let document: Value = if line_mode {
            let lines = output
                .lines()
                .filter(|line| !self.mixed_json_lines || line.trim_start().starts_with('{'))
                .map(serde_json::from_str)
                .collect::<Result<Vec<Value>, _>>()
                .map_err(|error| format!("invalid JSON line: {error}"))?;
            self.verify_json_lines(&lines, expand)?;
            Value::Array(lines)
        } else if document_mode {
            serde_json::from_str(output).map_err(|error| format!("invalid JSON: {error}"))?
        } else {
            return Ok(());
        };
        if let Some(expected) = &self.json_contains
            && !contains_json(&document, expected, expand)
        {
            return Err(format!("expected JSON containing {expected}"));
        }
        self.verify_json_fields(&document, expand)?;
        self.verify_json_references(&document, expand, workspace)
    }

    fn verify_json_lines(
        &self,
        lines: &[Value],
        expand: &impl Fn(&str) -> String,
    ) -> Result<(), String> {
        let has = |item: &Value| lines.iter().any(|line| contains_json(line, item, expand));
        if let Some(expected) = &self.json_lines
            && (lines.len() != expected.len()
                || !lines
                    .iter()
                    .zip(expected)
                    .all(|(actual, item)| contains_json(actual, item, expand)))
        {
            return Err(format!("expected JSON lines {expected:?}"));
        }
        if let Some(expected) = &self.json_lines_contain
            && ((expected.is_empty() && !lines.is_empty()) || !expected.iter().all(has))
        {
            return Err(format!("expected JSON line members {expected:?}"));
        }
        if let Some(excluded) = &self.json_lines_exclude
            && excluded.iter().any(has)
        {
            return Err(format!("unexpected JSON line member in {excluded:?}"));
        }
        if let Some(expected) = &self.json_lines_every
            && !lines
                .iter()
                .all(|line| contains_json(line, expected, expand))
        {
            return Err(format!("expected every JSON line to contain {expected}"));
        }
        if let Some(count) = self.json_lines_count
            && count != lines.len()
        {
            return Err(format!("expected {count} JSON lines, got {}", lines.len()));
        }
        for record in &self.json_line_counts {
            let count = lines
                .iter()
                .filter(|line| contains_json(line, &record.matches, expand))
                .count();
            if count != record.count {
                return Err(format!(
                    "expected {} JSON lines matching {}, got {count}",
                    record.count, record.matches
                ));
            }
        }
        for pointer in &self.json_lines_absent_fields {
            if lines
                .iter()
                .any(|line| line.pointer(&expand(pointer)).is_some())
            {
                return Err(format!("unexpected JSON line field {pointer:?}"));
            }
        }
        for excluded in &self.json_lines_exclude_field {
            if lines.iter().any(|line| {
                contains_json(line, &excluded.matches, expand)
                    && line.pointer(&expand(&excluded.pointer)).is_some()
            }) {
                return Err(format!(
                    "unexpected field {:?} in JSON line matching {}",
                    excluded.pointer, excluded.matches
                ));
            }
        }
        for expected in &self.json_line_field_contains {
            if !lines.iter().any(|line| {
                contains_json(line, &expected.matches, expand)
                    && line
                        .pointer(&expand(&expected.pointer))
                        .and_then(Value::as_str)
                        .is_some_and(|text| text.contains(&expand(&expected.contains)))
            }) {
                return Err(format!(
                    "expected JSON line matching {} with {:?} containing {:?}",
                    expected.matches, expected.pointer, expected.contains
                ));
            }
        }
        Ok(())
    }

    fn verify_json_fields(
        &self,
        document: &Value,
        expand: &impl Fn(&str) -> String,
    ) -> Result<(), String> {
        let field = |pointer: &str| document.pointer(&expand(pointer));
        for (pointer, length) in &self.json_array_lengths {
            if field(pointer).and_then(Value::as_array).map(Vec::len) != Some(*length) {
                return Err(format!("expected array of length {length} at {pointer:?}"));
            }
        }
        for (pointer, fields) in &self.json_array_string_fields {
            let members = field(pointer)
                .and_then(Value::as_array)
                .filter(|members| !members.is_empty())
                .ok_or_else(|| format!("expected a nonempty array at {pointer:?}"))?;
            if fields.is_empty() {
                return Err(format!("expected at least one string field at {pointer:?}"));
            }
            for (index, member) in members.iter().enumerate() {
                for relative in fields {
                    if !member
                        .pointer(&expand(relative))
                        .is_some_and(Value::is_string)
                    {
                        return Err(format!("expected string at {pointer}/{index}{relative}"));
                    }
                }
            }
        }
        for (pointer, substring) in &self.json_field_contains {
            if !field(pointer)
                .and_then(Value::as_str)
                .is_some_and(|text| text.contains(&expand(substring)))
            {
                return Err(format!("expected substring {substring:?} at {pointer:?}"));
            }
        }
        for (pointer, substring) in &self.json_field_serialized_contains {
            if !field(pointer).is_some_and(|value| value.to_string().contains(&expand(substring))) {
                return Err(format!(
                    "expected serialized substring {substring:?} at {pointer:?}"
                ));
            }
        }
        for (pointer, expected) in &self.json_field_values {
            if field(pointer) != Some(&expanded_json(expected, expand)) {
                return Err(format!("expected {expected} at {pointer:?}"));
            }
        }
        for (pointer, length) in &self.json_field_str_lengths {
            if field(pointer)
                .and_then(Value::as_str)
                .map(|text| text.chars().count())
                != Some(*length)
            {
                return Err(format!("expected string of length {length} at {pointer:?}"));
            }
        }
        for pointer in &self.json_fields_present {
            if field(pointer).is_none() {
                return Err(format!("expected JSON field {pointer:?}"));
            }
        }
        for pointer in &self.json_fields_absent {
            if field(pointer).is_some() {
                return Err(format!("unexpected JSON field {pointer:?}"));
            }
        }
        for expected in &self.json_descendants_contain {
            if !json_descendant_matches(document, expected, expand) {
                return Err(format!("expected descendant JSON containing {expected}"));
            }
        }
        Ok(())
    }

    fn verify_json_references(
        &self,
        document: &Value,
        expand: &impl Fn(&str) -> String,
        workspace: Option<&Path>,
    ) -> Result<(), String> {
        for reference in &self.json_field_same_as {
            let workspace = workspace.ok_or("JSON field reference has no workspace")?;
            let path =
                fixture_path(workspace, &reference.file).map_err(|error| format!("{error:?}"))?;
            let text = std::fs::read_to_string(path).map_err(|error| error.to_string())?;
            let pointer = expand(&reference.reference_pointer);
            let actual_pointer = expand(&reference.pointer);
            let actual = document
                .pointer(&actual_pointer)
                .ok_or_else(|| format!("missing JSON field {actual_pointer:?}"))?;
            let single = serde_json::from_str::<Value>(&text).ok();
            let reference_value =
                if let Some(value) = single.as_ref().and_then(|value| value.pointer(&pointer)) {
                    value.clone()
                } else {
                    let lines = text
                        .lines()
                        .map(serde_json::from_str)
                        .collect::<Result<Vec<Value>, _>>()
                        .map_err(|err| err.to_string())?;
                    Value::Array(lines)
                        .pointer(&pointer)
                        .cloned()
                        .ok_or_else(|| format!("missing reference field {pointer:?}"))?
                };
            if actual != &reference_value {
                return Err(format!(
                    "field {actual_pointer:?} differs from {:?} at {pointer:?}",
                    reference.file
                ));
            }
        }
        Ok(())
    }
}

pub(super) fn expanded_json(value: &Value, expand: &impl Fn(&str) -> String) -> Value {
    match value {
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(key, value)| (expand(key), expanded_json(value, expand)))
                .collect(),
        ),
        Value::Array(values) => Value::Array(
            values
                .iter()
                .map(|value| expanded_json(value, expand))
                .collect(),
        ),
        Value::String(text) => Value::String(expand(text)),
        other => other.clone(),
    }
}

fn json_descendant_matches(
    actual: &Value,
    expected: &Value,
    expand: &impl Fn(&str) -> String,
) -> bool {
    let mut pending = vec![actual];
    while let Some(value) = pending.pop() {
        if contains_json(value, expected, expand) {
            return true;
        }
        match value {
            Value::Object(fields) => pending.extend(fields.values()),
            Value::Array(items) => pending.extend(items),
            _ => {}
        }
    }
    false
}

// A fixture can hold just the public fields relevant to its invariant.
fn contains_json(actual: &Value, expected: &Value, expand: &impl Fn(&str) -> String) -> bool {
    match expected {
        Value::Object(fields) => actual.as_object().is_some_and(|object| {
            fields.iter().all(|(key, value)| {
                object
                    .get(&expand(key))
                    .is_some_and(|found| contains_json(found, value, expand))
            })
        }),
        Value::Array(items) => actual.as_array().is_some_and(|array| {
            if items.is_empty() {
                array.is_empty()
            } else {
                items
                    .iter()
                    .all(|item| array.iter().any(|found| contains_json(found, item, expand)))
            }
        }),
        Value::String(text) => actual.as_str().is_some_and(|value| value == expand(text)),
        scalar => actual == scalar,
    }
}
